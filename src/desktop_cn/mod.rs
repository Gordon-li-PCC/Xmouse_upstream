//! Chinese test UI. These controls have no access to Xbox authentication or streaming packets.
pub(crate) mod sound;
pub(crate) mod tray;
mod shortcuts;
pub(crate) mod integrity;
use std::{fs,path::{Path,PathBuf},process::Command,os::windows::process::CommandExt};
use egui::{Context,Ui};
use serde::{Serialize,Deserialize};
#[derive(Clone,Serialize,Deserialize)]
#[serde(default)]
pub(super) struct Prefs{background:bool,sounds:bool,volume:u8,wav:[Option<String>;2],auto_focus_veyra:bool}
impl Default for Prefs{fn default()->Self{Self{background:true,sounds:true,volume:65,wav:[None,None],auto_focus_veyra:true}}}
const DLL:&[u8]=include_bytes!("../../assets/runtime/ViGEmClient.dll");
const DRIVER:&[u8]=include_bytes!("../../assets/runtime/ViGEmBus_1.22.0_x64_x86_arm64.exe");
const DRIVER_NAME:&str="ViGEmBus_1.22.0_x64_x86_arm64.exe";
fn bin_dir()->PathBuf{std::env::current_exe().expect("executable path").parent().unwrap().into()}
fn script(src:&str)->Command {
    // Windows PowerShell expects UTF-16LE for EncodedCommand, independent of console code page.
    const ABC:&[u8]=b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes=src.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    let mut code=String::new();for c in bytes.chunks(3){let n=(c[0] as usize)<<16|(c.get(1).copied().unwrap_or(0) as usize)<<8|c.get(2).copied().unwrap_or(0)as usize;
        for i in 0..4{code.push(if i>c.len(){'='}else{ABC[(n>>(18-i*6))&63] as char});}}
    let mut cmd=Command::new(PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(||"C:\\Windows".into())).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    cmd.creation_flags(0x08000000).args(["-NoLogo","-NoProfile","-STA","-EncodedCommand",&code]);cmd
}
pub(crate) fn main_window()->usize{
    use windows_sys::Win32::{Foundation::{HWND,LPARAM},UI::WindowsAndMessaging::*};
    unsafe extern "system" fn find(w:HWND,l:LPARAM)->i32{
        let mut pid=0;GetWindowThreadProcessId(w,&mut pid);
        if pid==std::process::id()&&IsWindowVisible(w)!=0{
            let mut name=[0u16;80];let n=GetWindowTextW(w,name.as_mut_ptr(),80);
            if matches!(String::from_utf16_lossy(&name[..n as usize]).as_str(),"X流柄"|"XStreamPad"){*(l as *mut usize)=w as usize;return 0;}
        }1
    }
    let mut h=0usize;unsafe{EnumWindows(Some(find),&mut h as *mut _ as LPARAM);}h
}
pub(crate) fn bridge_state(s:&crate::stream::Shared,on:bool){
    if s.mapping_enabled()!=on{s.set_mapping_enabled(on);sound::transition(on);}
}
pub(crate) fn ensure_dll()->Result<(),String>{
    let path=bin_dir().join("ViGEmClient.dll");
    match fs::read(&path) {Ok(b) if b==DLL=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>fs::write(path,DLL).map_err(|e|format!("无法恢复 ViGEmClient.dll：{e}")),
        _=>Err("程序目录中的 ViGEmClient.dll 无法验证。请到「运行依赖管理」恢复内置副本。".into())}
}
fn component(action:&str,dir:&Path)->Result<String,String>{
    let file=dir.join(DRIVER_NAME);
    if action=="install"||action=="remove"{fs::write(&file,DRIVER).map_err(|e|e.to_string())?;}
    let out=script(include_str!("component.ps1")).env("XSP_INSTALLER",file).env("XSP_ACTION",action).output().map_err(|e|e.to_string())?;
    if out.status.success(){Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())}else{Err(format!("操作未完成：{}",String::from_utf8_lossy(&out.stderr).chars().take(500).collect::<String>()))}
}
pub(crate) fn dependency_error()->String{
    let driver=component("status",&bin_dir()).unwrap_or_else(|_|"驱动服务状态未确认。".into());
    format!("{driver} 未能创建可用手柄，请打开「设置 → 运行依赖管理」分别检测 DLL、驱动和手柄。")
}
pub(crate) struct Desktop{
    tutorial:crate::tutorial::Tutorial,
    features:crate::feature_guide::FeatureGuide,
    offline:bool,waves:[Option<Vec<u8>>;2],sim_driver:bool,
    p:Prefs,dir:PathBuf,ctx:Context,zh:bool,scanner:Option<std::sync::mpsc::Receiver<Vec<String>>>,checked:Option<(String,std::collections::BTreeSet<String>)>,
    notes:Vec<String>,job:Option<std::sync::mpsc::Receiver<String>>,diagnosis:String,confirm_remove:bool,
    tray:Option<tray::Tray>,background_notice:bool,error:String
}
impl Desktop {
    pub(crate) fn new(dir:&Path,zh:bool,ctx:Context,offline:bool)->Self{
        let mut p:Prefs=fs::read(dir.join("desktop-cn.json")).ok().and_then(|b|serde_json::from_slice(&b).ok()).unwrap_or_default();
        if offline {
            p.background=fs::read_to_string(dir.join("preview-close-to-tray.json")).ok()
                .and_then(|s|serde_json::from_str::<bool>(s.trim_start_matches('\u{feff}').trim()).ok()).unwrap_or(true);
        }
        let waves=std::array::from_fn(|i|if offline && p.wav[i].is_some(){sound::read_clip(&dir.join(format!("cue-{i}.wav"))).ok().map(|(_,b)|b)}else{None});
        if offline{for i in 0..2{if waves[i].is_none(){p.wav[i]=None;}}}
        if !cfg!(test){if offline{sound::memory(&p,&waves,zh);}else{sound::configure(&p,dir,zh);}}
        Self{tutorial:crate::tutorial::Tutorial::new(dir),features:crate::feature_guide::FeatureGuide::new(dir),offline,waves,sim_driver:false,p,dir:dir.into(),ctx,zh,scanner:None,checked:None,notes:vec![],job:None,diagnosis:String::new(),confirm_remove:false,tray:None,background_notice:false,error:String::new()}
    }
    pub(crate) fn tutorial(&mut self,ui:&mut Ui,frame:&eframe::Frame)->bool{self.tutorial.ui(ui,frame)}
    pub(crate) fn tutorial_link(&mut self,ui:&Ui){self.tutorial.home_link(ui);self.features.home_link(ui);}
    pub(crate) fn close_tutorial(&mut self){self.tutorial.close();self.features.close();}
    pub(crate) fn auto_focus_veyra(&self)->bool{self.p.auto_focus_veyra}
    fn save(&mut self){if self.offline{return;}if let Err(e)=fs::write(self.dir.join("desktop-cn.json"),serde_json::to_vec_pretty(&self.p).unwrap()){self.error=format!("设置未保存：{e}");}}
    fn save_background(&mut self){
        if !self.offline {self.save();return;}
        // Only this preference survives an offline test. Never serialize the test session.
        let dest=self.dir.join("preview-close-to-tray.json");
        let tmp=dest.with_extension(format!("{}.tmp",std::process::id()));
        let write=||->std::io::Result<()> {
            fs::create_dir_all(&self.dir)?;
            fs::write(&tmp,if self.p.background {"true"} else {"false"})?;
            fs::rename(&tmp,&dest)
        };
        if let Err(e)=write(){let _=fs::remove_file(&tmp);self.error=format!("后台选项仅本次生效，未能保存：{e}");}
    }
    fn configure_sound(&self){
        if self.offline{sound::memory(&self.p,&self.waves,self.zh);}else{sound::configure(&self.p,&self.dir,self.zh);}
    }
    pub(crate) fn window(&mut self,ctx:&Context,zh:bool){
        self.features.update(ctx);
        if zh!=self.zh{self.zh=zh;self.configure_sound();}
        if self.tray.is_none() {
            let h=main_window();if h!=0 {self.tray=tray::Tray::new(h);}
        }
        if let Some(t)=self.tray.as_mut(){t.refresh();}
        if zh && self.p.background && !tray::exiting() && ctx.input(|i|i.viewport().close_requested()){
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.background_notice=true;
        }
        if !zh || !self.p.background || tray::exiting(){self.background_notice=false;}
        if self.background_notice{
            use crate::theme::{body,bold,text,primary,secondary,KEY,EDGE,INK,LABEL,MUTED,radius};
            let mut background=false;
            let mut quit=false;
            let mut cancel=false;
            let width=(ctx.content_rect().width()-80.0).clamp(240.0,480.0);
            let frame=egui::Frame::popup(&ctx.global_style())
                .fill(KEY).stroke(egui::Stroke::new(1.0,EDGE))
                .corner_radius(radius::CARD).inner_margin(egui::Margin::same(24));
            let response=egui::Modal::new(egui::Id::unique("close-to-background-notice")).frame(frame).show(ctx,|ui|{
                ui.set_width(width);
                // Areas remember their previous size; allow the scroll viewport to grow after a resize.
                let max_height=(ctx.content_rect().height()-96.0).max(100.0);
                ui.set_max_height(max_height);
                egui::ScrollArea::vertical().max_height(max_height)
                    .auto_shrink([false,true]).show(ui,|ui|{
                    ui.label(text("关闭 X流柄",bold(24.0),INK));
                    ui.add_space(8.0);
                    ui.label(text("已开启「关闭窗口后在后台运行」",body(14.0),MUTED));
                    ui.add_space(20.0);
                    ui.label(text("后台运行会收起窗口，键鼠映射仍可继续使用。",body(16.0),LABEL));
                    ui.add_space(6.0);
                    ui.label(text("双击托盘图标恢复窗口；右键菜单可彻底退出。",body(14.0),MUTED));
                    ui.add_space(12.0);
                    ui.label(text("直接退出将关闭 X流柄，并停止键鼠映射。",body(14.0),MUTED));
                    ui.add_space(24.0);
                    let available=ui.available_width();
                    if available>=432.0{
                        ui.horizontal(|ui|{
                            ui.spacing_mut().item_spacing.x=12.0;
                            let button_width=(available-24.0)/3.0;
                            cancel=secondary(ui,"取消",button_width).clicked();
                            quit=secondary(ui,"直接退出",button_width).clicked();
                            background=primary(ui,"后台运行",button_width).clicked();
                        });
                    }else{
                        background=primary(ui,"后台运行",available).clicked();
                        ui.add_space(6.0);
                        ui.horizontal(|ui|{
                            ui.spacing_mut().item_spacing.x=12.0;
                            let button_width=(available-12.0)/2.0;
                            quit=secondary(ui,"直接退出",button_width).clicked();
                            cancel=secondary(ui,"取消",button_width).clicked();
                        });
                    }
                });
            });
            if quit{
                self.background_notice=false;
                tray::request_exit();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }else if background{
                self.background_notice=false;
                if !self.tray.as_ref().is_some_and(|t|t.hide()){
                    // Never hide the last accessible window if Explorer declined the icon.
                    self.error="Windows 通知区域暂不可用，已最小化到任务栏，映射仍可继续。".into();
                    log::info!("notification area unavailable; keeping background session on taskbar");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            }else if cancel || response.should_close(){
                self.background_notice=false;
            }
        }
        if !self.error.is_empty(){egui::Window::new("操作提示").collapsible(false).show(ctx,|ui|{ui.label(&self.error);if ui.button("知道了").clicked(){self.error.clear();}});}
    }
    fn scan(&mut self,profile:&crate::profile::Profile){
        if self.offline{
            let keys=shortcuts::profile_keys(profile);
            self.notes=keys.iter().filter(|s|matches!(s.as_str(),"F6"|"F7"|"F8"|"F11")).map(|k|format!("{k}：配置与软件快捷键重叠")).collect();
            self.notes.push("已检查本次配置；未检测系统或连接 Veyra。".into());self.checked=Some((profile.id.clone(),keys));return;
        }
        let (tx,rx)=std::sync::mpsc::channel();self.scanner=Some(rx);
        let keys=shortcuts::profile_keys(profile);self.checked=Some((profile.id.clone(),keys.clone()));let wake=self.ctx.clone();
        std::thread::spawn(move||{let _=tx.send(shortcuts::scan(keys));wake.request_repaint();});
    }
    pub(crate) fn home(&mut self,ui:&mut Ui,profile:&crate::profile::Profile,guest:bool){
        let ctx=ui.ctx().clone();
        if self.checked.as_ref()!=Some(&(profile.id.clone(),shortcuts::profile_keys(profile))) && !cfg!(test){self.scan(profile);}
        if let Some(notes)=self.scanner.as_ref().and_then(|rx|rx.try_recv().ok()){self.notes=notes;self.scanner=None;}
        let compact=ctx.content_rect().width()<1080.;
        let panel=|ui:&mut Ui,slf:&mut Self|{
            ui.label(egui::RichText::new("快捷键检查").strong());
            for note in &slf.notes{ui.small(note);}if slf.notes.is_empty(){ui.small("正在检查已保存的快捷键…");}
            if ui.add_enabled(!guest,egui::Button::new("重新检查").small()).clicked(){slf.scan(profile);}
        };
        if compact{ui.collapsing("快捷键检查",|ui|panel(ui,self));}else{egui::Area::new(egui::Id::unique("cn-hotkeys")).anchor(egui::Align2::RIGHT_TOP,[-20.,84.]).show(&ctx,|ui|{
            egui::Frame::group(ui.style()).fill(crate::theme::KEY).show(ui,|ui|{ui.set_width(192.);panel(ui,self);});});}
    }
    pub(crate) fn options(&mut self,ui:&mut Ui){
        ui.heading("更多设置");ui.separator();
        if ui.checkbox(&mut self.p.background,"关闭窗口后在后台运行").changed(){self.save_background();}
        ui.label("运行时任务栏通知区域会显示 X流柄（也可能在展开的图标中）。开启后，点 × 会先提示后台运行，确认后收到系统托盘，也可选择「直接退出」。双击托盘图标可恢复窗口，右键选择「退出 X流柄」可退出。若 Windows 不允许显示托盘图标，确认后会最小化到任务栏。关闭此选项时，点 × 直接退出。");
        if self.offline{ui.label("下次启动会记住此开关。键位、灵敏度等其他测试改动仍只在本次有效。");}
        ui.add_space(15.);ui.heading("映射窗口");
        if ui.checkbox(&mut self.p.auto_focus_veyra,"映射自动发起 Veyra 为前端").changed(){self.save();}
        ui.label("启用映射时，优先将已打开的 Veyra 切到前台并接收键鼠输入。电脑模式、采集卡模式和 Veyra 联动共用此开关；没有打开 Veyra 时，直连模式继续使用本软件窗口。");
        ui.small("电视模式未勾选采集卡时，使用串流页上的独立开关，默认关闭，仅本次会话生效。PS 电脑画面使用自己的串流窗口。");
        ui.add_space(15.);ui.heading("映射提示音");
        let mut changed=ui.checkbox(&mut self.p.sounds,"启用 / 挂起时播放声音").changed();
        changed|=ui.add(egui::Slider::new(&mut self.p.volume,0..=100).suffix("%").text("音量")).changed();
        for (i,label) in [(1,"启用 / 恢复"),(0,"手动 / 自动挂起")]{ui.horizontal_wrapped(|ui|{
            ui.label(format!("{label}：{}",self.p.wav[i].as_deref().unwrap_or("内置提示音")));
            if ui.button("试听").clicked(){sound::preview(i==1);}
            if ui.button("更换 WAV").clicked(){if let Some(path)=rfd::FileDialog::new().add_filter("WAV 音频",&["wav"]).pick_file(){match if self.offline{sound::read_clip(&path).map(|(name,bytes)|{self.waves[i]=Some(bytes);name})}else{sound::import(&path,&self.dir.join(format!("cue-{i}.wav")))}{Ok(n)=>{self.p.wav[i]=Some(n);changed=true},Err(e)=>self.error=e}}}
            if self.p.wav[i].is_some()&&ui.button("恢复默认").clicked(){self.p.wav[i]=None;self.waves[i]=None;changed=true;}
        });}
        ui.small("支持 10 秒以内、最大 4 MB 的 PCM WAV。本次更换的声音不会覆盖原文件。");
        if changed{self.save();self.configure_sound();}
    }
    fn job(&mut self,action:&'static str){
        if self.offline{
            let note=match action{
                "install"=>{self.sim_driver=true;"已模拟安装驱动"},"remove"=>{self.sim_driver=false;"已模拟卸载驱动"},
                "dll"=>"已模拟恢复 DLL","download"=>"已模拟下载驱动",
                "pad" if self.sim_driver=>"模拟手柄已创建并释放","pad"=>"模拟创建失败：请先点击「安装驱动」再试",
                _=>"已重新检查演练状态"
            };
            self.diagnosis=format!("{}。\n模拟驱动：{}。没有访问系统设备或修改文件。",note,if self.sim_driver{"已安装"}else{"未安装"});return;
        }
        let (tx,rx)=std::sync::mpsc::channel();self.job=Some(rx);let wake=self.ctx.clone();let dir=self.dir.clone();
        std::thread::spawn(move||{let r=match action{
            "check"=>{let dll=fs::read(bin_dir().join("ViGEmClient.dll"));let d=match dll{Ok(b) if b==DLL=>"DLL：内置版本完整。",Ok(_)=>"DLL：版本不同，建议恢复。",Err(_)=>"DLL：缺失或无法读取。"};component("status",&dir).map(|s|format!("{d}\n{s}\n手柄：点击「测试创建」进行实际验证。"))},
            "dll"=>fs::write(bin_dir().join("ViGEmClient.dll"),DLL).map(|_|"已恢复程序目录中的客户端 DLL。".into()).map_err(|e|e.to_string()),
            "pad"=>ensure_dll().and_then(|_|crate::vigem::VirtualPad::new().map(|p|{drop(p);"已创建虚拟 Xbox 360 手柄、验证归零并释放。".into()}).ok_or_else(dependency_error)),
            _=>component(action,&dir),
        };let _=tx.send(r.unwrap_or_else(|e|e));wake.request_repaint();});
    }
    pub(crate) fn dependencies(&mut self,ui:&mut Ui){
        ui.heading("运行依赖管理");ui.label("虚拟手柄只在联动时需要。客户端 DLL 随程序提供；系统驱动需要管理员确认。");
        if self.job.is_none()&&self.diagnosis.is_empty(){self.job("check");}
        if let Some(r)=self.job.as_ref().and_then(|rx|rx.try_recv().ok()){self.job=None;self.diagnosis=r;}
        ui.separator();if self.job.is_some(){ui.spinner();ui.label("正在处理，请稍候…");}ui.label(&self.diagnosis);
        ui.add_enabled_ui(self.job.is_none(),|ui|{
            ui.horizontal_wrapped(|ui|{for (label,act) in [("重新检测","check"),("恢复客户端 DLL","dll"),("测试创建","pad")]{if ui.button(label).clicked(){self.job(act);}}});
            ui.add_space(10.);ui.label("ViGEmBus 1.22.0 · 支持离线安装，也可重新下载官方副本。");
            ui.horizontal_wrapped(|ui|{for (label,act) in [("下载官方驱动","download"),("安装驱动","install")]{if ui.button(label).clicked(){self.job(act);}}
                if ui.button("卸载驱动…").clicked(){self.confirm_remove=true;}});
            if self.confirm_remove{ui.separator();ui.label("驱动可能被其他软件共用。请检查并关闭相关软件；卸载后，它们可能无法创建虚拟手柄。");ui.horizontal(|ui|{
                if ui.button("取消").clicked(){self.confirm_remove=false;}
                if ui.button("已检查，继续卸载").clicked(){self.confirm_remove=false;self.job("remove");}
            });}
        });
    }
}

pub fn uninstall_test(){
    use rfd::{MessageDialog,MessageDialogResult as R,MessageButtons as B};
    let root=bin_dir();
    if fs::read_to_string(root.join("xsp-dev-runtime.flag")).unwrap_or_default().trim()!="xstreampad-veyra-cn-test"{MessageDialog::new().set_description("此入口仅用于独立中文测试目录。").show();return;}
    if MessageDialog::new().set_title("卸载中文测试程序").set_description("将移除此目录中的测试程序和客户端 DLL。保留键位、设置、源码和原测试版。继续？").set_buttons(B::YesNo).show()!=R::Yes{return;}
    match MessageDialog::new().set_title("是否一并卸载 ViGEmBus？").set_description("选择「否」会保留共享驱动（建议）。仅在确认其他软件不再使用该驱动时选「是」；「取消」将中止整个卸载。").set_buttons(B::YesNoCancel).show(){
        R::Cancel=>return,R::Yes=>{
            let dir=crate::storage::Storage::default_dir();
            if let Err(e)=component("remove",&dir){MessageDialog::new().set_description(format!("驱动操作未完成，已停止：{e}")).show();return;}
        },R::No=>{},_=>return
    }
    if let Err(e)=script(include_str!("portable_remove.ps1")).env("XSP_TEST_DIR",root).env("XSP_OWNER",std::process::id().to_string()).spawn(){MessageDialog::new().set_description(e.to_string()).show();}
}

#[cfg(test)]
mod offline_tests{
    use super::*;
    #[test] fn preview_remembers_only_close_to_tray(){
        let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir_all(&dir).unwrap();
        let seed=br#"{"volume":21,"background":false}"#;
        fs::write(dir.join("desktop-cn.json"),seed).unwrap();
        for on in [true,false] {
            let mut d=Desktop::new(&dir,true,egui::Context::default(),true);
            d.p.volume=99;d.p.background=on;d.save_background();d.save();
            let fresh=Desktop::new(&dir,true,egui::Context::default(),true);
            assert_eq!(fresh.p.background,on);assert_eq!(fresh.p.volume,21);
            assert_eq!(fs::read(dir.join("desktop-cn.json")).unwrap(),seed);
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn buttons_simulate_dependencies_without_files_or_system_services(){
        let dir=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let mut d=Desktop::new(&dir,true,egui::Context::default(),true);
        d.job("pad");assert!(d.diagnosis.contains("模拟创建失败"));
        for action in ["download","dll","install","pad"]{d.job(action);assert!(d.job.is_none());}
        assert!(d.diagnosis.contains("已创建并释放"));d.job("remove");assert!(!d.sim_driver);
        d.p.volume=1;d.p.background=true;d.save();
        let fresh=Desktop::new(&dir,true,egui::Context::default(),true);
        assert_eq!(fresh.p.volume,Prefs::default().volume);assert!(fresh.p.background);assert!(!dir.exists());
    }
}
