//! PlayStation test workflow, isolated from Xbox/Veyra mode selection.
use super::*;

pub(super) struct Panel {
    pub open: bool,
    pub address: String,
    pub generation: u32,
    pub chosen: String,
    pairing_pin: String,
    login_pin: String,
    paired_seen: Option<String>,
    pub pending_start: Option<crate::ps::PairedConsole>,
    pub presented_frame: u64,
}
impl Default for Panel {
    fn default() -> Self {
        Self { open:false,address:String::new(),generation:5,chosen:String::new(),
            pairing_pin:String::new(),login_pin:String::new(),paired_seen:None,
            pending_start:None,presented_frame:0 }
    }
}

impl XStreamPadApp {
    pub(super) fn open_ps(&mut self) {
        self.login_skipped=true;
        self.play_on_start=false;
        self.ps_panel.open=true;
        if self.ps.is_none() {
            let ctx=self.ctx.clone();
            self.ps=Some(crate::ps::Controller::new(self.storage.dir.clone(),Arc::new(move ||ctx.request_repaint())));
        }
        self.load_ps_consoles();
    }

    pub(super) fn start_ps_session(&mut self,console:crate::ps::PairedConsole) {
        if self.session.is_some() {self.toast("请先断开当前会话，再连接 PS 主机。",true);return;}
        if !self.flush_profile(){return;}
        self.stop_test();
        let shared=Shared::new(Mapper::new(self.profile().clone()));
        shared.set_mapping_enabled(false);
        shared.set(Phase::Starting,"正在发起 PS 电脑串流…");
        shared.input_hz.store(self.settings.input_hz,std::sync::atomic::Ordering::Relaxed);
        shared.gpu_decode.store(self.settings.pc_gpu_decode,std::sync::atomic::Ordering::Relaxed);
        let queued=self.ps.as_ref().ok_or_else(||anyhow::anyhow!("请先打开 PS 登录 / 配对。"))
            .and_then(|ps|ps.start(&console.id,&console.address,10_000,shared.clone()));
        if let Err(e)=queued {self.toast(e.to_string(),true);return;}
        let ctx=self.ctx.clone();
        let native_input=crate::native_input::NativeInput::start(shared.clone(),Arc::new(move ||ctx.request_repaint()));
        self.ps_panel.presented_frame=0;
        self.ps_panel.open=false;
        self.session=Some(Session {
            playstation:true,native_input,paused:false,sens_panel:false,player_closed:false,shared,
            console:ConsoleInfo {server_id:console.id,name:console.name,
                console_type:format!("PS{}",console.generation),power_state:"On".into(),out_of_home:false},
            mode:PlayMode::Pc,local_output:false,capture_card:false,captured:false,
            show_hud:self.settings.show_hud,texture:None,picture_tex:None,picture_target:[0;2],video_size:[0;2],
            mods:Default::default(),tip_since:None,legend:(None,Arc::new(ControlsLegend::default())),pic:PictureState::default(),
        });
        if let Some(pipe)=self.pipe.as_mut(){pipe.reset_history();}
        crate::desktop_cn::tray::state(1);
    }

    pub(super) fn ps_window(&mut self,ctx:&egui::Context) {
        // Restore the encrypted PS account on startup, without requiring the
        // user to visit the PS panel again or signing into Xbox first.
        if self.ps.is_none() && self.storage.dir.join("ps-credentials.bin").is_file() {
            let repaint=ctx.clone();
            self.ps=Some(crate::ps::Controller::new(self.storage.dir.clone(),Arc::new(move ||repaint.request_repaint())));
        }
        let Some(ps)=self.ps.as_ref()else{return;};
        let state=ps.snapshot();
        if self.session.is_none() && !state.busy && !state.streaming {
            if let Some(console)=self.ps_panel.pending_start.take(){self.start_ps_session(console);return;}
        }
        if state.login_pin_needed {self.ps_panel.open=true;}
        if !self.ps_panel.open{return;}
        if state.last_paired!=self.ps_panel.paired_seen {
            self.ps_panel.paired_seen=state.last_paired.clone();
            if let Some(id)=&state.last_paired {
                self.ps_panel.chosen=id.clone();
                self.ps_panel.pairing_pin.clear();
            }
        }
        if self.ps_panel.chosen.is_empty() && state.paired.len()==1 {
            let c=&state.paired[0];self.ps_panel.chosen=c.id.clone();
            self.ps_panel.address=c.address.clone();self.ps_panel.generation=c.generation;
        }
        let (hosts,loading)={let b=self.bg.lock().unwrap();(b.ps_consoles.clone(),b.ps_consoles_loading)};
        let active=self.session.is_some()||state.streaming;
        let idle=state.ready&&!state.busy&&!active;
        let signed=state.account.is_some();
        let mut open=true;
        let mut action=0;let mut start=None;let mut refresh=false;
        egui::Window::new("PlayStation · 局域网测试")
            .id(egui::Id::unique("ps-login-pairing"))
            .open(&mut open).default_width(620.0).resizable(true).collapsible(false)
            .show(ctx,|ui|{
                egui::ScrollArea::vertical().max_height(660.0).show(ui,|ui|{
                    ui.label(RichText::new("PS4 / PS5 · 电脑画面与游戏声音").font(bold(18.0)).color(INK));
                    hint(ui,"本阶段仅支持家庭局域网、独立电脑画面窗口。请先手动开机。采用 Chiaki 兼容实现，非索尼官方客户端。");
                    ui.add_space(10.0);
                    group(ui,|ui|{
                        ui.label(RichText::new("1 · PSN 登录").font(bold(15.0)));
                        ui.label(match &state.account{Some(name)=>format!("当前账号：{name}"),None=>"尚未登录 PSN".into()});
                        ui.horizontal(|ui|{
                            if ui.add_enabled(idle,egui::Button::new(if signed{"重新登录 / 切换账号"}else{"PSN 授权登录"})).clicked(){action=1;}
                            if ui.add_enabled(idle&&signed,egui::Button::new("退出登录")).clicked(){action=2;}
                            if state.busy && ui.button("取消当前操作").clicked(){ps.cancel();}
                        });
                        if let Some((url,code))=&state.approval {
                            ui.add_space(6.0);
                            ui.label("在 PlayStation 授权页面完成登录，允许此设备访问远程游玩：");
                            ui.horizontal(|ui|{
                                ui.label(RichText::new(code).font(mono(24.0)).color(SIGNAL_TEXT));
                                if ui.button("复制授权码").clicked(){ctx.copy_text(code.clone());}
                            });
                            ui.hyperlink_to("打开 PlayStation 授权页面",url);
                            hint(ui,"使用主机上相同的 PSN 账号；完成授权后回到此窗口等待。账号密码在授权网页内填写。");
                        }
                        hint(ui,"登录凭证和配对密钥加密保存在当前电脑，复制配置文件到其他电脑后需重新登录配对。");
                    });
                    ui.add_space(8.0);
                    group(ui,|ui|{
                        ui.horizontal(|ui|{
                            ui.label(RichText::new("2 · 选择主机并配对").font(bold(15.0)));
                            if ui.add_enabled(!loading,egui::Button::new(if loading{"正在搜索…"}else{"刷新局域网"})).clicked(){refresh=true;}
                        });
                        match &hosts {
                            Some(Ok(list)) if !list.is_empty()=>{
                                for c in list {
                                    let selected=self.ps_panel.address==c.address.to_string();
                                    let text=format!("{} · {} · {} · {}",c.model.label(),c.name,c.address,if c.state=="on"{"已开机"}else{"待机，请手动开机"});
                                    if ui.selectable_label(selected,text).clicked(){
                                        self.ps_panel.address=c.address.to_string();
                                        self.ps_panel.generation=if c.model==crate::ps_discovery::Model::Ps5{5}else{4};
                                        self.ps_panel.chosen=c.id.clone();
                                    }
                                }
                            },
                            Some(Err(e))=>{error_text(ui,&format!("搜索失败：{e}"));},
                            _=>{hint(ui,if loading{"正在广播查找 PS 主机…"}else{"没有找到局域网主机。可查询 PSN 账号主机，并手动填写主机内网 IP。"});}
                        }
                        ui.horizontal(|ui|{
                            ui.label("主机类型");
                            ui.selectable_value(&mut self.ps_panel.generation,5,"PS5");
                            ui.selectable_value(&mut self.ps_panel.generation,4,"PS4");
                            if ui.add_enabled(idle&&signed,egui::Button::new("查询 PSN 主机")).clicked(){action=3;}
                        });
                        for host in &state.account_hosts {
                            ui.label(format!("PS{} · {} · {}",host.generation,host.name,if host.enabled{"已启用远程游玩"}else{"远程游玩不可用"}));
                        }
                        if !state.account_hosts.is_empty(){hint(ui,"PSN 查询不提供内网 IP；本测试版仍通过下面的局域网地址配对和串流。PS4 的查询结果可能仅代表账号的常用主机。");}
                        ui.horizontal(|ui|{
                            ui.label("内网 IPv4");
                            ui.add(egui::TextEdit::singleline(&mut self.ps_panel.address).hint_text("例如 192.168.1.20").desired_width(205.0));
                        });
                        ui.horizontal(|ui|{
                            ui.label("8 位配对码");
                            ui.add(egui::TextEdit::singleline(&mut self.ps_panel.pairing_pin).password(true).char_limit(8).desired_width(140.0));
                            if ui.add_enabled(idle&&signed,egui::Button::new("配对此主机")).clicked(){action=4;}
                        });
                        hint(ui,"配对码在主机远程游玩设置里生成，有效期内输入；配对后可保存，下次无需重复输入。");
                    });
                    ui.add_space(8.0);
                    group(ui,|ui|{
                        ui.label(RichText::new("3 · 已配对主机").font(bold(15.0)));
                        if state.paired.is_empty(){hint(ui,"当前账号尚未保存配对主机。");}
                        for c in &state.paired {
                            let selected=self.ps_panel.chosen.eq_ignore_ascii_case(&c.id);
                            egui::Frame::new().stroke(Stroke::new(if selected{2.0}else{1.0},if selected{SIGNAL_EDGE}else{EDGE}))
                                .corner_radius(8).inner_margin(8).show(ui,|ui|{
                                    if ui.selectable_label(selected,format!("PS{} · {} · {}",c.generation,c.name,c.address)).clicked(){
                                        self.ps_panel.chosen=c.id.clone();self.ps_panel.address=c.address.clone();self.ps_panel.generation=c.generation;
                                    }
                                });
                        }
                        let chosen=state.paired.iter().find(|c|self.ps_panel.chosen.eq_ignore_ascii_case(&c.id));
                        if ui.add_enabled(idle&&signed&&chosen.is_some(),egui::Button::new("开始电脑串流（720p / 60 FPS）")).clicked(){
                            if let Some(c)=chosen {let mut c=c.clone();c.address=self.ps_panel.address.trim().into();start=Some(c);}
                        }
                        hint(ui,"画面在 X流柄独立窗口显示，游戏声音播放到电脑默认音频设备。F8 启用 / 挂起键鼠映射；关闭画面窗口结束会话。");
                        if active {hint(ui,"请先断开当前会话，再切换账号、配对或连接其他主机。");}
                    });
                    if state.login_pin_needed {
                        ui.add_space(8.0);
                        group(ui,|ui|{
                            ui.label(RichText::new("主机要求输入用户登录密码").font(bold(15.0)));
                            hint(ui,"这是主机用户的 4 位登录密码，与上面的 8 位配对码不同。");
                            ui.horizontal(|ui|{
                                ui.add(egui::TextEdit::singleline(&mut self.ps_panel.login_pin).password(true).char_limit(4).desired_width(140.0));
                                if ui.add_enabled(!state.busy,egui::Button::new("提交登录密码")).clicked(){action=5;}
                            });
                        });
                    }
                    ui.add_space(8.0);
                    ui.collapsing("找不到主机 / 配对与声音设置",|ui|{
                        ui.label("PS5：设置 → 系统 → 远程游玩 → 启用远程游玩；在「配对设备 / 关联设备」生成 8 位码。");
                        ui.label("PS4：设置 → 远程游玩连接设置 → 启用远程游玩；在「添加设备」生成 8 位码。必要时在账号管理中认证为常用 PS4。");
                        ui.label("电脑与主机连接同一路由器，避开访客 Wi-Fi / 客户端隔离。主机先手动开机，登录与授权相同的 PSN 账号，并更新系统软件。");
                        ui.label("主机 IP：PS5 在「网络 → 连接状态 → 查看连接状态」查看；PS4 在「网络 → 查看连接状态」查看。");
                        ui.label("无声时检查 Windows 音量混合器、默认播放设备和主机声音设置。测试阶段仅播放游戏音频，暂不提供麦克风语音与手柄扬声器。");
                        ui.hyperlink_to("PlayStation 官方远程游玩设置说明","https://www.playstation.com/en-us/support/games/remote-play-settings/");
                    });
                    ui.add_space(8.0);
                    if state.busy{ui.horizontal(|ui|{ui.spinner();ui.label(&state.detail);});}else{ui.label(&state.detail);}
                    if let Some(error)=&state.error {error_text(ui,error);}
                });
            });
        self.ps_panel.open=open;
        if refresh {self.bg.lock().unwrap().ps_consoles=None;self.load_ps_consoles();}
        let result=match action {
            1=>ps.login(),2=>ps.logout(),3=>ps.account_hosts(self.ps_panel.generation),
            4=>ps.pair(self.ps_panel.address.trim(),self.ps_panel.generation,&self.ps_panel.pairing_pin),
            5=>ps.login_pin(&self.ps_panel.login_pin),_=>Ok(()),
        };
        if action==5&&result.is_ok(){self.ps_panel.login_pin.clear();}
        if !open {self.ps_panel.pairing_pin.clear();self.ps_panel.login_pin.clear();}
        if let Err(e)=result{self.toast(e.to_string(),true);}
        if let Some(console)=start{self.start_ps_session(console);}
    }
}
