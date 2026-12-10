//! The native window (egui): sign-in, consoles, play session, keys, mouse, test, settings.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{
    vec2, Color32, CornerRadius, Margin, RichText, Stroke, TextureHandle, TextureOptions, Ui,
    ViewportCommand,
};

use crate::auth::{Auth, DeviceCode};
use crate::mouse_layout::{load_mouse_layout, mouse_picture_sized};
use crate::glpipe::{Look, Pipeline};
use crate::pacing::{
    nominal_fps, DupDetector, Signature, StreamStats,
};
use crate::mapper::{suggest_sensitivity, Mapper, PadFrame};
use crate::padview::pad_view;
use crate::profile::{
    input_label, Action, BindMode, Binding, DeadzoneShape, Layer, LayerShortcut, LayerTarget, MouseSettings, Profile, Stick, WalkSettings,
};
use crate::storage::{PlayMode, Settings, Storage};
use crate::stream::{run_session, Phase, Shared, StreamConfig, VideoFrame};
use crate::theme::{self, *};
use crate::xhome::{ConsoleInfo, XHome};

mod ps;

const KEY_RELEASE: egui::Key = egui::Key::F8;
const KEY_FINDER: egui::Key = egui::Key::F6;
const KEY_HUD: egui::Key = egui::Key::F7;
const KEY_FULLSCREEN: egui::Key = egui::Key::F11;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Page {
    Home,
    More,
    Consoles,
    PressOnce,
    Profiles,
    Keys,
    Mouse,
    Test,
    Picture,
    Setup,
    Dependencies,
    Extras,
}

impl Page {
    fn available_without_login(self) -> bool {
        matches!(self, Page::Home | Page::More)
    }

    /// How deep in the app a page is: Play, the pages one step from it, the pages under Settings.
    fn depth(self) -> i32 {
        match self {
            Page::Home => 0,
            Page::More | Page::Consoles => 1,
            Page::Test => 3,
            _ => 2,
        }
    }
}

/// What the window is showing. A change of view is what the page transition animates.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum View {
    SignIn,
    Page(Page),
    /// A session: 0 connecting, 1 ready or paused, 2 in control.
    Session(u8),
}

/// Which way the new view comes in: sideways for going deeper (+1) or back (-1), a small
/// rise (0) for everything else.
fn transition_direction(from: View, to: View) -> f32 {
    match (from, to) {
        (View::Page(a), View::Page(b)) => (b.depth() - a.depth()).signum() as f32,
        _ => 0.0,
    }
}

/// Page changes: remembers the view and the back button's label, and when each last changed.
struct Nav {
    view: Option<View>,
    since: f64,
    dir: f32,
    /// The view changed this frame: its scroll area starts at the top.
    fresh: bool,
    back: Option<&'static str>,
    back_since: f64,
}

impl Nav {
    fn new() -> Self {
        Self {
            view: None,
            since: f64::NEG_INFINITY,
            dir: 0.0,
            fresh: false,
            back: None,
            back_since: f64::NEG_INFINITY,
        }
    }

    /// Say what this frame shows. Returns (how far the view has come in, 0..=1; direction).
    fn show(&mut self, ctx: &egui::Context, view: View) -> (f32, f32) {
        let now = ctx.input(|i| i.time);
        match self.view {
            Some(v) if v == view => {}
            // The first view of a run just appears.
            None => self.view = Some(view),
            Some(old) => {
                self.dir = transition_direction(old, view);
                self.view = Some(view);
                self.since = now;
                self.fresh = true;
            }
        }
        (Self::progress(ctx, now, self.since), self.dir)
    }

    /// How far the back button has faded in since it appeared or its label changed.
    fn back_fade(&mut self, ctx: &egui::Context, back: Option<&'static str>) -> f32 {
        let now = ctx.input(|i| i.time);
        if back != self.back {
            // Only a button that is there fades in; a view without one has nothing to show.
            if back.is_some() && self.view.is_some() && self.since > f64::NEG_INFINITY {
                self.back_since = now;
            }
            self.back = back;
        }
        Self::progress(ctx, now, self.back_since)
    }

    fn progress(ctx: &egui::Context, now: f64, since: f64) -> f32 {
        let t = ((now - since) / motion::SLOW as f64).clamp(0.0, 1.0) as f32;
        if t < 1.0 {
            ctx.request_repaint_after(motion::FRAME);
        }
        motion::ease_out(t)
    }
}

/// Lay out a view's content while it comes in: faded and a few points off its place.
/// Always goes through the same child `Ui`, so widget ids don't change when it has arrived.
fn entering<R>(ui: &mut Ui, (t, dir): (f32, f32), add: impl FnOnce(&mut Ui) -> R) -> R {
    let off = (1.0 - t)
        * if dir == 0.0 {
            vec2(0.0, 10.0)
        } else {
            vec2(18.0 * dir, 0.0)
        };
    let rect = ui.available_rect_before_wrap().translate(off);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        if t < 1.0 {
            // The fade finishes a little before the slide does.
            ui.set_opacity((t * 1.4).min(1.0));
        }
        add(ui)
    })
    .inner
}

/// Results of background work, written by async tasks and read by the UI.
#[derive(Default)]
struct Bg {
    signed_in: bool,
    /// 绑定账号的 Xbox 玩家代号（登录后异步获取）。
    gamertag: Option<String>,
    auth_busy: bool,
    auth_error: Option<String>,
    device_code: Option<DeviceCode>,
    consoles: Option<Result<Vec<ConsoleInfo>, String>>,
    consoles_loading: bool,
    ps_consoles: Option<Result<Vec<crate::ps_discovery::Console>, String>>,
    ps_consoles_loading: bool,
    toasts: Vec<(String, bool)>,
}

struct Session {
    playstation: bool,
    native_input: Option<crate::native_input::NativeInput>,
    paused: bool,
    /// 串流页的灵敏度面板是否展开。
    sens_panel: bool,
    /// 独立画面窗口是否已被关掉（关掉画面模式）。
    player_closed: bool,
    shared: Arc<Shared>,
    console: ConsoleInfo,
    mode: PlayMode,
    local_output: bool,
    capture_card: bool,
    captured: bool,
    show_hud: bool,
    texture: Option<TextureHandle>,
    /// The processed picture: the egui texture and the part holding the picture.
    picture_tex: Option<(egui::TextureId, egui::Vec2)>,
    /// Picture size in physical pixels in the player window (what the GPU scales to).
    picture_target: [u32; 2],
    /// Size of the decoded stream.
    video_size: [u32; 2],
    mods: egui::Modifiers,
    /// When the picture first appeared (the "游戏不认你的按键？" tip shows for a while).
    tip_since: Option<Instant>,
    /// The overlay's key list for a layer: (layer it was built for, its rows).
    legend: (Option<String>, Arc<ControlsLegend>),
    /// Frame timing and the state of the picture pipeline for this session.
    pic: PictureState,
}

/// Whether the PC picture needs the optional denoising/sharpening passes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Route {
    Plain,
    Pipeline,
}

#[derive(Default)]
struct PictureState {
    epoch: Option<Instant>,
    detector: DupDetector,
    stats: StreamStats,
    mode: Option<Route>,
    /// Test captures: count and last captured frame version.
    dumped: (u32, u64),
}

fn picture_look(s: &Settings) -> Look {
    Look {
        cleanup: s.pc_cleanup.then_some(if s.pc_cleanup_strong { 1.0 } else { 0.0 }),
        sharpen: s.pc_sharpen.then_some(s.pc_sharpen_amount),
        smooth: s.pc_smooth_scaling,
    }
}

/// A queued NV12 frame can outlive a settings change or GPU failure. Display it through
/// the normal path too, rather than leaving a stale image until the decoder switches.
fn plain_picture(frame: VideoFrame) -> Option<egui::ColorImage> {
    match frame {
        VideoFrame::Rgba(img) => Some(img),
        VideoFrame::Nv12 { width, height, data } => {
            let pixels = width.checked_mul(height)?;
            if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0
                || data.len() < pixels.checked_add(pixels / 2)? {
                return None;
            }
            let mut rgba = Vec::new();
            crate::video::nv12_to_rgba(&data, width, height, &mut rgba);
            Some(egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba))
        }
    }
}

/// Test runs: write an RGBA picture (rows top first) as a 24-bit BMP.
fn write_bmp(path: &std::path::Path, w: u32, h: u32, rgba: &[u8]) {
    let row = (w as usize * 3).div_ceil(4) * 4;
    let mut out = Vec::with_capacity(54 + row * h as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + row * h as usize) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    // (negative height: rows are stored top first)
    out.extend_from_slice(&(-(h as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for line in rgba.chunks_exact(w as usize * 4) {
        let start = out.len();
        for px in line.chunks_exact(4) {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        out.resize(start + row, 0);
    }
    let _ = std::fs::write(path, out);
}

struct TestPad {
    mapper: Mapper,
    captured: bool,
    mods: egui::Modifiers,
    recording: Option<(Instant, Vec<f32>)>,
    result: String,
    /// 本地虚拟手柄：开起来就是「配合官方 Xbox 应用」的免登录模式。
    #[cfg(windows)]
    local_pad: Option<crate::vigem::VirtualPad>,
}

impl TestPad {
    fn release_inputs(&mut self) {
        self.captured = false;
        self.mapper.reset();
        #[cfg(windows)]
        if let Some(pad) = &self.local_pad {
            pad.update(vigem_report(&PadFrame::default()));
        }
    }
}

#[derive(Default)]
struct Editor {
    /// Keys 页：F8 在「按键绑定」与「手柄测试」之间切换。
    #[allow(dead_code)]
    pad_mode: bool,
    /// 选中按键后，下一帧把绑定面板滚进视野。
    scroll_panel: bool,
    /// XSTREAM_PAD 调试开关只强制一次。
    pad_forced: bool,
    layer: usize,
    /// Keys page: list instead of the drawn keyboard.
    list_view: bool,
    /// Keys page: key selected on the drawn keyboard.
    key_sel: Option<String>,
    search: String,
    more_mouse: bool,
    selected: Option<usize>,
    listening: Option<(usize, usize, u64)>,
    shortcut_listening: Option<(String, u64)>,
    adding_layer: bool,
    new_layer: String,
    dirty_since: Option<Instant>,
    test: Option<TestPad>,
}

pub struct XStreamPadApp {
    rt: tokio::runtime::Runtime,
    auth: Arc<Auth>,
    storage: Storage,
    settings: Settings,
    profiles: Vec<Profile>,
    current: usize,
    page: Page,
    login_skipped: bool,
    bg: Arc<Mutex<Bg>>,
    session: Option<Session>,
    ps: Option<crate::ps::Controller>,
    ps_panel: ps::Panel,
    editor: Editor,
    toasts: Vec<(String, bool, Instant)>,
    /// --play: start the last console in the last mode as soon as consoles are known.
    play_on_start: bool,
    ctx: egui::Context,
    frame_no: u64,
    /// Page transitions.
    nav: Nav,
    /// When the last frame started (outside a session, frames are paced; see `ui`).
    frame_start: Instant,
    /// Fake consoles for screenshots / UI testing (XSTREAM_DEMO=1).
    demo: bool,
    /// 启动后是否已经尝试拉取玩家代号。
    tried_gamertag: bool,
    came_from_keys: bool,
    /// Optional denoising and sharpening, created on first use.
    pipe: Option<Pipeline>,
    /// Fall back to the plain picture if this driver cannot run these passes.
    pipe_failed: bool,
    support: crate::support::SupportPanel,
    desktop: crate::desktop_cn::Desktop,
}

pub struct Options {
    /// Start playing right away (last console, last mode), e.g. from a desktop shortcut.
    pub play: bool,
}

impl XStreamPadApp {
    pub fn new(cc: &eframe::CreationContext<'_>, opts: Options) -> Self {
        crate::init_crypto();
        theme::install(&cc.egui_ctx);
        let storage = Storage::new(Storage::default_dir());
        let auth = Arc::new(Auth::new(storage.token_file()));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let demo = std::env::var_os("XSTREAM_DEMO").is_some();
        let signed_in = demo || rt.block_on(auth.is_signed_in());
        let profiles = storage.profiles();
        let mut settings = storage.settings();
        if let Some(v) = std::env::var_os("XSTREAM_LANG") {
            settings.lang_en = v.to_string_lossy().starts_with('e');
        }
        crate::i18n::set_lang(settings.lang_en);
        cc.egui_ctx.send_viewport_cmd(ViewportCommand::Title(crate::i18n::t("X流柄").to_string()));
        load_mouse_layout();
        if settings.console_platform.is_empty() {
            settings.console_platform = "xbox".into();
            storage.save_settings(&settings);
        }
        let current = profiles
            .iter()
            .position(|p| p.id == settings.last_profile)
            .unwrap_or(0);
        let start_page = match std::env::var("XSTREAM_PAGE").ok().as_deref() {
            Some("profiles") => Page::Profiles,
            Some("more") => Page::More,
            Some("consoles") => Page::Consoles,
            Some("pressonce") => Page::PressOnce,
            Some("keys") => Page::Keys,
            Some("mouse") => Page::Mouse,
            Some("test") => Page::Test,
            Some("picture") => Page::Picture,
            Some("setup") => Page::Setup,
            _ => Page::Home,
        };
        let app = Self {
            rt,
            auth,
            settings,
            profiles,
            current,
            desktop: crate::desktop_cn::Desktop::new(&storage.dir, !crate::i18n::is_en(), cc.egui_ctx.clone(), false),
            storage,
            page: if demo { start_page } else { Page::Home },
            login_skipped: false,
            bg: Arc::new(Mutex::new(Bg {
                signed_in,
                ..Default::default()
            })),
            session: None,
            ps: None,
            ps_panel: ps::Panel::default(),
            editor: Editor {
                selected: Some(0),
                ..Default::default()
            },
            toasts: vec![],
            play_on_start: opts.play,
            ctx: cc.egui_ctx.clone(),
            frame_no: 0,
            nav: Nav::new(),
            frame_start: Instant::now(),
            demo,
            tried_gamertag: false,
            came_from_keys: false,
            pipe: None,
            pipe_failed: false,
            support: crate::support::SupportPanel::default(),
        };
        app
    }

    fn guest_mode(&self) -> bool {
        !self.bg.lock().unwrap().signed_in && !self.ps.as_ref().is_some_and(|ps| ps.snapshot().account.is_some())
    }

    fn toast(&mut self, msg: impl Into<String>, error: bool) {
        self.toasts.push((msg.into(), error, Instant::now()));
    }

    fn save_settings(&self) {
        self.storage.save_settings(&self.settings);
    }

    fn profile(&self) -> &Profile {
        &self.profiles[self.current.min(self.profiles.len() - 1)]
    }

    // ------------------------------------------------------------------ background work

    /// 拉一次 Xbox 玩家代号，成功后刷新界面。
    fn fetch_gamertag(&self) {
        let (auth, bg, ctx) = (self.auth.clone(), self.bg.clone(), self.ctx.clone());
        self.rt.spawn(async move {
            if let Ok(name) = auth.gamertag().await {
                bg.lock().unwrap().gamertag = Some(name);
                ctx.request_repaint();
            }
        });
    }

    fn sign_in(&self) {
        let (auth, bg, ctx) = (self.auth.clone(), self.bg.clone(), self.ctx.clone());
        {
            let mut b = bg.lock().unwrap();
            b.auth_busy = true;
            b.auth_error = None;
        }
        self.rt.spawn(async move {
            let res = async {
                let code = auth.start_device_code().await?;
                bg.lock().unwrap().device_code = Some(code.clone());
                ctx.request_repaint();
                auth.wait_for_device_code(&code).await?;
                auth.stream_token().await?;
                anyhow::Ok(())
            }
            .await;
            let mut ok = false;
            {
                let mut b = bg.lock().unwrap();
                b.auth_busy = false;
                b.device_code = None;
                match res {
                    Ok(()) => {
                        b.signed_in = true;
                        b.consoles = None;
                        b.toasts.push((crate::i18n::t("已登录").into(), false));
                        ok = true;
                    }
                    Err(e) => b.auth_error = Some(format!("{e:#}")),
                }
            }
            if ok {
                if let Ok(name) = auth.gamertag().await {
                    bg.lock().unwrap().gamertag = Some(name);
                }
            }
            ctx.request_repaint();
        });
    }

    /// 唤醒主机（连不上时用）。
    fn wake(&mut self, id: String, name: String) {
        if !self.bg.lock().unwrap().signed_in {
            return;
        }
        let (auth, ctx) = (self.auth.clone(), self.ctx.clone());
        self.toast(crate::i18n::format_bilingual!("正在唤醒 {name}…", "Waking {name}…"), false);
        self.rt.spawn(async move {
            let res = async {
                let t = auth.stream_token().await?;
                crate::xhome::wake_console(&t.host, &t.token, &id).await
            }
            .await;
            match res {
                Ok(()) => log::info!("wake sent for {name}"),
                Err(e) => log::warn!("wake failed: {e:#}"),
            }
            ctx.request_repaint();
        });
    }

    fn load_consoles(&self) {
        if !self.bg.lock().unwrap().signed_in {
            return;
        }
        if self.demo {
            let c = |id: &str, name: &str, t: &str, p: &str| ConsoleInfo {
                server_id: id.into(),
                name: name.into(),
                console_type: t.into(),
                power_state: p.into(),
                out_of_home: false,
            };
            self.bg.lock().unwrap().consoles = Some(Ok(vec![
                c(
                    "F4000000DEMO01",
                    "Living Room Xbox",
                    "XboxSeriesX",
                    "ConnectedStandby",
                ),
                c("F4000000DEMO02", "Bedroom", "XboxSeriesS", "On"),
            ]));
            return;
        }
        let (auth, bg, ctx) = (self.auth.clone(), self.bg.clone(), self.ctx.clone());
        bg.lock().unwrap().consoles_loading = true;
        self.rt.spawn(async move {
            let res = async {
                let t = auth.stream_token().await?;
                XHome::new(&t.host, &t.token).consoles().await
            }
            .await;
            let mut b = bg.lock().unwrap();
            b.consoles_loading = false;
            b.consoles = Some(res.map_err(|e| format!("{e:#}")));
            ctx.request_repaint();
        });
    }

    /// Discover PlayStation consoles on the local IPv4 network.
    fn load_ps_consoles(&self) {
        {
            let mut b = self.bg.lock().unwrap();
            if b.ps_consoles_loading { return; }
            b.ps_consoles_loading = true;
        }
        let bg = self.bg.clone();
        let ctx = self.ctx.clone();
        self.rt.spawn_blocking(move || {
            let result = crate::ps_discovery::discover().map_err(|e| format!("{e}"));
            let mut b = bg.lock().unwrap();
            b.ps_consoles_loading = false;
            b.ps_consoles = Some(result);
            ctx.request_repaint();
        });
    }

    /// The consoles for the chosen console type, and whether they're still being looked up.
    fn console_state(&self) -> (Option<Result<Vec<ConsoleInfo>, String>>, bool) {
        let b = self.bg.lock().unwrap();
        (b.consoles.clone(), b.consoles_loading)
    }

    fn start_session(&mut self, console: ConsoleInfo, mode: PlayMode) {
        if !self.bg.lock().unwrap().signed_in {
            return;
        }
        if !self.flush_profile() {
            return;
        }
        self.stop_test();
        let local_output = self.settings.external_mapping;
        let external_pid = if local_output {
            match crate::native_input::veyra_window() {
                Some((pid, _)) => pid,
                None => {
                    self.toast(crate::i18n::t("请先打开 Veyra，再启动联动映射。").to_string(), true);
                    return;
                }
            }
        } else { 0 };
        if local_output && !crate::i18n::is_en() && crate::desktop_cn::integrity::target_higher(external_pid) {
            self.toast("Veyra 的进程权限高于 X流柄，Windows 无法把该窗口的输入交给本程序。请先关闭两者，再以同一普通用户身份打开，并检查是否有一个被设为管理员运行或在沙盒中运行。",true);
            return;
        }
        let profile = self.profile().clone();
        if !local_output { self.settings.last_console = console.server_id.clone(); }
        self.settings.last_profile = profile.id.clone();
        self.settings.last_mode = mode;
        self.save_settings();

        let shared = Shared::new(Mapper::new(profile));
        if local_output { shared.set(Phase::Starting,"Starting local virtual controller"); }
        let capture_card = self.settings.capture_card_active();
        shared.hide_cursor.store(local_output || mode == PlayMode::Pc || capture_card,
            std::sync::atomic::Ordering::Release);
        shared.auto_focus_veyra.store((local_output || mode == PlayMode::Pc || capture_card)
            && self.desktop.auto_focus_veyra(), std::sync::atomic::Ordering::Release);
        shared.external_input_pid.store(external_pid, std::sync::atomic::Ordering::Release);
        shared.video_off.store(capture_card, std::sync::atomic::Ordering::Relaxed);
        if capture_card { shared.remb_bps.store(600_000, std::sync::atomic::Ordering::Relaxed); }
        shared.set_mapping_enabled(false);
        shared
            .input_hz
            .store(self.settings.input_hz, std::sync::atomic::Ordering::Relaxed);
        shared.gpu_decode.store(
            mode == PlayMode::Pc && self.settings.pc_gpu_decode,
            std::sync::atomic::Ordering::Relaxed,
        );
        let cfg = StreamConfig {
            mode,
            video_bitrate: if capture_card { 600 } else if mode == PlayMode::Tv {
                self.settings.tv_bitrate
            } else {
                self.settings.pc_bitrate
            },
            high_quality: self.settings.pc_high_quality,
            input_hz: self.settings.input_hz,
            ..Default::default()
        };
        let ctx = self.ctx.clone();
        let repaint: crate::stream::Repaint = Arc::new(move || ctx.request_repaint());
        let native_input = crate::native_input::NativeInput::start(shared.clone(), repaint.clone());
        if local_output && native_input.is_none() {
            self.toast(crate::i18n::t("Veyra 联动需要独立输入采集，初始化失败。请重新启动测试版。").to_string(), true);
            return;
        }
        if local_output {
            let output = shared.clone();
            self.rt.spawn_blocking(move || crate::local_controller::run(output, repaint));
        } else if self.demo {
            self.rt
                .spawn(crate::stream::run_demo_session(shared.clone(), repaint));
        } else {
            self.rt.spawn(run_session(
                self.auth.clone(),
                console.server_id.clone(),
                cfg,
                shared.clone(),
                repaint,
            ));
        }
        crate::desktop_cn::tray::state(1);
        self.session = Some(Session {
            playstation: false,
            native_input,
            paused: false,
            sens_panel: false,
            player_closed: false,
            shared,
            console,
            mode,
            local_output,
            capture_card,
            captured: false,
            show_hud: self.settings.show_hud,
            texture: None,
            picture_tex: None,
            picture_target: [0, 0],
            video_size: [0, 0],
            tip_since: None,
            legend: (None, Arc::new(ControlsLegend::default())),
            mods: egui::Modifiers::default(),
            pic: PictureState::default(),
        });
        // Nothing of the last session's picture may show up in this one.
        if let Some(p) = self.pipe.as_mut() {
            p.reset_history();
        }
    }

    fn end_session(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.session.take() {
            s.shared.stop();
            if s.playstation { if let Some(ps) = &self.ps { ps.cancel(); } }
            if let Some(e) = s.shared.status().error {
                self.toast(e, true);
            }
        }
        crate::desktop_cn::tray::state(0);
        release_capture(ctx);
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
        self.bg.lock().unwrap().consoles = None;
    }
}

fn grab_capture(ctx: &egui::Context) {
    let mode = if cfg!(target_os = "macos") {
        egui::CursorGrab::Locked
    } else {
        egui::CursorGrab::Confined
    };
    ctx.send_viewport_cmd(ViewportCommand::CursorGrab(mode));
    ctx.send_viewport_cmd(ViewportCommand::CursorVisible(false));
}

fn grab_capture_of(ctx: &egui::Context, id: egui::ViewportId, hide_cursor: bool) {
    let mode = if cfg!(target_os = "macos") {
        egui::CursorGrab::Locked
    } else {
        egui::CursorGrab::Confined
    };
    ctx.send_viewport_cmd_to(id, ViewportCommand::CursorGrab(mode));
    ctx.send_viewport_cmd_to(id, ViewportCommand::CursorVisible(!hide_cursor));
}

fn release_capture(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::CursorGrab(egui::CursorGrab::None));
    ctx.send_viewport_cmd(ViewportCommand::CursorVisible(true));
}

/// What happened with input this frame.
#[derive(Default)]
struct InputResult {
    hotkeys: Vec<egui::Key>,
    lost_focus: bool,
}

/// Feed this frame's raw input into a mapper. Only while `captured`.
fn feed_input(
    ctx: &egui::Context,
    mapper: &mut Mapper,
    captured: bool,
    mods: &mut egui::Modifiers,
    now: f64,
) -> InputResult {
    let mask = crate::keys::has_sided_modifiers().then(crate::keys::mask);
    feed_input_with_modifier_mask(ctx, mapper, captured, mods, now, mask)
}

fn feed_input_with_modifier_mask(
    ctx: &egui::Context,
    mapper: &mut Mapper,
    captured: bool,
    mods: &mut egui::Modifiers,
    now: f64,
    side_mask: Option<u32>,
) -> InputResult {
    // Reconcile the current physical state with this mapper, rather than consuming
    // process-global edges. A missed release (or another capture owner sampling it)
    // must not leave a hold-to-walk binding latched for the rest of a stream.
    let edges = side_mask.map(|mask| {
        let mut down = 0;
        let mut up = 0;
        for (bit, code) in crate::keys::MODS {
            match (mask & bit != 0, mapper.is_held(code)) {
                (true, false) => down |= bit,
                (false, true) => up |= bit,
                _ => {}
            }
        }
        (down, up)
    });
    feed_input_with_modifier_edges(ctx, mapper, captured, mods, now, edges)
}

fn feed_input_with_modifier_edges(
    ctx: &egui::Context,
    mapper: &mut Mapper,
    captured: bool,
    mods: &mut egui::Modifiers,
    now: f64,
    side_edges: Option<(u32, u32)>,
) -> InputResult {
    let mut out = InputResult::default();
    // Use one physical modifier source. Generic egui flags must never dispatch again.
    if let Some((mod_down, mod_up)) = side_edges.filter(|_| captured) {
        for (bit, code) in crate::keys::MODS {
            if mod_down & bit != 0 {
                mapper.press(code, now);
            }
            if mod_up & bit != 0 {
                mapper.release(code);
            }
        }
    }
    let (events, cur_mods) = ctx.input(|i| (i.events.clone(), i.modifiers));
    for ev in events {
        match ev {
            egui::Event::Key {
                key,
                physical_key,
                pressed,
                repeat,
                ..
            } => {
                let k = physical_key.unwrap_or(key);
                if matches!(k, KEY_RELEASE | KEY_FINDER | KEY_HUD | KEY_FULLSCREEN) {
                    if pressed && !repeat {
                        out.hotkeys.push(k);
                    }
                    continue;
                }
                if !captured {
                    continue;
                }
                // Key repeats are ignored by the mapper itself (it tracks held keys). egui's own
                // `repeat` flag is keyed by the logical key and can go stale when Shift changes
                // mid-press, which would swallow every later press of that key.
                if pressed {
                    mapper.press(k.name(), now);
                } else {
                    mapper.release(k.name());
                }
            }
            // egui turns Ctrl+X/C/V, Shift+Delete/Insert and Ctrl+Insert into clipboard events
            // with no key press (the release still arrives as a key event). In a game those are
            // just keys: hand the press back to the mapper.
            egui::Event::Cut | egui::Event::Copy | egui::Event::Paste(_) | egui::Event::PasteImage(_)
                if captured =>
            {
                let shift_only = cur_mods.shift && !cur_mods.ctrl;
                let name = match ev {
                    egui::Event::Cut if shift_only => "Delete",
                    egui::Event::Cut => "X",
                    egui::Event::Copy => "C",
                    _ if shift_only => "Insert",
                    _ => "V",
                };
                mapper.press(name, now);
            }
            egui::Event::MouseMoved(d) if captured => mapper.mouse_move(d.x as f64, d.y as f64),
            egui::Event::PointerButton {
                button, pressed, ..
            } if captured => {
                let name = mouse_name(button);
                if pressed {
                    mapper.press(name, now)
                } else {
                    mapper.release(name)
                }
            }
            egui::Event::MouseWheel { delta, .. } if captured && delta.y != 0.0 => {
                mapper.wheel(delta.y > 0.0, now)
            }
            egui::Event::WindowFocused(false) => out.lost_focus = true,
            _ => {}
        }
    }
    if captured && side_edges.is_none() {
        for (was, is, name) in [
            (mods.shift, cur_mods.shift, "Shift"),
            (mods.ctrl, cur_mods.ctrl, "Ctrl"),
            (mods.alt, cur_mods.alt, "Alt"),
        ] {
            if is && !was {
                mapper.press(name, now);
            } else if was && !is {
                mapper.release(name);
            }
        }
    }
    *mods = cur_mods;
    out
}

fn mouse_name(b: egui::PointerButton) -> &'static str {
    match b {
        egui::PointerButton::Primary => "Mouse0",
        egui::PointerButton::Middle => "Mouse1",
        egui::PointerButton::Secondary => "Mouse2",
        egui::PointerButton::Extra1 => "Mouse3",
        egui::PointerButton::Extra2 => "Mouse4",
    }
}

/// How long a toast stays: long enough to read it (5 s for a short one, up to 12 s).
fn toast_secs(msg: &str) -> f32 {
    (3.5 + msg.chars().count() as f32 * 0.05).clamp(5.0, 12.0)
}

/// How far a toast has come in and how much of it is left (both 0..=1), from its age and
/// the time it has left.
fn toast_phase(age: f32, left: f32) -> (f32, f32) {
    (
        motion::ease_out(age / motion::SLOW),
        motion::ease_out(left / motion::SLOW),
    )
}

/// How many `item`-wide things fit side by side in `avail` with `gap` between them (at least 1).
fn per_line(avail: f32, item: f32, gap: f32) -> usize {
    (((avail + gap) / (item + gap)).floor() as usize).max(1)
}

fn page_frame() -> egui::Frame {
    egui::Frame::new().fill(PAGE).inner_margin(Margin {
        left: 24,
        right: 24,
        top: 0,
        bottom: 16,
    })
}

impl eframe::App for XStreamPadApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // An edit made in the last half second is still waiting to be saved.
        self.flush_profile();
        self.desktop.close_tutorial();
        if let Some(s) = self.session.take() {
            s.shared.stop();
            // Restore winit input while its HWND still exists.
            drop(s);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        // Outside a session nothing needs more than ~144 frames a second. Vsync is off (for
        // the lowest input delay while playing), so without this a moving mouse, an open
        // menu or the Test page would redraw thousands of times a second and keep a CPU
        // core busy. A session is never paced: there every frame carries input.
        if self.session.is_none() {
            const MIN_FRAME: Duration = Duration::from_micros(6900);
            let since = self.frame_start.elapsed();
            if since < MIN_FRAME {
                std::thread::sleep(MIN_FRAME - since);
            }
        }
        self.frame_start = Instant::now();
        self.frame_no += 1;
        let ctx = ui.ctx().clone();
        self.desktop.window(&ctx, !crate::i18n::is_en());
        if self.desktop.tutorial(ui, frame) { return; }
        let signed_in = self.bg.lock().unwrap().signed_in;
        let new_toasts: Vec<(String, bool)> = std::mem::take(&mut self.bg.lock().unwrap().toasts);
        for (m, e) in new_toasts {
            self.toast(m, e);
        }
        if self.guest_mode() && !self.page.available_without_login() {
            self.page = Page::Home;
        }
        if self.session.is_some() {
            self.session_ui(ui, &ctx, frame);
        } else if !signed_in && self.guest_mode() && !self.login_skipped {
            let enter = self.nav.show(&ctx, View::SignIn);
            self.nav.back_fade(&ctx, None);
            top_bar(ui, None, None, 1.0);
            status_bar(ui, crate::i18n::t("未登录"));
            self.page_body(ui, View::SignIn, enter, |app, ui| app.sign_in_page(ui));
        } else {
            let back = match self.page {
                Page::Home => None,
                Page::More | Page::Consoles => Some(crate::i18n::t("开始")),
                Page::Test if self.came_from_keys => Some(crate::i18n::t("按键")),
                _ => Some(crate::i18n::t("设置")),
            };
            self.nav.show(&ctx, View::Page(self.page));
            let back_fade = self.nav.back_fade(&ctx, back);
            if top_bar(ui, back, None, back_fade) {
                if matches!(self.page, Page::Test | Page::Keys) {
                    self.stop_test();
                    self.editor.pad_mode = false;
                }
                // Leaving the Keys page ends a key pick that was still waiting; it would
                // otherwise take the first key pressed after coming back.
                self.editor.listening = None;
                self.flush_profile();
                self.page = match self.page {
                    Page::More | Page::Consoles => Page::Home,
                    Page::Test if self.came_from_keys => Page::Keys,
                    _ => Page::More,
                };
                self.came_from_keys = false;
            }
            let status = self.status_line();
            status_bar(ui, &status);
            // (Again: a click on the back button just changed the page.)
            let view = View::Page(self.page);
            let enter = self.nav.show(&ctx, view);
            self.page_body(ui, view, enter, |app, ui| match app.page {
                Page::Home => app.home_page(ui),
                Page::More => app.more_page(ui),
                Page::Consoles => app.consoles_page(ui),
                Page::PressOnce => app.press_once_page(ui),
                Page::Profiles => app.profiles_page(ui),
                Page::Keys => app.keys_page(ui, &ctx),
                Page::Mouse => app.mouse_page(ui),
                Page::Test => app.test_page(ui, &ctx),
                Page::Picture => app.picture_page(ui),
                Page::Setup => app.setup_page(ui),
                Page::Extras => app.desktop.options(ui),
                Page::Dependencies => app.desktop.dependencies(ui),
            });
        }
        self.ps_window(&ctx);
        self.toasts_ui(&ctx);
        self.autosave();
    }
}

impl XStreamPadApp {
    /// The scrolling body of a page. Every view keeps its own scroll position, starts at
    /// the top when you arrive, and comes in with the page transition.
    fn page_body(
        &mut self,
        ui: &mut Ui,
        view: View,
        enter: (f32, f32),
        add: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let fresh = std::mem::take(&mut self.nav.fresh);
        egui::CentralPanel::default()
            .frame(page_frame())
            .show(ui, |ui| {
                let mut area = egui::ScrollArea::vertical()
                    .id_salt(("page", view))
                    .auto_shrink([false, false]);
                if fresh {
                    area = area.vertical_scroll_offset(0.0);
                }
                area.show(ui, |ui| entering(ui, enter, |ui| add(self, ui)));
            });
    }
}

impl XStreamPadApp {
    fn status_line(&self) -> String {
        if !self.bg.lock().unwrap().signed_in {
            if let Some(account) = self.ps.as_ref().and_then(|ps|ps.snapshot().account) {
                return format!("PSN · {account} · {} · {} Hz 输入", self.profile().name, self.settings.input_hz);
            }
            return crate::i18n::t("未登录 · 登录后解锁全部功能").to_string();
        }
        let consoles = if self.settings.external_mapping {
            crate::i18n::t("本地虚拟手柄输出").to_string()
        } else { match self.console_state().0 {
            None => crate::i18n::t("查找游戏机…").to_string(),
            Some(Ok(l)) => format!("{} console{}", l.len(), if l.len() == 1 { "" } else { "s" }),
            Some(Err(_)) => crate::i18n::t("游戏机不可用").to_string(),
        }};
        let hz = if crate::i18n::is_en() { "Hz input" } else { crate::i18n::t("Hz 输入") };
        let signed = crate::i18n::t("已登录");
        format!(
            "{signed} · {consoles} · {} · {} {hz}",
            crate::i18n::t(&self.profile().name),
            self.settings.input_hz
        )
    }

    // ------------------------------------------------------------------ toasts / autosave

    /// Toasts stack up from the bottom right. Each one slides up and fades in, stays long
    /// enough to read, then fades out while the ones above settle down into its place.
    /// They are only painted: clicks go through to whatever is underneath.
    fn toasts_ui(&mut self, ctx: &egui::Context) {
        self.toasts
            .retain(|t| t.2.elapsed().as_secs_f32() < toast_secs(&t.0));
        if self.toasts.is_empty() {
            return;
        }
        let screen = ctx.content_rect();
        let mut painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("toasts"),
        ));
        let (pad, gap) = (vec2(16.0, 12.0), 6.0);
        let text_w = (screen.width() - 2.0 * 18.0 - 2.0 * pad.x).clamp(80.0, 380.0);
        let mut bottom = screen.bottom() - 42.0;
        // When the next frame is needed: now while something moves, else when the next
        // toast starts to leave.
        let mut wake = f32::INFINITY;
        for (msg, err, born) in self.toasts.iter().rev() {
            let age = born.elapsed().as_secs_f32();
            let left = toast_secs(msg) - age;
            let (t_in, t_out) = toast_phase(age, left);
            wake = wake.min(if t_in < 1.0 || t_out < 1.0 {
                0.0
            } else {
                left - motion::SLOW
            });
            let shown = t_in * t_out;
            let galley = painter.layout(crate::i18n::t(msg).to_string(), medium(14.5), INK, text_w);
            let size = galley.size() + 2.0 * pad;
            let rect = egui::Rect::from_min_size(
                egui::pos2(
                    screen.right() - 18.0 - size.x,
                    bottom - size.y + 12.0 * (1.0 - t_in),
                ),
                size,
            );
            painter.set_opacity(shown);
            painter.add(
                egui::Shadow {
                    offset: [0, 3],
                    blur: 12,
                    spread: 0,
                    color: Color32::from_black_alpha(22),
                }
                .as_shape(rect, CornerRadius::same(radius::BUTTON)),
            );
            painter.rect(
                rect,
                CornerRadius::same(radius::BUTTON),
                KEY,
                Stroke::new(1.5, if *err { SIGNAL } else { EDGE }),
                egui::StrokeKind::Inside,
            );
            painter.galley(rect.min + pad, galley, INK);
            // An arriving toast makes room gradually, a leaving one gives it back the same way.
            bottom -= (size.y + gap) * shown;
        }
        if wake <= 0.0 {
            ctx.request_repaint_after(motion::FRAME);
        } else {
            ctx.request_repaint_after(Duration::from_secs_f32(wake.min(60.0)));
        }
    }

    fn mark_dirty(&mut self) {
        self.editor.dirty_since = Some(Instant::now());
        for layer in &mut self.profiles[self.current].layers {
            for binding in &mut layer.bindings {
                binding.normalize_combo();
            }
        }
        let p = self.profile().clone();
        if let Some(t) = self.editor.test.as_mut() {
            t.mapper.set_profile(p);
        }
    }

    fn autosave(&mut self) {
        if let Some(t) = self.editor.dirty_since {
            if t.elapsed() > Duration::from_millis(500) {
                self.flush_profile();
            } else {
                self.ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
    }

    fn save_current_profile(&mut self) -> bool {
        match self.storage.save_profile(&self.profiles[self.current]) {
            Ok(()) => {
                self.editor.dirty_since = None;
                true
            }
            Err(e) => {
                self.toast(crate::i18n::format_bilingual!("无法保存配置：{e:#}", "Could not save profile: {e:#}"), true);
                false
            }
        }
    }

    fn flush_profile(&mut self) -> bool {
        self.editor.dirty_since.is_none() || self.save_current_profile()
    }

    fn select_profile(&mut self, i: usize) {
        if !self.flush_profile() {
            return;
        }
        self.current = i.min(self.profiles.len() - 1);
        self.settings.last_profile = self.profiles[self.current].id.clone();
        self.save_settings();
        self.editor = Editor {
            selected: Some(0),
            ..Default::default()
        };
    }

    fn import_profile_file(&mut self, path: &std::path::Path) -> bool {
        if !self.flush_profile() { return false; }
        match self.storage.import_profile(path) {
            Ok(p) => {
                let name = p.display_file_name();
                self.profiles = self.storage.profiles();
                let i = self.profiles.iter().position(|x| x.id == p.id).unwrap_or(0);
                self.select_profile(i);
                self.toast(crate::i18n::format_bilingual!("已加载配置副本：{name}", "Loaded profile copy: {name}"), false);
                true
            }
            Err(e) => {
                self.toast(crate::i18n::format_bilingual!("加载失败：{e:#}", "Could not load profile: {e:#}"), true);
                false
            }
        }
    }

    fn create_profile_file(&mut self, path: &std::path::Path) -> bool {
        if !self.flush_profile() { return false; }
        match self.storage.create_profile_file(path) {
            Ok(p) => {
                let name = p.display_file_name();
                self.profiles = self.storage.profiles();
                let i = self.profiles.iter().position(|x| x.id == p.id).unwrap_or(0);
                self.select_profile(i);
                self.toast(crate::i18n::format_bilingual!("已新建并载入：{name}", "Created and loaded: {name}"), false);
                true
            }
            Err(e) => {
                self.toast(crate::i18n::format_bilingual!("新建失败：{e:#}", "Could not create profile: {e:#}"), true);
                false
            }
        }
    }

    fn load_profile_dialog(&mut self) {
        if !self.flush_profile() { return; }
        if let Some(path) = rfd::FileDialog::new()
            .set_title(crate::i18n::t("加载键鼠配置文件"))
            .add_filter(crate::i18n::t("键鼠配置文件"), &["json"])
            .pick_file()
        { self.import_profile_file(&path); }
    }

    fn new_profile_dialog(&mut self) {
        if !self.flush_profile() { return; }
        if let Some(path) = rfd::FileDialog::new()
            .set_title(crate::i18n::t("新建键鼠配置文件"))
            .set_file_name(crate::i18n::t("新建配置.json"))
            .add_filter(crate::i18n::t("键鼠配置文件"), &["json"])
            .save_file()
        { self.create_profile_file(&path); }
    }

    fn add_profile(&mut self, from: Profile, name: &str) {
        // Reloading the list below would drop an edit still waiting to be saved.
        if !self.flush_profile() {
            return;
        }
        let mut p = from;
        p.id = format!(
            "my-{}",
            uuid::Uuid::new_v4()
                .simple()
                .to_string()
                .get(..8)
                .unwrap_or("x")
        );
        p.name = name.to_string();
        p.file_name = format!("{name}.json");
        p.builtin = false;
        if let Err(e) = self.storage.save_profile(&p) {
            self.toast(crate::i18n::format_bilingual!("无法保存：{e:#}", "Could not save: {e:#}"), true);
            return;
        }
        self.profiles = self.storage.profiles();
        let i = self.profiles.iter().position(|x| x.id == p.id).unwrap_or(0);
        self.select_profile(i);
    }

    // ------------------------------------------------------------------ sign in

    fn sign_in_page(&mut self, ui: &mut Ui) {
        let (busy, err, code) = {
            let b = self.bg.lock().unwrap();
            (b.auth_busy, b.auth_error.clone(), b.device_code.clone())
        };
        title(ui, crate::i18n::t("登录"),
            crate::i18n::t("用你 Xbox 上登录的微软帐户。"),
        );
        let mut copy = false;
        let mut open: Option<String> = None;
        let mut start = false;
        let mut skip = false;
        narrow(ui, 560.0, |ui| {
            if let Some(c) = &code {
                section(ui, crate::i18n::t("用手机或电脑"));
                group(ui, |ui| {
                    let url = c
                        .verification_uri
                        .trim_start_matches("https://")
                        .to_string();
                    let r = row(
                        ui,
                        true,
                        &crate::i18n::format_bilingual!("打开 {url}", "Open {url}"),
                        crate::i18n::t("请手动打开网址"),
                        RowOptions {
                            lead: Lead::Key("1".into(), false),
                            ..RowOptions::link()
                        },
                        |_| {},
                    );
                    if r.clicked() {
                        open = Some(c.verification_uri.clone());
                    }
                    row(
                        ui,
                        false,
                        crate::i18n::t("输入此代码"),
                        "",
                        RowOptions {
                            lead: Lead::Key("2".into(), true),
                            ..Default::default()
                        },
                        |ui| {
                            copy =
                                keycap_sized(ui, "Copy", bold(14.0), 28.0, false, true).clicked();
                        },
                    );
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 15,
                            right: 15,
                            top: 4,
                            bottom: 18,
                        })
                        .show(ui, |ui| {
                            let n = c.user_code.chars().count() as f32;
                            centered_row(ui, n * 56.0, |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                for ch in c.user_code.chars() {
                                    keycap_sized(
                                        ui,
                                        &ch.to_string(),
                                        mono(24.0),
                                        48.0,
                                        false,
                                        false,
                                    );
                                }
                            });
                        });
                });
                centered_row(ui, 220.0, |ui| {
                    spinner(ui);
                    hint(ui, crate::i18n::t("等待你登录…"));
                });
            } else {
                ui.add_space(space::XS);
                centered_row(ui, 300.0, |ui| {
                    start = busy_button(
                        ui,
                        if busy {
                            crate::i18n::t("联系微软中…")
                        } else {
                            crate::i18n::t("微软帐户登录")
                        },
                        300.0,
                        SIGNAL,
                        SIGNAL_EDGE,
                        busy,
                    )
                    .clicked()
                        && !busy;
                });
                if let Some(e) = &err {
                    ui.add_space(space::S);
                    ui.vertical_centered(|ui| error_text(ui, e));
                }
                ui.add_space(space::L);
            }
            ui.vertical_centered(|ui| {
                skip = secondary(ui, crate::i18n::t("跳过"), 140.0).clicked();
                hint(ui, crate::i18n::t("跳过后可查看首页，登录后解锁全部功能。"));
                if secondary(ui, "PlayStation 登录 / 配对（测试）", 300.0).clicked() {
                    self.open_ps();
                }
            });
            ui.add_space(space::L);
            section(ui, crate::i18n::t("开始之前"));
            setup_group(ui);
        });
        if skip {
            self.login_skipped = true;
            self.play_on_start = false;
            self.page = Page::Home;
        }
        if start {
            self.sign_in();
        }
        if let Some(u) = open {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&u));
        }
        if copy {
            if let Some(c) = code {
                ui.ctx().copy_text(c.user_code);
                self.toast(crate::i18n::t("已复制"), false);
            }
        }
    }

    // ------------------------------------------------------------------ home

    /// 低延迟键鼠：关闭可选画面处理，提高输入频率。
    fn apply_low_latency(&mut self, on: bool) {
        self.settings.low_latency = on;
        if on {
            self.settings.pc_bitrate = 3000;
            self.settings.pc_high_quality = false;
            self.settings.pc_cleanup = false;
            self.settings.pc_cleanup_strong = false;
            self.settings.pc_sharpen = false;
            self.settings.pc_gpu_decode = true;
            self.settings.input_hz = 1000;
        } else {
            self.settings.pc_bitrate = 0;
            self.settings.pc_high_quality = true;
            self.settings.pc_gpu_decode = false;
            self.settings.input_hz = 120;
        }
        // 码率热切换：靠 REMB 告诉主机能收多少
        if let Some(sess) = self.session.as_ref() {
            let bps = if !on {
                60_000_000
            } else if sess.shared.video_off.load(std::sync::atomic::Ordering::Relaxed) {
                600_000
            } else {
                4_000_000
            };
            sess.shared
                .remb_bps
                .store(bps, std::sync::atomic::Ordering::Relaxed);
        }
        self.save_settings();
    }

    fn home_page(&mut self, ui: &mut Ui) {
        let should_scan_ps = self.bg.lock().unwrap().ps_consoles.is_none();
        if should_scan_ps { self.load_ps_consoles(); }
        let (ps_consoles, ps_loading) = {
            let b = self.bg.lock().unwrap();
            (b.ps_consoles.clone(), b.ps_consoles_loading)
        };
        let ps_list = ps_consoles.as_ref().and_then(|result| result.as_ref().ok()).cloned().unwrap_or_default();
        let ps_error = ps_consoles.and_then(Result::err);
        let mut refresh_ps = false;
        let mut choose_ps: Option<String> = None;
        let guest = self.guest_mode();
        let (consoles, loading) = self.console_state();
        if !self.settings.external_mapping && consoles.is_none() && !loading {
            self.load_consoles();
        }
        let list: Vec<ConsoleInfo> = match &consoles {
            Some(Ok(l)) => l.clone(),
            _ => vec![],
        };
        let platform_name = "Xbox".to_string();
        let selected = list
            .iter()
            .find(|c| c.server_id == self.settings.last_console)
            .or(list.first())
            .cloned();
        // --play: one-click start (e.g. a desktop shortcut) on the last console, last mode.
        // A plugin console may only show up once the plugins have answered: wait for them
        // before giving up.
        if !guest && self.play_on_start && self.settings.external_mapping {
            self.play_on_start = false;
            self.start_session(local_console(), PlayMode::Tv);
            return;
        }
        if !guest && self.play_on_start && consoles.is_some() {
            let found = list
                .iter()
                .find(|c| c.server_id == self.settings.last_console)
                .cloned();
            self.play_on_start = false;
            if let Some(c) = found {
                let mode = self.settings.last_mode;
                self.start_session(c, mode);
                return;
            }
        }

        let p = self.profile().clone();
        let mut play = false;
        let mut pick_console: Option<String> = None;
        let mut wake = false;
        let mut refresh = false;
        let mut pick_profile: Option<usize> = None;
        let mut pick_mode: Option<PlayMode> = None;
        let mut go: Option<Page> = None;
        let mode = self.settings.last_mode;
        let external = self.settings.external_mapping;
        let mut choose_external = None;
        let mut capture_card = self.settings.capture_card;

        // ---------------- 左上角：账户 / 主机状态面板 ----------------
        let (signed_in, gamertag) = {
            let b = self.bg.lock().unwrap();
            (b.signed_in, b.gamertag.clone())
        };
        if signed_in && gamertag.is_none() && !self.tried_gamertag {
            self.tried_gamertag = true;
            self.fetch_gamertag();
        }
        let account = gamertag.unwrap_or_else(|| {
            if signed_in { crate::i18n::t("读取中…").to_string() } else { crate::i18n::t("未登录").to_string() }
        });
        let console_name = selected
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| crate::i18n::t("未选择").into());
        let power = match selected.as_ref().map(|c| c.power_state.as_str()) {
            Some("On") => crate::i18n::t("在线"),
            Some("ConnectedStandby") => crate::i18n::t("待机"),
            Some("Asleep") | Some("Off") => crate::i18n::t("睡眠"),
            _ => crate::i18n::t("未知"),
        };
        let conn = if self.session.is_some() { crate::i18n::t("串流中") } else { crate::i18n::t("未连接") };
        let ll_now = self.settings.low_latency;
        let profile_names: Vec<String> = self.profiles.iter().map(|p| crate::i18n::t(&p.name).to_string()).collect();
        let cur_profile = self.current;
        let mut pick_profile2: Option<usize> = None;
        let mut toggle_ll: Option<bool> = None;
        let status_width = if ui.available_width() < 1000.0 { 200.0 } else { 228.0 };

        egui::Area::new(egui::Id::unique("home-status-panel"))
            .anchor(egui::Align2::LEFT_TOP, vec2(16.0, 84.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(KEY)
                    .stroke(Stroke::new(1.0, EDGE))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(status_width);
                        ui.label(RichText::new(crate::i18n::t("账户")).font(mono(11.0)).color(MUTED));
                        ui.label(
                            RichText::new(if signed_in { crate::i18n::t("已登录") } else { crate::i18n::t("未登录") })
                                .font(bold(14.0))
                                .color(if signed_in { OK } else { SIGNAL_TEXT }),
                        );
                        ui.label(
                            RichText::new(crate::i18n::label_value("账号：", "Account: ", &account))
                                .font(body(12.0))
                                .color(INK),
                        );
                        ui.add_space(6.0);
                        ui.label(RichText::new(crate::i18n::t("主机")).font(mono(11.0)).color(MUTED));
                        ui.label(RichText::new(&console_name).font(bold(13.0)).color(INK));
                        ui.label(
                            RichText::new(crate::i18n::label_value("状态：", "State: ", &power))
                                .font(body(12.0))
                                .color(LABEL),
                        );
                        ui.label(
                            RichText::new(crate::i18n::label_value("连接：", "Link: ", conn))
                                .font(body(12.0))
                                .color(LABEL),
                        );
                        ui.add_space(8.0);
                        if gear_button(ui).clicked() {
                            go = Some(Page::More);
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new(crate::i18n::t("手柄方案")).font(mono(11.0)).color(MUTED));
                        ui.add_enabled_ui(!guest, |ui| {
                            egui::ComboBox::from_id_salt("home-profile-pick")
                                .selected_text(
                                    profile_names
                                        .get(cur_profile)
                                        .cloned()
                                        .unwrap_or_else(|| crate::i18n::t("默认").into()),
                                )
                                .width(status_width - 28.0)
                                .show_ui(ui, |ui| {
                                    for (i, n) in profile_names.iter().enumerate() {
                                        if ui.selectable_label(i == cur_profile, n).clicked() {
                                            pick_profile2 = Some(i);
                                        }
                                    }
                                });
                        });
                    });
            });

        if !crate::i18n::is_en() { self.desktop.home(ui, &p, guest); }
        self.desktop.tutorial_link(ui);

        // LAN-discovered PlayStation hosts remain visible on the home page so
        // testers can verify discovery without entering the Xbox account flow.
        egui::Area::new(egui::Id::unique("ps-lan-discovery"))
            .anchor(egui::Align2::RIGHT_BOTTOM, [-20.0, -46.0])
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(KEY)
                    .stroke(Stroke::new(1.0, EDGE))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("PS 局域网主机").font(bold(15.0)).color(INK));
                            if ui.small_button(if ps_loading { "搜索中…" } else { "刷新" }).clicked() {
                                refresh_ps = true;
                            }
                            if ui.small_button("登录 / 配对").clicked() { self.open_ps(); }
                        });
                        ui.add_space(4.0);
                        if let Some(error) = &ps_error {
                            ui.label(RichText::new(format!("局域网搜索失败：{error}")).font(body(12.0)).color(SIGNAL_TEXT));
                        } else if ps_list.is_empty() {
                            ui.label(RichText::new(if ps_loading { "正在广播搜索 PS4 / PS5…" } else { "暂未发现主机。请确认电脑与主机在同一局域网，并已启用远程游玩。" }).font(body(12.0)).color(LABEL));
                        }
                        for console in &ps_list {
                            let key = format!("{}:{}", console.id, console.address);
                            let selected = self.settings.ps_last_host == key;
                            let label = format!("{} · {}  ({})", console.model.label(), console.name, console.address);
                            if ui.selectable_label(selected, label).clicked() {
                                choose_ps = Some(key);
                            }
                        }
                        if !self.settings.ps_last_host.is_empty() {
                            let found = ps_list.iter().any(|console| self.settings.ps_last_host == format!("{}:{}", console.id, console.address));
                            ui.separator();
                            ui.label(RichText::new(if found { "已选设备 · 已同步" } else { "已选设备 · 当前广播未发现" }).font(body(12.0)).color(if found { OK } else { MUTED }));
                        }
                    });
            });
        if refresh_ps {
            self.bg.lock().unwrap().ps_consoles = None;
            self.load_ps_consoles();
        }
        if let Some(key) = choose_ps {
            if let Some(console) = ps_list.iter().find(|c| key == format!("{}:{}",c.id,c.address)) {
                self.ps_panel.address = console.address.to_string();
                self.ps_panel.generation = if console.model == crate::ps_discovery::Model::Ps5 { 5 } else { 4 };
                self.ps_panel.chosen = console.id.clone();
            }
            self.settings.ps_last_host = key;
            self.save_settings();
        }
        let xbox_signed_in=self.bg.lock().unwrap().signed_in;
        ui.add_enabled_ui(!guest && xbox_signed_in, |ui| {
            ui.add_space((ui.available_height() * 0.24).max(30.0));
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 14.0;
                // 模式切换：串流直连 / 低延迟键鼠
                centered_row(ui, 356.0, |ui| {
                    if button3d(
                        ui,
                        crate::i18n::t("串流直连"),
                        168.0,
                        if !ll_now && !external { SIGNAL } else { KEY },
                        if !ll_now && !external { SIGNAL_EDGE } else { EDGE },
                        true,
                    )
                    .clicked()
                    {
                        choose_external = Some(false);
                        toggle_ll = Some(false);
                    }
                    if button3d(
                        ui,
                        crate::i18n::t("低延迟键鼠"),
                        168.0,
                        if ll_now && !external { SIGNAL } else { KEY },
                        if ll_now && !external { SIGNAL_EDGE } else { EDGE },
                        true,
                    )
                    .clicked()
                    {
                        choose_external = Some(false);
                        toggle_ll = Some(true);
                    }
                });
                centered_row(ui, 356.0, |ui| {
                    if button3d(ui, crate::i18n::t("Veyra 联动"), 356.0,
                        if external { SIGNAL } else { KEY }, if external { SIGNAL_EDGE } else { EDGE }, true).clicked() {
                        choose_external = Some(true);
                    }
                });
                if external && !crate::i18n::is_en() {
                    ui.label(RichText::new("X流柄在本机创建临时虚拟手柄，由 Veyra 读取并转发到 Xbox。").font(body(15.0)).color(INK));
                    ui.label(RichText::new("主机连接和串流画面均由 Veyra 负责，无需在 X流柄中连接主机。").font(body(15.0)).color(INK));
                    ui.label(RichText::new("使用 Veyra 的 Xbox 串流画面时，请选择此模式，避免建立第二条 Xbox 串流连接抢占通道。").font(bold(15.0)).color(SIGNAL_TEXT));
                } else if external {
                    ui.label(RichText::new(crate::i18n::t("仅输出虚拟手柄，由 Veyra 连接 Xbox 和显示画面。")).font(body(14.0)).color(LABEL));
                }
                // Console line
                if external {
                    if crate::i18n::is_en() { hint(ui, crate::i18n::t("由 Veyra 管理 Xbox 连接，无需在这里选择主机。")); }
                } else { match (&consoles, &selected) {
                    (None, _) if guest => {
                        hint(ui, crate::i18n::t("登录后可连接主机并使用键鼠功能。"));
                    }
                    (None, _) => {
                        // Measured, so spinner and text sit centred together whatever the name is.
                        let text = crate::i18n::format_bilingual!("正在查找你的 {platform_name}…", "Finding your {platform_name}…");
                        let galley = ui.painter().layout_no_wrap(text, body(18.0), MUTED);
                        let w = 18.0 + space::S + galley.size().x;
                        let (rect, _) = ui.allocate_exact_size(
                            vec2(w, galley.size().y.max(18.0)),
                            egui::Sense::hover(),
                        );
                        spinner_at(ui, egui::pos2(rect.left() + 9.0, rect.center().y), 7.0, MUTED);
                        ui.painter().galley(
                            egui::pos2(
                                rect.left() + 18.0 + space::S,
                                rect.center().y - galley.size().y / 2.0,
                            ),
                            galley,
                            MUTED,
                        );
                    }
                    (Some(Err(e)), _) => {
                        ui.label(
                            RichText::new(crate::i18n::format_bilingual!("无法连接 {platform_name} 服务", "Could not connect to {platform_name}"))
                                .font(bold(18.0))
                                .color(INK),
                        );
                        error_text(ui, e);
                        if small_link(ui, crate::i18n::t("重试")).clicked() {
                            refresh = true;
                        }
                    }
                    (Some(Ok(_)), None) => {
                        ui.label(
                            RichText::new(crate::i18n::t("未找到机型"))
                                .font(bold(18.0))
                                .color(INK),
                        );
                        if platform_name == "Xbox" {
                            if small_link(ui, crate::i18n::t("设置你的Xbox")).clicked() {
                                go = Some(Page::Setup);
                            }
                        } else {
                            hint(
                                ui,
                                &format!(
                                    "Make sure your {platform_name} is on (or resting) with remote play \
                                     turned on, and on the same network as this PC."
                                ),
                            );
                        }
                    }
                    (Some(Ok(_)), Some(c)) => {
                        let state = match c.power_state.as_str() {
                            "On" => "Ready",
                            "ConnectedStandby" => crate::i18n::t("睡眠"),
                            other => other,
                        };
                        let resp = inline_picker_suffix(
                            ui,
                            "",
                            &format!("{} · {}", short_console(c), c.name),
                            &format!("  ·  {state}"),
                            19.0,
                        );
                        egui::Popup::menu(&resp).show(|ui| {
                            ui.set_min_width(260.0);
                            for c in &list {
                                let label =
                                    format!("{} · {}  ({})", short_console(c), c.name, c.power_label());
                                if ui
                                    .selectable_label(Some(c) == selected.as_ref(), label)
                                    .clicked()
                                {
                                    pick_console = Some(c.server_id.clone());
                                }
                            }
                            ui.separator();
                            if c.power_state != "On" && ui.button(crate::i18n::t("唤醒此主机")).clicked() {
                                wake = true;
                            }
                            if ui.button(crate::i18n::t("重新查找主机")).clicked() {
                                refresh = true;
                            }
                        });
                    }
                }

                }
                if play_button(ui, if external { crate::i18n::t("启动映射") } else { "Play" }, external || selected.is_some()).clicked() {
                    play = true;
                }

                let game = if p.game.is_empty() {
                    crate::i18n::t(&p.name).to_string()
                } else {
                    format!("{} · {}", crate::i18n::t(&p.name), short_game(&p.game))
                };
                let resp = inline_picker(ui, "Game", &game, 18.0);
                egui::Popup::menu(&resp).show(|ui| {
                    ui.set_min_width(260.0);
                    for (i, q) in self.profiles.iter().enumerate() {
                        if ui.selectable_label(i == self.current, crate::i18n::t(&q.name)).clicked() {
                            pick_profile = Some(i);
                        }
                    }
                    ui.separator();
                    if ui.button(crate::i18n::t("管理游戏…")).clicked() {
                        go = Some(Page::Profiles);
                    }
                });

                if !external || crate::i18n::is_en() {
                let picture = if mode == PlayMode::Tv {
                    crate::i18n::t("在电视上")
                } else {
                    crate::i18n::t("在这台电脑上")
                };
                let resp = ui.add_enabled_ui(!external, |ui| inline_picker(ui, "Picture", picture, 18.0)).inner;
                egui::Popup::menu(&resp).show(|ui| {
                    ui.set_min_width(220.0);
                    if ui
                        .selectable_label(mode == PlayMode::Tv, crate::i18n::t("在电视上（电视模式）"))
                        .clicked()
                    {
                        pick_mode = Some(PlayMode::Tv);
                    }
                    if ui
                        .selectable_label(mode == PlayMode::Pc, crate::i18n::t("在这台电脑上（电脑模式）"))
                        .clicked()
                    {
                        pick_mode = Some(PlayMode::Pc);
                    }
                });
                ui.add_enabled_ui(mode == PlayMode::Tv && !external, |ui| {
                    ui.checkbox(&mut capture_card, crate::i18n::t("采集卡模式"))
                        .on_hover_text(crate::i18n::t("仅电视模式可用：采集卡显示 HDMI 画面，本软件直接发送 Xbox 控制。"));
                });

                ui.add_space(6.0);
                ui.label(
                    RichText::new(if external {
                        crate::i18n::t("Veyra 串流请选此模式，避免建立第二条 Xbox 连接。")
                    } else if mode == PlayMode::Tv && capture_card {
                        if crate::i18n::is_en(){crate::i18n::t("采集卡负责画面；本软件不解码、不播放串流画面或声音。")}else{"使用采集卡时，推荐勾选此项。画面由采集卡采集，X流柄通过串流连接发送键鼠映射输入，不在电脑上播放画面或声音，也不调用硬件视频解码。"}
                    } else if mode == PlayMode::Tv {
                        if crate::i18n::is_en(){crate::i18n::t("画面在电视上。")}else{"画面在电视上，使用主机原生串流连接传输键鼠映射输入。"}
                    } else {
                        crate::i18n::t("画面会在本机单独窗口中打开。")
                    })
                    .font(body(17.0))
                    .color(MUTED),
                );
                }
                let m = &p.mouse;
                let (global, view_x, view_y, aim_x, aim_y) = (
                    m.global_sensitivity, m.sensitivity, m.view_vertical(), m.aim_horizontal(), m.aim_vertical()
                );
                let sensitivity_summary = if crate::i18n::is_en() {
                    format!("Sensitivity · Global {global:.2}× · View {view_x:.2}/{view_y:.2} · Aim {aim_x:.2}/{aim_y:.2}")
                } else {
                    format!("灵敏度设置 · 全局 {global:.2}× · 视角 {view_x:.2}/{view_y:.2} · 瞄准 {aim_x:.2}/{aim_y:.2}")
                };
                if small_link(ui, &sensitivity_summary).clicked() {
                    go = Some(Page::Mouse);
                }
            });
        });

        if refresh {
            self.load_consoles();
        }
        if wake {
            if let Some(c) = &selected {
                self.wake(c.server_id.clone(), c.name.clone());
            }
        }
        if let Some(id) = pick_console {
            self.settings.last_console = id;
            self.save_settings();
        }
        if let Some(i) = pick_profile {
            self.select_profile(i);
        }
        if let Some(m) = pick_mode {
            self.settings.last_mode = m;
            self.save_settings();
        }
        if let Some(pg) = go {
            self.page = pg;
        }
        if play {
            if external {
                self.start_session(local_console(), PlayMode::Tv);
            } else if let Some(c) = selected {
                self.start_session(c, self.settings.last_mode);
            }
        }
        if let Some(on) = toggle_ll {
            self.apply_low_latency(on);
        }
        if let Some(on) = choose_external {
            self.settings.external_mapping = on;
            self.save_settings();
        }
        if capture_card != self.settings.capture_card {
            self.settings.capture_card = capture_card;
            self.save_settings();
        }
        if let Some(i) = pick_profile2 {
            self.select_profile(i);
        }
    }

    fn more_page(&mut self, ui: &mut Ui) {
        let guest = self.guest_mode();
        let p = self.profile().clone();
        let switch_lang = settings_header(ui, &p.name, !guest).clicked();
        if switch_lang {
            self.settings.lang_en = !self.settings.lang_en;
            crate::i18n::set_lang(self.settings.lang_en);
            ui.ctx().send_viewport_cmd(ViewportCommand::Title(crate::i18n::t("X流柄").to_string()));
            self.save_settings();
        }
        let mut go: Option<Page> = None;
        let mut sign_out = false;
        let mut login = false;
        crate::support::settings_columns(ui, |ui| {
            if guest {
                hint(ui, crate::i18n::t("未登录 · 登录后解锁全部功能"));
                ui.add_space(space::S);
            }
            ui.add_enabled_ui(!guest, |ui| {
                section(ui, crate::i18n::t("本游戏"));
                group(ui, |ui| {
                    for (i, (pg, t, s)) in [
                        (Page::Keys, crate::i18n::t("按键绑定"), crate::i18n::t("哪个键按下什么")),
                        (
                            Page::Mouse,
                            crate::i18n::t("灵敏度"),
                            crate::i18n::t("灵敏度、死区与瞄准"),
                        ),
                        (
                            Page::PressOnce,
                            crate::i18n::t("按一次即可"),
                            crate::i18n::t("按钮保持按下，直到你再按一次"),
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if row(ui, i == 0, t, s, RowOptions::link(), |_| {}).clicked() {
                            go = Some(pg);
                        }
                    }
                });
                section(ui, crate::i18n::t("这台电脑"));
                group(ui, |ui| {
                    let mut rows = vec![
                        (
                            Page::Picture,
                            crate::i18n::t("画面与连接"),
                            crate::i18n::t("电视模式、电脑模式与输入"),
                        ),
                        (Page::Consoles, crate::i18n::t("哪台主机？"), crate::i18n::t("选择要玩的主机")),
                    ];
                    rows.push((Page::Setup, crate::i18n::t("Xbox 设置"), crate::i18n::t("远程功能与电源模式")));
                    if !crate::i18n::is_en() {
                        rows.push((Page::Dependencies, "运行依赖管理", "检查虚拟手柄、安装或移除运行组件"));
                        rows.push((Page::Extras, "更多设置", "后台运行和映射提示音"));
                    }
                    for (i, (pg, t, s)) in rows.into_iter().enumerate() {
                        if row(ui, i == 0, t, s, RowOptions::link(), |_| {}).clicked() {
                            go = Some(pg);
                        }
                    }
                });
            });
            section(ui, crate::i18n::t("账户"));
            group(ui, |ui| {
                let account_clicked = row(
                    ui,
                    true,
                    crate::i18n::t(if guest { crate::i18n::t("账号登录") } else { crate::i18n::t("退出登录") }),
                    crate::i18n::t("微软帐户"),
                    RowOptions {
                        danger: !guest,
                        ..RowOptions::link()
                    },
                    |_| {},
                )
                .clicked();
                login = guest && account_clicked;
                sign_out = !guest && account_clicked;
            });
        }, |ui| self.support.show(ui, !guest));
        if login {
            self.login_skipped = false;
            self.page = Page::Home;
        }
        if let Some(pg) = go {
            self.page = pg;
        }
        if sign_out && confirm(crate::i18n::t("退出你的微软帐户？")) {
            let auth = self.auth.clone();
            self.rt.block_on(auth.sign_out());
            *self.bg.lock().unwrap() = Bg::default();
            self.login_skipped = false;
            self.page = Page::Home;
        }
    }

    fn consoles_page(&mut self, ui: &mut Ui) {
        let (consoles, loading) = self.console_state();
        if consoles.is_none() && !loading {
            self.load_consoles();
        }
        ui.add_space((ui.available_height() * 0.18).max(20.0));
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(crate::i18n::t("哪台主机？"))
                    .font(display(34.0))
                    .color(INK),
            );
        });
        ui.add_space(18.0);
        let mut pick: Option<ConsoleInfo> = None;
        let mut wake: Option<ConsoleInfo> = None;
        let mut refresh = false;
        match &consoles {
            Some(Ok(list)) if !list.is_empty() => {
                // Many consoles wrap onto more lines instead of running out of the window.
                for line in list.chunks(per_line(ui.available_width(), 220.0, space::L)) {
                    let w = line.len() as f32 * (220.0 + space::L) - space::L;
                    centered_row(ui, w, |ui| {
                        ui.spacing_mut().item_spacing.x = space::L;
                        for c in line {
                            ui.vertical(|ui| {
                                ui.set_width(220.0);
                                ui.spacing_mut().item_spacing.y = space::S;
                                let r = if c.server_id == self.settings.last_console {
                                    primary(ui, &c.name, 220.0)
                                } else {
                                    secondary(ui, &c.name, 220.0)
                                };
                                if r.clicked() {
                                    pick = Some(c.clone());
                                }
                                hint(ui, &format!("{} · {}", c.type_label(), c.power_label()));
                                if c.power_state != "On" && small_link(ui, "Wake").clicked() {
                                    wake = Some(c.clone());
                                }
                            });
                        }
                    });
                    ui.add_space(space::M);
                }
            }
            Some(Ok(_)) => {
                let msg = crate::i18n::t("未找到主机。请检查 Xbox 的设置。").to_string();
                ui.vertical_centered(|ui| hint(ui, &msg));
            }
            Some(Err(e)) => {
                ui.vertical_centered(|ui| error_text(ui, e));
            }
            None => {
                ui.vertical_centered(|ui| {
                    spinner(ui);
                });
            }
        }
        ui.add_space(space::M);
        ui.vertical_centered(|ui| {
            if small_link(ui, crate::i18n::t("重新查找主机")).clicked() {
                refresh = true;
            }
        });
        if refresh {
            self.load_consoles();
        }
        if let Some(c) = wake {
            self.wake(c.server_id.clone(), c.name.clone());
        }
        if let Some(c) = pick {
            self.settings.last_console = c.server_id;
            self.save_settings();
            self.page = Page::Home;
        }
    }

    fn press_once_page(&mut self, ui: &mut Ui) {
        let cur = self.current;
        let p_name = self.profiles[cur].name.clone();
        title(ui, crate::i18n::t("按一次即可"),
            crate::i18n::t("按钮保持按下，直到你再按一次。"),
        );
        let mut changed = false;
        narrow(ui, 600.0, |ui| {
            let p = &mut self.profiles[cur];
            for li in 0..p.layers.len() {
                let lname = p.layers[li].name.clone();
                section(ui, &format!("{p_name} · {lname}"));
                group(ui, |ui| {
                    let mut first = true;
                    for b in p.layers[li].bindings.iter_mut() {
                        if b.input.is_empty()
                            || matches!(b.action, Action::None)
                            || b.input.starts_with("Wheel")
                        {
                            continue;
                        }
                        let sub = format!("{} · {}", input_label(&b.input), binding_chip_text(b));
                        let title = b.title().to_string();
                        control_row(ui, first, &title, &sub, |ui| {
                            let mut on = b.mode == BindMode::Toggle;
                            if switch(ui, &mut on).changed() {
                                b.mode = if on { BindMode::Toggle } else { BindMode::Hold };
                                changed = true;
                            }
                        });
                        first = false;
                    }
                });
            }
        });
        if changed {
            self.mark_dirty();
        }
    }

    // ------------------------------------------------------------------ profiles

    fn profiles_page(&mut self, ui: &mut Ui) {
        title(ui, crate::i18n::t("配置"), crate::i18n::t("选择你正在玩的游戏。"));
        let mut select = None;
        let mut changed = false;
        let mut cmd: Option<&str> = None;
        let cur = self.current;
        let names: Vec<(String, String, bool)> = self
            .profiles
            .iter()
            .map(|p| (crate::i18n::t(&p.name).to_string(), crate::i18n::t(&p.game).to_string(), p.builtin))
            .collect();
        let p = &mut self.profiles[cur];
        columns(ui, |ui, col| {
            if col == 0 {
                section(ui, crate::i18n::t("哪个游戏？"));
                group(ui, |ui| {
                    for (i, (name, game, builtin)) in names.iter().enumerate() {
                        let sub = if *builtin {
                            crate::i18n::format_bilingual!("{game} · 内置", "{game} · built-in")
                        } else if game.is_empty() {
                            "Custom".into()
                        } else {
                            game.clone()
                        };
                        if row(
                            ui,
                            i == 0,
                            name,
                            &sub,
                            RowOptions {
                                clickable: true,
                                lead: Lead::Radio(i == cur),
                                ..Default::default()
                            },
                            |_| {},
                        )
                        .clicked()
                        {
                            select = Some(i);
                        }
                    }
                });
            } else {
                section(ui, crate::i18n::t("本配置"));
                group(ui, |ui| {
                    control_row(ui, true, crate::i18n::t("名称"), "", |ui| {
                        changed |= named_text_field(ui, &mut p.name, 220.0, "")
                        .changed();
                    });
                    control_row(ui, false, "Game", "", |ui| {
                        changed |= named_text_field(ui, &mut p.game, 220.0, "")
                        .changed();
                    });
                    if !p.notes.is_empty() {
                        egui::Frame::new()
                            .inner_margin(Margin {
                                left: 15,
                                right: 15,
                                top: 0,
                                bottom: 12,
                            })
                            .show(ui, |ui| hint(ui, &p.notes));
                    }
                });
                section(ui, "Manage");
                group(ui, |ui| {
                    let items: [(&str, &str, &str, bool); 6] = [
                        ("new", crate::i18n::t("新建配置"), crate::i18n::t("创建空白配置文件"), false),
                        ("dup", crate::i18n::t("复制"), crate::i18n::t("复制此配置"), false),
                        ("import", "Import…", crate::i18n::t("载入配置文件"), false),
                        ("export", "Export…", crate::i18n::t("把配置保存为文件"), false),
                        ("folder", crate::i18n::t("打开配置目录"), "", false),
                        (
                            "delete",
                            if p.builtin {
                                crate::i18n::t("恢复默认")
                            } else {
                                "Delete"
                            },
                            "",
                            true,
                        ),
                    ];
                    for (i, (id, t, s, danger)) in items.into_iter().enumerate() {
                        if row(
                            ui,
                            i == 0,
                            t,
                            s,
                            RowOptions {
                                danger,
                                ..RowOptions::link()
                            },
                            |_| {},
                        )
                        .clicked()
                        {
                            cmd = Some(id);
                        }
                    }
                });
            }
        });
        if changed {
            self.mark_dirty();
        }
        if let Some(i) = select {
            self.select_profile(i);
        }
        match cmd {
            Some("new") => self.new_profile_dialog(),
            Some("dup") => {
                self.flush_profile();
                let p = self.profile().clone();
                let name = format!("{} (copy)", p.name);
                self.add_profile(p, &name);
            }
            Some("import") => self.load_profile_dialog(),
            Some("export") => {
                self.flush_profile();
                let p = self.profile().clone();
                if let Some(path) = rfd::FileDialog::new()
                    .set_file_name(format!("{}.json", p.id))
                    .add_filter("Profile", &["json"])
                    .save_file()
                {
                    match serde_json::to_string_pretty(&p)
                        .map_err(anyhow::Error::from)
                        .and_then(|s| std::fs::write(path, s).map_err(anyhow::Error::from))
                    {
                        Ok(()) => self.toast(crate::i18n::t("配置已导出"), false),
                        Err(e) => self.toast(crate::i18n::format_bilingual!("导出失败：{e}", "Export failed: {e}"), true),
                    }
                }
            }
            Some("folder") => open_folder(&self.storage.profile_dir),
            Some("delete") => {
                let p = self.profile().clone();
                let q = if p.builtin {
                    crate::i18n::format_bilingual!("把「{}」恢复成默认设置？", "Restore {} to its defaults?", crate::i18n::t(&p.name))
                } else {
                    format!("Delete “{}”?", p.name)
                };
                if confirm(&q) {
                    self.editor.dirty_since = None;
                    self.storage.delete_profile(&p.id);
                    self.profiles = self.storage.profiles();
                    let i = self.profiles.iter().position(|x| x.id == p.id).unwrap_or(0);
                    self.select_profile(i);
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ keys

    fn new_layer_dialog(&mut self, ui: &mut Ui) {
        let mut create = false;
        let mut cancel = false;
        let current = self.current;
        let response = egui::Modal::new(egui::Id::unique("new-layer-dialog")).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new(crate::i18n::t("新建图层")).font(display(22.0)));
            ui.add_space(12.0);
            let edit = text_field(ui, egui::TextEdit::singleline(&mut self.editor.new_layer)
                .hint_text(crate::i18n::t("图层名称")).desired_width(f32::INFINITY));
            let name = self.editor.new_layer.trim();
            let duplicate = self.profiles[current].layers.iter().any(|l| l.name == name);
            let valid = !name.is_empty() && !duplicate;
            if duplicate { hint(ui, crate::i18n::t("已存在同名图层。")); }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                create = ui.add_enabled(valid, egui::Button::new(crate::i18n::t("添加"))).clicked()
                    || (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && valid);
                cancel = ui.button(crate::i18n::t("取消")).clicked();
            });
        });
        if create {
            self.profiles[current].layers.push(Layer { name: self.editor.new_layer.trim().into(), bindings: vec![] });
            self.editor.layer = self.profiles[current].layers.len() - 1;
            self.editor.selected = None;
            self.editor.key_sel = None;
            self.editor.listening = None;
            self.editor.shortcut_listening = None;
            self.editor.adding_layer = false;
            self.editor.new_layer.clear();
            self.mark_dirty();
        } else if cancel || response.should_close() { self.editor.adding_layer = false; }
    }

    fn keys_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let cur = self.current;

        if self.editor.adding_layer { self.new_layer_dialog(ui); }

        // 调试/截图：XSTREAM_PAD=1 时直接进入弹窗
        if !self.editor.pad_mode && std::env::var_os("XSTREAM_PAD").is_some() && !self.editor.pad_forced {
            self.editor.pad_forced = true;
            self.editor.pad_mode = true;
        }
        // F8：在「按键绑定」和「手柄测试」之间切换（测试时键鼠交给模拟手柄）
        if ctx.input(|i| i.key_pressed(egui::Key::F8)) && !self.editor.adding_layer {
            self.editor.pad_mode = !self.editor.pad_mode;
            if self.editor.pad_mode {
                if self.editor.test.is_none() {
                    self.editor.test = Some(TestPad {
                        mapper: Mapper::new(self.profiles[cur].clone()),
                        captured: false,
                        mods: Default::default(),
                        recording: None,
                        result: String::new(),
                        #[cfg(windows)]
                        local_pad: None,
                    });
                }
                if let Some(t) = self.editor.test.as_mut() {
                    t.mapper.set_profile(self.profiles[cur].clone());
                    t.mapper.select_layer(self.editor.layer);
                    t.mods = Default::default();
                    t.captured = true;
                }
                self.editor.listening = None;
                self.editor.shortcut_listening = None;
                grab_capture(ctx);
            } else {
                if let Some(t) = self.editor.test.as_mut() {
                    t.release_inputs();
                }
                release_capture(ctx);
            }
        }
        let frame_no = self.frame_no;
        if let Some((old, started)) = self.editor.shortcut_listening.clone() {
            if frame_no > started + 1 {
                if let Some(code) = next_input(ctx) {
                    self.editor.shortcut_listening = None;
                    if code != "__cancel" {
                        let target = self.profiles[cur].layer_shortcuts.iter().find(|s| s.input == old)
                            .map(|s| s.target.clone()).unwrap_or(LayerTarget::Next);
                        self.profiles[cur].set_layer_shortcut(&old, None);
                        self.profiles[cur].set_layer_shortcut(&code, Some(target));
                        self.editor.selected = None;
                        self.editor.key_sel = Some(code);
                        self.mark_dirty();
                    }
                }
            } else { reset_next_input(ctx); ctx.request_repaint(); }
        }
        if let Some((li, bi, started)) = self.editor.listening {
            if frame_no > started + 1 {
                if let Some(code) = next_input(ctx) {
                    self.editor.listening = None;
                    if code != "__cancel" {
                        if let Some(b) = self.profiles[cur]
                            .layers
                            .get_mut(li)
                            .and_then(|l| l.bindings.get_mut(bi))
                        {
                            b.input = code;
                        }
                        self.mark_dirty();
                    }
                }
                // Every key, button and wheel event brings a frame by itself; this is only
                // a slow safety net (it used to redraw the page flat out while waiting).
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                reset_next_input(ctx);
                ctx.request_repaint();
            }
        }

        if self.editor.layer >= self.profiles[cur].layers.len() {
            self.editor.layer = 0;
        }
        let li = self.editor.layer;
        let layer_names: Vec<String> = self.profiles[cur]
            .layers
            .iter()
            .map(|l| l.name.clone())
            .collect();
        let p_name = self.profiles[cur].name.clone();

        // F8：手柄模拟弹窗（占主窗口 85%），再按 F8 关闭回到绑定
        if self.editor.pad_mode {
            let screen = ctx.content_rect();
            let w = screen.width() * 0.85;
            let h = screen.height() * 0.85;
            let rect = egui::Rect::from_center_size(screen.center(), vec2(w, h));
            egui::Area::new(egui::Id::unique("pad-modal"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.left_top())
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(KEY)
                        .stroke(Stroke::new(1.5, SIGNAL))
                        .corner_radius(CornerRadius::same(18))
                        .inner_margin(Margin::same(22))
                        .show(ui, |ui| {
                            ui.set_width(w - 44.0);
                            ui.set_height(h - 44.0);
                            if self.editor.test.is_none() {
                                self.editor.test = Some(TestPad {
                                    mapper: Mapper::new(self.profiles[cur].clone()),
                                    captured: false,
                                    mods: Default::default(),
                                    recording: None,
                                    result: String::new(),
                                    #[cfg(windows)]
                                    local_pad: None,
                                });
                            }
                            let now = ctx.input(|i| i.time) * 1000.0;
                            let mut close = false;
                            {
                                let t = self.editor.test.as_mut().unwrap();
                                let input = feed_input(ctx, &mut t.mapper, t.captured, &mut t.mods, now);
                                if t.captured && input.lost_focus {
                                    t.release_inputs();
                                    release_capture(ctx);
                                    close = true;
                                }
                                let f = t.mapper.tick(now);
                                if t.captured {
                                    ctx.request_repaint_after(Duration::from_millis(8));
                                }
                                ui.vertical_centered(|ui| {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(crate::i18n::t("手柄模拟测试"))
                                            .font(display(30.0))
                                            .color(INK),
                                    );
                                    ui.label(
                                        RichText::new(crate::i18n::t("按 F8 返回绑定界面"))
                                            .font(body(14.0))
                                            .color(MUTED),
                                    );
                                    ui.add_space(14.0);
                                    pad_view(ui, &f, (w * 0.55).min(560.0));
                                    ui.label(RichText::new(format!("LT {:>3.0}%    RT {:>3.0}%", f.lt * 100.0, f.rt * 100.0))
                                        .font(mono(18.0)).color(INK));
                                    ui.add_space(10.0);
                                    ui.label(
                                        RichText::new(crate::i18n::format_bilingual!("图层：{}  ·  键鼠已被手柄接管", "Layer: {}  ·  Mouse and keyboard are mapped to the controller",
                                            crate::i18n::layer_name(t.mapper.layer_name())
                                        ))
                                        .font(mono(13.0))
                                        .color(LABEL),
                                    );
                                    ui.add_space(8.0);
                                    if button3d(ui, crate::i18n::t("返回绑定（F8）"), 220.0, SIGNAL, SIGNAL_EDGE, true)
                                        .clicked()
                                    {
                                        close = true;
                                    }
                                });
                            }
                            if close {
                                self.editor.pad_mode = false;
                                if let Some(t) = self.editor.test.as_mut() {
                                    t.release_inputs();
                                }
                                release_capture(ctx);
                            }
                        });
                });
            // The editor under the test modal must never receive captured game input.
            if let Some(test) = &self.editor.test { self.editor.layer = test.mapper.layer_index(); }
            return;
        }

        // 顶部：随时可用的快捷键（原来在底部）
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(crate::i18n::t("随时可用：")).font(bold(14.5)).color(INK));
            keycap(ui, "F8");
            hint(ui, crate::i18n::t("手柄模拟 / 返回绑定"));
            keycap(ui, "F6");
            hint(ui, crate::i18n::t("死区查找"));
            keycap(ui, "F11");
            hint(ui, crate::i18n::t("全屏"));
        });
        ui.add_space(6.0);

        // Header: layer tabs on the left, Picture / List on the right.
        let mut new_layer_sel: Option<usize> = None;
        let mut new_view: Option<bool> = None;
        let items: Vec<(String, Option<String>)> = layer_names
            .iter()
            .map(|n| (crate::i18n::layer_name(n), self.switch_key_for(cur, n)))
            .collect();
        ui.horizontal(|ui| {
            if let Some(i) = segmented(ui, "layers", &items, li) {
                new_layer_sel = Some(i);
            }
            if keycap_sized(ui, "+", bold(18.0), 36.0, false, true)
                .on_hover_text(crate::i18n::t("新建图层")).clicked() {
                self.editor.adding_layer = true;
                self.editor.new_layer.clear();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let views = [(crate::i18n::t("列表").to_string(), None), (crate::i18n::t("图示").to_string(), None)];
                if let Some(v) = segmented(
                    ui,
                    "view",
                    &views,
                    if self.editor.list_view { 0 } else { 1 },
                ) {
                    new_view = Some(v == 0);
                }

            });
        });
        let (pick_profile, file_action) = profile_file_toolbar(ui, &self.profiles, cur);
        // Immediate-mode buttons must be handled after the UI has collected their clicks.
        if let Some(i) = pick_profile {
            self.select_profile(i);
            return; // `cur` and the layer names above belong to the previous profile.
        }
        match file_action {
            Some(ProfileFileAction::Load) => { self.load_profile_dialog(); return; }
            Some(ProfileFileAction::New) => { self.new_profile_dialog(); return; }
            Some(ProfileFileAction::Save) => {
                if self.save_current_profile() { self.toast(crate::i18n::t("配置已保存"), false); }
            }
            None => {}
        }
        ui.add_space(6.0);

        if let Some(i) = new_layer_sel {
            if i != li {
                self.editor.layer = i;
                self.editor.selected = Some(0);
                self.editor.listening = None;
                self.editor.shortcut_listening = None;
            }
        }
        if let Some(v) = new_view {
            self.editor.list_view = v;
            // A key pick that was waiting belongs to the list: don't let it grab the next
            // click on the drawn keyboard.
            self.editor.listening = None;
        }
        ui.add_space(10.0);
        unbound_controls_panel(ui, &self.profiles[cur], self.editor.layer);
        if !self.editor.list_view {
            if self.editor.listening.is_none() && self.editor.shortcut_listening.is_none() {
                let side = ctx.input(|i| i.events.iter().find_map(|e| match e {
                    egui::Event::PointerButton { button: egui::PointerButton::Extra1, pressed: true, .. } => Some("Mouse3"),
                    egui::Event::PointerButton { button: egui::PointerButton::Extra2, pressed: true, .. } => Some("Mouse4"),
                    _ => None,
                }));
                if let Some(code) = side { self.editor.key_sel = Some(code.into()); self.editor.search.clear(); }
            }
            let li = self.editor.layer;
            self.keys_picture(ui, li);
            return;
        }
        title(ui, crate::i18n::t("按键绑定"),
            &format!("{p_name} · {}", layer_names[self.editor.layer]),
        );
        let li = self.editor.layer;

        let listening = self.editor.listening;
        let mut changed = false;
        let mut select: Option<usize> = None;
        let mut listen: Option<usize> = None;
        let mut remove: Option<usize> = None;
        let mut add = false;
        let mut add_shortcut = false;
        let mut pick_shortcut: Option<String> = None;
        let mut convert_shortcut: Option<String> = None;
        let mut edit_shortcut: Option<(String, Option<LayerTarget>)> = None;
        let mut listen_shortcut: Option<String> = None;
        let mut remove_layer = false;
        let mut test = false;
        let sel = self.editor.selected;
        let shortcut_sel = self.editor.key_sel.clone().filter(|code| self.profiles[cur].layer_shortcut(li, code).is_some());
        let shortcut_listening = self.editor.shortcut_listening.is_some();
        let p = &mut self.profiles[cur];
        let base_name = crate::i18n::layer_name(&layer_names[0]);
        columns(ui, |ui, col| {
            if col == 0 {
                section(ui, crate::i18n::t("切换图层"));
                group(ui, |ui| {
                    let mut first = true;
                    for shortcut in &p.layer_shortcuts {
                        if p.layer_shortcut(li, &shortcut.input) != Some(shortcut) { continue; }
                        let r = row(ui, first, &shortcut.target.label(), crate::i18n::t("独立的图层快捷键"),
                            RowOptions { clickable: true, selected: shortcut_sel.as_ref() == Some(&shortcut.input), ..Default::default() },
                            |ui| { keycap(ui, &input_label(&shortcut.input)); });
                        if r.clicked() { pick_shortcut = Some(shortcut.input.clone()); }
                        first = false;
                    }
                    add_shortcut = row(ui, first, crate::i18n::t("添加切换图层按键"),
                        if shortcut_listening { crate::i18n::t("按键、点击或滚动。") } else { "" },
                        RowOptions::link(), |_| {}).clicked();
                });
                section(ui, crate::i18n::t("手柄按钮"));
                group(ui, |ui| {
                    if p.layers[li].bindings.is_empty() {
                        row(
                            ui,
                            true,
                            crate::i18n::t("还没有按键"),
                            crate::i18n::t("在右边添加一个。"),
                            RowOptions::default(),
                            |_| {},
                        );
                    }
                    for (bi, b) in p.layers[li].bindings.iter().enumerate() {
                        let sub = if b.label.is_empty() {
                            mode_text(b.mode).to_string()
                        } else {
                            format!("{} · {}", binding_chip_text(b), mode_text(b.mode))
                        };
                        let key = if b.input.is_empty() {
                            "—".to_string()
                        } else {
                            input_label(&b.input)
                        };
                        let r = row(
                            ui,
                            bi == 0,
                            &b.title(),
                            &sub,
                            RowOptions {
                                clickable: true,
                                selected: sel == Some(bi),
                                ..Default::default()
                            },
                            |ui| {
                                keycap(ui, &key);
                            },
                        );
                        if r.clicked() {
                            select = Some(bi);
                        }
                    }
                });
                if li > 0 {
                    hint_indented(
                        ui,
                        &crate::i18n::format_bilingual!("这里没列出的键使用「{base_name}」图层。", "Keys not listed here use the {base_name} layer."),
                    );
                }
            } else {
                if let Some(code) = &shortcut_sel {
                    section(ui, crate::i18n::t("切换图层"));
                    group(ui, |ui| {
                        control_row(ui, true, crate::i18n::t("按键"), crate::i18n::t("点击修改"), |ui| {
                            if keycap_sized(ui, &input_label(code), mono(14.0), 30.0, false, true).clicked() {
                                listen_shortcut = Some(code.clone());
                            }
                        });
                        if let Some(target) = layer_shortcut_editor(ui, p, li, p.layer_shortcut(li, code)) {
                            edit_shortcut = Some((code.clone(), target));
                        }
                    });
                } else if let Some(bi) = sel.filter(|bi| *bi < p.layers[li].bindings.len()) {
                    let legacy_walk = p.walk_magnitude;
                    let b = &mut p.layers[li].bindings[bi];
                    section(ui, crate::i18n::t("修改按键"));
                    group(ui, |ui| {
                        let is_listening = listening
                            .map(|(l, i, _)| l == li && i == bi)
                            .unwrap_or(false);
                        control_row(ui, true, crate::i18n::t("名称"), crate::i18n::t("它在游戏里的作用。"), |ui| {
                            changed |= named_text_field(ui, &mut b.label, 200.0, "e.g. Shoot")
                            .changed();
                        });
                        row(
                            ui,
                            false,
                            "Key",
                            if is_listening {
                                crate::i18n::t("按键、点击或滚动。")
                            } else {
                                crate::i18n::t("点击修改")
                            },
                            RowOptions::default(),
                            |ui| {
                                let label = if is_listening {
                                    "…".to_string()
                                } else if b.input.is_empty() {
                                    "Set".into()
                                } else {
                                    input_label(&b.input)
                                };
                                if keycap_sized(ui, &label, mono(14.0), 30.0, is_listening, true)
                                    .clicked()
                                    && !is_listening
                                {
                                    listen = Some(bi);
                                }
                            },
                        );
                        control_row(ui, false, crate::i18n::t("手柄"), "", |ui| {
                            egui::ComboBox::from_id_salt(("act", li, bi))
                                .width(200.0)
                                .selected_text(if b.extra_actions.is_empty() { b.action.label().to_string() }
                                    else { format!("{} · {}", crate::i18n::t("组合键"), binding_chip_text(b)) })
                                .show_ui(ui, |ui| {
                                    if ui.selectable_label(!b.extra_actions.is_empty(), crate::i18n::t("组合键")).clicked() {
                                        ui.data_mut(|d| d.insert_temp(egui::Id::unique(("list-combo", li, bi)), b.actions().collect::<Vec<_>>()));
                                    }
                                    if ui.selectable_label(false, crate::i18n::t("切换图层")).clicked() {
                                        convert_shortcut = Some(b.input.clone());
                                    }
                                    for a in Action::ALL {
                                        if a == Action::None { continue; }
                                        if ui.selectable_label(b.action == a && b.extra_actions.is_empty(), a.label()).clicked() {
                                            b.action = a;
                                            b.extra_actions.clear();
                                            b.normalize_combo();
                                            changed = true;
                                        }
                                    }
                                });
                        });
                        if let Some(actions) = combination_picker(ui, egui::Id::unique(("list-combo", li, bi))) {
                            set_binding_combination(b, actions);
                            changed = true;
                        }
                        changed |= combo_binding_editor(ui, b);
                        changed |= walk_binding_editor(ui, b, legacy_walk);
                        control_row(ui, false, "Mode", mode_hint(b.mode), |ui| {
                            egui::ComboBox::from_id_salt(("mode", li, bi))
                                .width(200.0)
                                .selected_text(b.mode.label())
                                .show_ui(ui, |ui| {
                                    for m in BindMode::ALL.into_iter().filter(|m| b.supports_mode(*m)).collect::<Vec<_>>() {
                                        changed |= ui
                                            .selectable_value(&mut b.mode, m, m.label())
                                            .changed();
                                    }
                                });
                        });
                        if row(
                            ui,
                            false,
                            crate::i18n::t("移除这个键"),
                            "",
                            RowOptions {
                                danger: true,
                                ..RowOptions::link()
                            },
                            |_| {},
                        )
                        .clicked()
                        {
                            remove = Some(bi);
                        }
                    });
                }
                section(ui, crate::i18n::t("设置"));
                group(ui, |ui| {
                    add = row(
                        ui,
                        true,
                        crate::i18n::t("添加按键"),
                        crate::i18n::t("然后按下你想要的键"),
                        RowOptions::link(),
                        |_| {},
                    )
                    .clicked();
                    if li > 0 {
                        remove_layer = row(
                            ui,
                            false,
                            crate::i18n::t("移除这个图层"),
                            "",
                            RowOptions {
                                danger: true,
                                ..RowOptions::link()
                            },
                            |_| {},
                        )
                        .clicked();
                    }
                    test = row(
                        ui,
                        false,
                        "Test",
                        crate::i18n::t("不用主机也能试按键"),
                        RowOptions::link(),
                        |_| {},
                    )
                    .clicked();
                });
                hint_indented(ui, crate::i18n::t("选键时：Esc 取消，Shift+Esc 绑定 Esc。"));
            }
        });

        let p = &mut self.profiles[cur];
        if let Some(bi) = select {
            self.editor.selected = Some(bi);
            self.editor.key_sel = None;
        }
        if let Some(bi) = listen {
            self.editor.listening = Some((li, bi, frame_no));
        }
        if let Some(bi) = remove {
            p.layers[li].bindings.remove(bi);
            self.editor.selected = Some(bi.saturating_sub(1));
            changed = true;
        }
        if add {
            p.layers[li].bindings.push(Binding {
                input: String::new(),
                action: Action::A,
                extra_actions: Vec::new(), walk: None,
                mode: BindMode::Hold,
                switch_layer: None,
                label: String::new(),
            });
            let bi = p.layers[li].bindings.len() - 1;
            self.editor.selected = Some(bi);
            self.editor.listening = Some((li, bi, frame_no));
            changed = true;
        }
        if remove_layer && li > 0 {
            p.remove_layer(li);
            self.editor.layer = 0;
            changed = true;
        }
        if let Some(code) = pick_shortcut {
            self.editor.key_sel = Some(code);
            self.editor.selected = None;
        }
        if let Some(code) = convert_shortcut.filter(|code| !code.is_empty()) {
            p.set_layer_shortcut(&code, Some(LayerTarget::Next));
            self.editor.key_sel = Some(code);
            self.editor.selected = None;
            changed = true;
        }
        if let Some((code, target)) = edit_shortcut {
            p.set_layer_shortcut(&code, target);
            changed = true;
        }
        if add_shortcut { listen_shortcut = Some(String::new()); }
        if let Some(code) = listen_shortcut {
            self.editor.listening = None;
            self.editor.shortcut_listening = Some((code, frame_no));
        }
        if changed {
            self.mark_dirty();
        }
        if test {
            self.came_from_keys = true;
            self.page = Page::Test;
        }
    }

    /// The key (if any) that switches to layer `name`, for the layer tab badge.
    fn switch_key_for(&self, cur: usize, name: &str) -> Option<String> {
        self.profiles[cur].layer_shortcuts.iter()
            .find(|s| matches!(&s.target, LayerTarget::Target(target) if target == name))
            .map(|s| input_label(&s.input))
    }

    fn keys_picture(&mut self, ui: &mut Ui, li: usize) {
        let cur = self.current;
        if self.editor.key_sel.is_none() {
            if let Ok(k) = std::env::var("XSTREAM_KEY") {
                if !k.is_empty() {
                    self.editor.key_sel = Some(k);
                    self.editor.scroll_panel = true;
                }
            }
        }
        let defs = crate::keyboard::layout();
        // Keyboard and panel side by side when the keyboard stays readable; in a narrow
        // window the panel goes underneath instead of being cut off at the right edge.
        let avail = ui.available_width();
        // 鼠标图例约占 30%（长宽比锁定），键盘占其余；给键盘设上限，留空间给下面的面板
        let mouse_w = (avail * 0.32).clamp(300.0, 420.0);
        let kb_w = (avail - mouse_w - 24.0).min(700.0).max(300.0);
        let mut diagram_rect = egui::Rect::NOTHING;
        let mut clicked: Option<String> = None;
        let mut cmd: Option<PanelCmd> = None;
        let sel = self.editor.key_sel.clone();
        {
            let Self {
                profiles, editor, ..
            } = self;
            let p = &profiles[cur];
            let layer = &p.layers[li];
            let find = |code: &str| -> Option<(Binding, bool)> {
                crate::mapper::effective_bindings(p, li, code).into_iter().next()
                    .map(|binding| { let inherited = !layer.bindings.contains(&binding); (binding, inherited) })
            };
            ui.scope(|ui| {
                ui.set_width(avail);
                ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(kb_w);
                    // White (bound) only when the key really does something in this layer, the
                    // same way the mapper resolves it; a key set to "Nothing" shows as unused.
                    let look = |d: &crate::keyboard::KeyDef| {
                        if let Some(shortcut) = p.layer_shortcut(li, d.code) {
                            return crate::keyboard::KeyLook { bound: true, action: shortcut.target.label(), pad: crate::i18n::t("图层").into() };
                        }
                        match find(d.code) {
                        Some((b, inherited)) if b.does_something() => crate::keyboard::KeyLook {
                            bound: true,
                            action: if inherited {
                                format!("{} ·", b.title())
                            } else {
                                b.title().to_string()
                            },
                            pad: binding_chip_text(&b),
                        },
                        _ => crate::keyboard::KeyLook {
                            bound: false,
                            action: String::new(),
                            pad: String::new(),
                        },
                    }
                    };
                    if let Some(code) = crate::keyboard::draw(ui, kb_w, defs, look, sel.as_deref())
                    {
                        clicked = Some(code.to_string());
                    }
                });
                // The mouse and wheel share the scroll content's coordinates and clip.
                let look = |code: &str| -> (bool, String, String) {
                    if code == "__stick__" {
                        if p.mouse.enabled {
                            let name = if p.mouse.stick == Stick::Right { crate::i18n::t("右摇杆 RS") } else { crate::i18n::t("左摇杆 LS") };
                            let what = if p.mouse.stick == Stick::Right { crate::i18n::t("转动视角 · 锁定") } else { crate::i18n::t("移动角色") };
                            return (true, format!("【{name}】"), what.to_string());
                        }
                        return (false, String::new(), String::new());
                    }
                    if let Some(shortcut) = p.layer_shortcut(li, code) {
                        return (true, crate::i18n::t("图层").into(), shortcut.target.label());
                    }
                    match find(code) {
                        Some((b, _)) if b.does_something() => {
                            (true, format!("【{}】", binding_chip_text(&b)), b.title().to_string())
                        }
                        _ => (false, String::new(), String::new()),
                    }
                };
                let row_top = ui.cursor().top();
                let mx = ui.max_rect().right() - mouse_w;
                let mut art_ui = ui.new_child(egui::UiBuilder::new().id_salt("mouse-art")
                    .max_rect(egui::Rect::from_min_size(egui::pos2(mx, row_top), vec2(mouse_w, mouse_w * 1.6)))
                    .layout(egui::Layout::top_down(egui::Align::Min)));
                let (hit, mrect) = mouse_picture_sized(&mut art_ui, mouse_w - 8.0, &look, sel.as_deref());
                if let Some(code) = hit { clicked = Some(code.into()); }
                let wpos = egui::pos2(mrect.left() + 4.0 - 144.0, mrect.bottom() - 156.0);
                let mut wheel_ui = ui.new_child(egui::UiBuilder::new().id_salt("wheel-widget")
                    .max_rect(egui::Rect::from_min_size(wpos, vec2(96.0, 52.0)))
                    .layout(egui::Layout::top_down(egui::Align::Min)));
                if let Some(code) = wheel_widget(&mut wheel_ui, &look, sel.as_deref()) { clicked = Some(code.into()); }
                diagram_rect = art_ui.min_rect().union(wheel_ui.min_rect());
                });
                ui.vertical(|ui| {
                    ui.set_width(avail);
                    ui.add_space(8.0);
                    ui.add_space(6.0);
                    crate::keyboard::legend(ui);
                    let (mut left, mut right) = (0, 0);
                    for d in defs {
                        if d.usable == crate::keyboard::Usable::Yes
                            && (find(d.code).is_some_and(|(b, _)| b.does_something()) || p.layer_shortcut(li, d.code).is_some())
                        {
                            if d.x < 7.0 {
                                left += 1
                            } else {
                                right += 1
                            }
                        }
                    }
                    let mouse = ["Mouse0", "Mouse1", "Mouse2", "Mouse3", "Mouse4", "WheelUp", "WheelDown"]
                        .iter()
                        .filter(|c| find(c).is_some_and(|(b, _)| b.does_something()) || p.layer_shortcut(li, c).is_some())
                        .count();
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(crate::i18n::format_bilingual!("左手 {left} 键 · 右手 {right} 键 · 鼠标 {mouse}", "Left hand {left} keys · Right hand {right} keys · Mouse {mouse}"
                        ))
                        .font(bold(15.5))
                        .color(INK),
                    );

                });
                ui.add_space(8.0);
                // 绑定面板放在键盘下方、鼠标左侧（给右侧鼠标留出宽度）
                let panel_w = (avail - mouse_w - 16.0).max(320.0);
                ui.vertical(|ui| {
                    ui.set_width(panel_w);
                    cmd = key_panel(ui, p, li, sel.as_deref(), &mut editor.search);
                });
                ui.expand_to_include_rect(diagram_rect);
            });
        }
        if let Some(c) = clicked {
            self.editor.key_sel = Some(c);
            self.editor.search.clear();
            self.editor.scroll_panel = true;
        }
        if let (Some(cmd), Some(code)) = (cmd, sel) {
            if let PanelCmd::Switch(target) = cmd {
                self.profiles[cur].set_layer_shortcut(&code, target);
                self.mark_dirty();
                return;
            }
            if self.profiles[cur].layer_shortcut(li, &code).is_some()
                && matches!(cmd, PanelCmd::Assign(_) | PanelCmd::Combination(_) | PanelCmd::Free) {
                self.profiles[cur].set_layer_shortcut(&code, None);
            }
            let legacy_walk = self.profiles[cur].walk_magnitude;
            let inherited_binding = crate::mapper::effective_bindings(&self.profiles[cur], li, &code).into_iter().next();
            // Removing an override must also suppress generic Shift/Ctrl and inherited bindings.
            let fallback_binds_it = if matches!(&cmd, PanelCmd::Free) {
                let mut without = self.profiles[cur].clone();
                without.layers[li].bindings.retain(|b| b.input != code);
                crate::mapper::effective_bindings(&without, li, &code).iter().any(Binding::does_something)
            } else { false };
            let layer = &mut self.profiles[cur].layers[li];
            let existing = layer.bindings.iter().position(|b| b.input == code);
            match cmd {
                PanelCmd::Close => self.editor.key_sel = None,
                PanelCmd::Assign(a) => match existing {
                    Some(i) => {
                        if layer.bindings[i].action != a || !layer.bindings[i].extra_actions.is_empty() {
                            layer.bindings[i].action = a;
                            layer.bindings[i].extra_actions.clear();
                            layer.bindings[i].label.clear();
                            layer.bindings[i].normalize_combo();
                        }
                    }
                    None => layer.bindings.push(Binding {
                        input: code.clone(),
                        action: a,
                        extra_actions: Vec::new(), walk: None,
                        mode: BindMode::Hold,
                        switch_layer: None,
                        label: String::new(),
                    }),
                },
                // Freeing it there would bring that base binding back, so keep the key
                // bound to "nothing" in this layer instead.
                PanelCmd::Free if fallback_binds_it => {
                    layer.bindings.retain(|b| b.input != code);
                    layer.bindings.push(Binding {
                        input: code.clone(),
                        action: Action::None,
                        extra_actions: Vec::new(), walk: None,
                        mode: BindMode::Hold,
                        switch_layer: None,
                        label: crate::i18n::format_bilingual!("在 {} 中不使用", "Unused in {}", crate::i18n::layer_name(&layer.name)),
                    });
                }
                PanelCmd::Free => layer.bindings.retain(|b| b.input != code),
                PanelCmd::Combo(actions) => {
                    if let Some(i) = existing {
                        layer.bindings[i].extra_actions = actions;
                    }
                }
                PanelCmd::Combination(actions) => {
                    if let Some(i) = existing {
                        set_binding_combination(&mut layer.bindings[i], actions);
                    } else {
                        let mut binding = inherited_binding.unwrap_or_else(|| Binding {
                            input: code.clone(), action: Action::None, extra_actions: vec![], walk: None,
                            mode: BindMode::Hold, switch_layer: None, label: String::new(),
                        });
                        binding.input = code.clone();
                        set_binding_combination(&mut binding, actions);
                        self.profiles[cur].layers[li].bindings.push(binding);
                    }
                }
                PanelCmd::Mode(m) => {
                    if let Some(i) = existing {
                        layer.bindings[i].mode = m;
                    }
                }
                PanelCmd::Walk(settings) => {
                    if let Some(i) = existing {
                        if layer.bindings[i].action == Action::Walk {
                            layer.bindings[i].walk = Some(settings.normalized());
                        }
                    } else if let Some(mut binding) = inherited_binding.filter(|b| b.action == Action::Walk) {
                        binding.input = code.clone();
                        binding.walk = Some(settings.normalized());
                        layer.bindings.push(binding);
                    }
                }
                PanelCmd::Name(n) => {
                    if let Some(i) = existing {
                        layer.bindings[i].label = n;
                    }
                }
                PanelCmd::Switch(_) => unreachable!(),
            }
            // Materialize a per-key value when assigning Walk, preserving legacy speeds.
            if let Some(binding) = self.profiles[cur].layers[li].bindings.iter_mut().find(|b| b.input == code && b.action == Action::Walk) {
                binding.walk = Some(binding.walk_settings(legacy_walk));
            }
            self.mark_dirty();
        }
    }

    // ------------------------------------------------------------------ mouse

    fn mouse_page(&mut self, ui: &mut Ui) {
        let cur = self.current;
        let name = self.profiles[cur].name.clone();
        title(ui, crate::i18n::t("灵敏度"), &name);
        let mut changed = false;
        let mut restore = false;
        let mut toggle_more = false;
        let more = self.editor.more_mouse;
        let p = &mut self.profiles[cur];
        narrow(ui, 680.0, |ui| {
            group(ui, |ui| {
                let m = &mut p.mouse;
                control_row(ui, true, crate::i18n::t("全局灵敏度"), crate::i18n::t("同时影响视角和瞄准；1.00 × 保持各项原值。"), |ui| {
                    changed |= number_stepper(ui, &mut m.global_sensitivity, 0.02, 0.05..=2.0, 2, " ×");
                });
                control_row(ui, false, crate::i18n::t("视角横向"), "", |ui| {
                    let mut value = m.sensitivity;
                    if number_stepper(ui, &mut value, 0.02, 0.05..=2.0, 2, "") {
                        m.set_view_horizontal(value); changed = true;
                    }
                });
                control_row(ui, false, crate::i18n::t("视角纵向"), "", |ui| {
                    let mut value = m.view_vertical();
                    if number_stepper(ui, &mut value, 0.02, 0.05..=2.0, 2, "") {
                        m.set_view_vertical(value); changed = true;
                    }
                });
                control_row(ui, false, crate::i18n::t("瞄准横向"), "", |ui| {
                    let mut value = m.aim_horizontal();
                    if number_stepper(ui, &mut value, 0.02, 0.01..=6.0, 2, "") {
                        m.aim_sensitivity = value; changed = true;
                    }
                });
                control_row(ui, false, crate::i18n::t("瞄准纵向"), crate::i18n::t("按住瞄准键时生效；视角与瞄准可以分别调整。"), |ui| {
                    let mut value = m.aim_vertical();
                    if number_stepper(ui, &mut value, 0.02, 0.01..=6.0, 2, "") {
                        m.aim_sensitivity_y = value; changed = true;
                    }
                });
                control_row_with_help(ui, false, crate::i18n::t("死区"),
                    |ui| {
                        changed |= number_stepper(ui, &mut m.deadzone, 0.01, 0.0..=0.6, 2, "");
                    },
                    |ui| {
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            hint(ui, crate::i18n::t("串流并启用键鼠控制后，按"));
                            keycap(ui, "F6");
                            hint(ui, crate::i18n::t("开始查找。"));
                        });
                        deadzone_adjustment_hint(ui);
                    },
                );
                control_row(ui, false, crate::i18n::t("精细瞄准"), crate::i18n::t("越高：小幅移动更慢、更精准。"),
                    |ui| {
                        changed |= number_stepper(ui, &mut m.curve, 0.05, 0.4..=2.5, 2, "");
                    },
                );
                control_row(ui, false, crate::i18n::t("稳定手"), "", |ui| {
                    let levels = [0.0f32, 0.25, 0.5];
                    let cur_i = levels
                        .iter()
                        .enumerate()
                        // total_cmp: a profile file with a broken number must not crash the page.
                        .min_by(|a, b| {
                            (a.1 - m.smoothing)
                                .abs()
                                .total_cmp(&(b.1 - m.smoothing).abs())
                        })
                        .map(|x| x.0)
                        .unwrap_or(0);
                    let items: Vec<(String, Option<String>)> = [crate::i18n::t("关"), crate::i18n::t("轻"), crate::i18n::t("强")]
                        .iter()
                        .map(|s| (s.to_string(), None))
                        .collect();
                    {
                        if let Some(i) = segmented(ui, "steady", &items, cur_i) {
                            m.smoothing = levels[i];
                            changed = true;
                        }
                    }
                });
                control_row(ui, false, crate::i18n::t("最小步进"), crate::i18n::t("小于它（鼠标 count）的微动忽略，压掉慢速抖动；0 = 关闭。"),
                    |ui| {
                        changed |= number_stepper(ui, &mut m.min_step, 0.5, 0.0..=8.0, 1, "");
                    },
                );
                control_row(ui, false, crate::i18n::t("反转 Y 轴"), "", |ui| {
                    changed |= switch(ui, &mut m.invert_y).changed();
                });
                control_row(ui, false, crate::i18n::t("鼠标移动角色"), crate::i18n::t("给没有镜头的游戏用，其他情况关掉。"),
                    |ui| {
                        let mut left = m.stick == Stick::Left;
                        if switch(ui, &mut left).changed() {
                            m.stick = if left { Stick::Left } else { Stick::Right };
                            changed = true;
                        }
                    },
                );
            });
            ui.vertical_centered(|ui| {
                hint(
                    ui,
                    crate::i18n::t("提示：先设死区，再设灵敏度。在「设置 > 测试」里试。"),
                );
            });
            ui.add_space(8.0);
            group(ui, |ui| {
                if row(
                    ui,
                    true,
                    crate::i18n::t("更多设置"),
                    "",
                    RowOptions {
                        clickable: true,
                        ..Default::default()
                    },
                    |ui| {
                        ui.label(
                            RichText::new(if more { "Hide" } else { "Show" })
                                .font(bold(14.0))
                                .color(INK),
                        );
                    },
                )
                .clicked()
                {
                    toggle_more = true;
                }
                if more {
                    let m = &mut p.mouse;
                    control_row(ui, false, crate::i18n::t("鼠标控制摇杆"), crate::i18n::t("只用于菜单的配置请关掉。"),
                        |ui| {
                            changed |= switch(ui, &mut m.enabled).changed();
                        },
                    );
                    control_row(ui, false, crate::i18n::t("瞄准键"), crate::i18n::t("哪个按钮算作瞄准。"),
                        |ui| {
                            egui::ComboBox::from_id_salt("aim")
                                .width(190.0)
                                .selected_text(m.aim_button.label())
                                .show_ui(ui, |ui| {
                                    for a in Action::BUTTONS {
                                        changed |= ui
                                            .selectable_value(&mut m.aim_button, a, a.label())
                                            .changed();
                                    }
                                });
                        },
                    );
                    control_row(ui, false, crate::i18n::t("死区形状"), "", |ui| {
                        let items: Vec<(String, Option<String>)> = ["Round", "Square"]
                            .iter()
                            .map(|s| (s.to_string(), None))
                            .collect();
                        {
                            let cur_i = if m.deadzone_shape == DeadzoneShape::Circle {
                                0
                            } else {
                                1
                            };
                            if let Some(i) = segmented(ui, "dzshape", &items, cur_i) {
                                m.deadzone_shape = if i == 0 {
                                    DeadzoneShape::Circle
                                } else {
                                    DeadzoneShape::Square
                                };
                                changed = true;
                            }
                        }
                    });
                    control_row(ui, false, crate::i18n::t("补间隙"), crate::i18n::t("给低回报率的鼠标用。"), |ui| {
                        changed |= number_stepper(ui, &mut m.hold_ms, 5.0, 0.0..=60.0, 0, " ms");
                    });
                    restore = row(
                        ui,
                        false,
                        crate::i18n::t("恢复默认"),
                        "",
                        RowOptions::link(),
                        |_| {},
                    )
                    .clicked();
                }
            });
        });
        if toggle_more {
            self.editor.more_mouse = !more;
        }
        let m = &mut self.profiles[cur].mouse;
        if restore {
            *m = MouseSettings {
                enabled: m.enabled,
                stick: m.stick,
                ..Default::default()
            };
            changed = true;
        }
        if changed {
            self.mark_dirty();
        }
    }

    // ------------------------------------------------------------------ test

    fn stop_test(&mut self) {
        if let Some(t) = &self.editor.test {
            if t.captured {
                release_capture(&self.ctx);
            }
        }
        self.editor.test = None;
    }

    fn test_page(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let profile = self.profile().clone();
        title(
            ui,
            "Test",
            &crate::i18n::format_bilingual!("{} · 不会向主机发送任何输入（可只输出到本地虚拟手柄）", "{} · No input is sent to the console (optional local virtual controller output)", crate::i18n::t(&profile.name)),
        );
        if self.editor.test.is_none() {
            self.editor.test = Some(TestPad {
                mapper: Mapper::new(profile),
                captured: false,
                mods: Default::default(),
                recording: None,
                result: String::new(),
                #[cfg(windows)]
                local_pad: None,
            });
        }
        let mut new_sens: Option<f32> = None;
        let t = self.editor.test.as_mut().unwrap();
        let now = ctx.input(|i| i.time) * 1000.0;
        let res = feed_input(ctx, &mut t.mapper, t.captured, &mut t.mods, now);
        if t.captured && (res.lost_focus || res.hotkeys.contains(&KEY_RELEASE)) {
            t.release_inputs();
            release_capture(ctx);
        }
        let frame = t.mapper.tick(now);
        #[cfg(windows)]
        if let Some(pad) = &t.local_pad {
            pad.update(vigem_report(&frame));
        }
        if let Some((started, speeds)) = &mut t.recording {
            if t.mapper.last_tick_moved {
                speeds.push(t.mapper.last_speed);
            }
            if started.elapsed() > Duration::from_secs(5) {
                match suggest_sensitivity(speeds) {
                    Some(s) => {
                        let axis = t.mapper.profile().mouse.sensitivity.max(0.001);
                        let v = (s.sensitivity / axis).clamp(0.05, 2.0);
                        new_sens = Some(v);
                        t.result = crate::i18n::format_bilingual!(
                            "全局灵敏度已设为 {v:.2} ×，最快转向约 {:.1} counts/ms。可在游戏中微调。",
                            "Global sensitivity set to {v:.2} x. Fast turns are about {:.1} counts/ms. Fine-tune it in game.", s.p95);
                    }
                    None => {
                        t.result =
                            crate::i18n::t("记录到的移动太少。再试一次，鼠标多动一些。")
                                .into()
                    }
                }
                t.recording = None;
            }
        }

        narrow(ui, 640.0, |ui| {
            section(
                ui,
                if t.captured {
                    crate::i18n::t("捕获")
                } else {
                    crate::i18n::t("点手柄开始")
                },
            );
            let resp = group(ui, |ui| {
                egui::Frame::new()
                    .inner_margin(Margin::symmetric(16, 18))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            pad_view(ui, &frame, 420.0);
                            ui.label(RichText::new(format!("LT {:>3.0}%    RT {:>3.0}%", frame.lt * 100.0, frame.rt * 100.0))
                                .font(mono(16.0)).color(INK));
                            if t.mapper.layer_bindings().iter().any(|b| b.input == "W" && b.mode == BindMode::DoubleTapRamp) {
                                ui.label(RichText::new(crate::i18n::t("W：单按全油门 · 双击并按住渐进 · 松开归零"))
                                    .font(body(13.0)).color(LABEL));
                            }
                            ui.add_space(8.0);
                            let line = if t.captured {
                                crate::i18n::format_bilingual!("图层：{}  ·  F8 释放鼠标", "Layer: {}  ·  F8 releases the mouse",
                                    crate::i18n::layer_name(t.mapper.layer_name())
                                )
                            } else {
                                crate::i18n::t("你的键和鼠标会让手柄上的按钮亮起。").to_string()
                            };
                            ui.label(RichText::new(line).font(mono(12.5)).color(LABEL));
                        });
                        #[cfg(windows)]
                        {
                            ui.add_space(10.0);
                            let mut on = t.local_pad.is_some();
                            let resp = ui.checkbox(
                                &mut on,
                                RichText::new(crate::i18n::t("输出到虚拟手柄（本地手柄模式 · 配合官方 Xbox 应用 · 免登录）"))
                                    .font(body(14.0)),
                            );
                            if resp.changed() {
                                if on {
                                    match crate::vigem::VirtualPad::new() {
                                        Some(p) => {
                                            t.local_pad = Some(p);
                                            t.result = crate::i18n::t("已创建虚拟 Xbox 手柄：打开官方 Xbox 应用远程游玩即可用。").into();
                                        }
                                        None => {
                                            t.local_pad = None;
                                            t.result = crate::i18n::t("没有找到 ViGEmBus 驱动或 ViGEmClient.dll（需要把 DLL 放在程序目录）。").into();
                                        }
                                    }
                                } else {
                                    t.local_pad = None;
                                    t.result = crate::i18n::t("已关闭虚拟手柄。").into();
                                }
                            }
                        }
                    })
                    .response
            });
            if t.captured {
                ui.painter().rect_stroke(
                    resp.rect.expand(2.0),
                    CornerRadius::same(17),
                    Stroke::new(2.0, SIGNAL),
                    egui::StrokeKind::Outside,
                );
            }
            let r = ui.interact(
                resp.rect,
                ui.scope_id().with("testpad"),
                egui::Sense::click(),
            );
            if r.clicked() && !t.captured {
                t.captured = true;
                t.mods = ctx.input(|i| i.modifiers);
                grab_capture(ctx);
            }
            ui.add_space(10.0);
            let recording = t.recording.is_some();
            centered_row(ui, 280.0, |ui| {
                let label = match &t.recording {
                    Some((s, _)) => {
                        crate::i18n::format_bilingual!("录制中… {} 秒", "Recording… {} s", 5u64.saturating_sub(s.elapsed().as_secs()))
                    }
                    None => crate::i18n::t("建议灵敏度").to_string(),
                };
                if button3d(ui, &label, 280.0, SIGNAL, SIGNAL_EDGE, !recording).clicked()
                    && !recording
                {
                    if t.captured {
                        t.recording = Some((Instant::now(), vec![]));
                        t.result.clear();
                    } else {
                        t.result = crate::i18n::t("先点手柄，把鼠标捕获进来。").into();
                    }
                }
            });
            ui.add_space(6.0);
            ui.vertical_centered(|ui| {
                if recording {
                    hint(
                        ui,
                        crate::i18n::t("向左右做你最快的舒适转视角。"),
                    );
                } else if !t.result.is_empty() {
                    hint(ui, &t.result);
                }
            });
        });
        if t.captured || t.recording.is_some() {
            ctx.request_repaint();
        }
        if let Some(v) = new_sens {
            self.profiles[self.current].mouse.set_global_sensitivity(v);
            self.mark_dirty();
        }

        if std::mem::take(&mut self.editor.scroll_panel) {
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
        }
    }

    // ------------------------------------------------------------------ picture / settings

    fn picture_page(&mut self, ui: &mut Ui) {
        title(ui, crate::i18n::t("画面与连接"), crate::i18n::t("只在需要时用。"));
        let mut changed = false;
        let s = &mut self.settings;
        let Settings {
            tv_bitrate,
            pc_bitrate,
            pc_high_quality,
            pc_smooth_scaling,
            pc_gpu_decode,
            pc_cleanup,
            pc_cleanup_strong,
            pc_sharpen,
            pc_sharpen_amount,
            input_hz,
            show_hud,
            ..
        } = s;
        columns(ui, |ui, col| {
            if col == 0 {
                section(ui, crate::i18n::t("电视模式"));
                group(ui, |ui| {
                    control_row(ui, true, crate::i18n::t("后台串流"), crate::i18n::t("保持连接不断。不影响电视画面。"),
                        |ui| {
                            changed |= slider_u32(ui, tv_bitrate, 500..=6000, 100.0, |v| {
                                format!("{v} kbps")
                            });
                        },
                    );
                });
                section(ui, "Input");
                group(ui, |ui| {
                    control_row(ui, true, crate::i18n::t("刷新频率"), crate::i18n::t("手柄状态发送的频率。"),
                        |ui| {
                            let label = if *input_hz >= 120 { "120 Hz" } else { "60 Hz" };
                            egui::ComboBox::from_id_salt("hz")
                                .width(150.0)
                                .selected_text(label)
                                .show_ui(ui, |ui| {
                                    changed |= ui.selectable_value(input_hz, 60, "60 Hz").changed();
                                    changed |=
                                        ui.selectable_value(input_hz, 120, "120 Hz").changed();
                                });
                        },
                    );
                    control_row(ui, false, crate::i18n::t("游戏时显示悬浮层"), crate::i18n::t("按 F7 显示或隐藏。"),
                        |ui| {
                            changed |= switch(ui, show_hud).changed();
                        },
                    );
                });
                section(ui, crate::i18n::t("电脑模式画面"));
                group(ui, |ui| {
                    control_row(ui, true, crate::i18n::t("清理压缩噪点"), crate::i18n::t("柔化视频里的色块、色带和噪点，文字和边缘保持清晰。"),
                        |ui| {
                            changed |= switch(ui, pc_cleanup).changed();
                        },
                    );
                    if *pc_cleanup {
                        control_row(ui, false, crate::i18n::t("清理强度"), "", |ui| {
                            egui::ComboBox::from_id_salt("pcclean")
                                .width(150.0)
                                .selected_text(if *pc_cleanup_strong { "Strong" } else { "Light" })
                                .show_ui(ui, |ui| {
                                    changed |= ui
                                        .selectable_value(pc_cleanup_strong, false, "Light")
                                        .changed();
                                    changed |= ui
                                        .selectable_value(pc_cleanup_strong, true, "Strong")
                                        .changed();
                                });
                        });
                    }
                    control_row(ui, false, crate::i18n::t("锐化"), crate::i18n::t("突出细节，又不在边缘留光晕。"),
                        |ui| {
                            changed |= switch(ui, pc_sharpen).changed();
                        },
                    );
                    if *pc_sharpen {
                        control_row(ui, false, crate::i18n::t("锐度"), "", |ui| {
                            changed |= slider_f32(ui, pc_sharpen_amount, 0.0..=1.0, |v| {
                                format!("{:.0}%", v * 100.0)
                            });
                        });
                    }
                });
            } else {
                section(ui, crate::i18n::t("电脑模式"));
                group(ui, |ui| {
                    control_row(ui, true, "Bitrate", "Wired: 20, otherwise 10 Mbit/s.",
                        |ui| {
                            let opts = [
                                (0u32, crate::i18n::t("自动")),
                                (5000, "5 Mbit/s"),
                                (10000, "10 Mbit/s"),
                                (15000, "15 Mbit/s"),
                                (20000, "20 Mbit/s"),
                            ];
                            let label = opts
                                .iter()
                                .find(|o| o.0 == *pc_bitrate)
                                .map(|o| o.1.to_string())
                                .unwrap_or_else(|| format!("{pc_bitrate} kbps"));
                            egui::ComboBox::from_id_salt("pcbr")
                                .width(150.0)
                                .selected_text(label)
                                .show_ui(ui, |ui| {
                                    for (v, l) in opts {
                                        changed |= ui.selectable_value(pc_bitrate, v, l).changed();
                                    }
                                });
                        },
                    );
                    control_row(ui, false, crate::i18n::t("画质"), crate::i18n::t("串流卡顿时选兼容。"),
                        |ui| {
                            egui::ComboBox::from_id_salt("pcq")
                                .width(150.0)
                                .selected_text(if *pc_high_quality {
                                    "High"
                                } else {
                                    crate::i18n::t("兼容")
                                })
                                .show_ui(ui, |ui| {
                                    changed |= ui
                                        .selectable_value(pc_high_quality, true, "High")
                                        .changed();
                                    changed |= ui
                                        .selectable_value(pc_high_quality, false, crate::i18n::t("兼容"))
                                        .changed();
                                });
                        },
                    );
                    control_row(ui, false, crate::i18n::t("显卡视频解码"), crate::i18n::t("用显卡解码串流，减少 CPU 占用。无法启动时回退到 CPU。"),
                        |ui| {
                            egui::ComboBox::from_id_salt("pcgpudec")
                                .width(150.0)
                                .selected_text(if *pc_gpu_decode { "On" } else { "Off" })
                                .show_ui(ui, |ui| {
                                    changed |=
                                        ui.selectable_value(pc_gpu_decode, true, "On").changed();
                                    changed |=
                                        ui.selectable_value(pc_gpu_decode, false, "Off").changed();
                                });
                        },
                    );
                    control_row(ui, false, "Scaling", crate::i18n::t("画面如何缩放以适应窗口。"),
                        |ui| {
                            egui::ComboBox::from_id_salt("pcs")
                                .width(150.0)
                                .selected_text(if *pc_smooth_scaling {
                                    "Smooth"
                                } else {
                                    crate::i18n::t("清晰像素")
                                })
                                .show_ui(ui, |ui| {
                                    changed |= ui
                                        .selectable_value(pc_smooth_scaling, true, "Smooth")
                                        .changed();
                                    changed |= ui
                                        .selectable_value(pc_smooth_scaling, false, crate::i18n::t("清晰像素"))
                                        .changed();
                                });
                        },
                    );
                });
                section(ui, "Hotkeys");
                group(ui, |ui| {
                    for (i, (k, t)) in [
                        ("F8", crate::i18n::t("释放鼠标和键盘")),
                        ("F6", crate::i18n::t("死区查找")),
                        ("F7", "Overlay"),
                        ("F11", crate::i18n::t("全屏")),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        row(ui, i == 0, t, "", RowOptions::default(), |ui| {
                            keycap(ui, k);
                        });
                    }
                });
            }
        });
        if changed {
            self.save_settings();
        }
    }

    fn setup_page(&mut self, ui: &mut Ui) {
        title(ui, crate::i18n::t("Xbox 设置"), crate::i18n::t("在主机上做一次。"));
        narrow(ui, 640.0, |ui| {
            section(ui, crate::i18n::t("在你的 Xbox 上"));
            setup_group(ui);
        });
    }

    // ------------------------------------------------------------------ session

    fn session_ui(&mut self, ui: &mut Ui, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.session.as_ref().is_some_and(|s|s.shared.cursor_error.swap(false, std::sync::atomic::Ordering::AcqRel)) {
            self.toast("Windows 未能隐藏其他软件前台的鼠标。映射仍可使用；可按 F8 挂起并恢复鼠标。", true);
        }
        let focus_error=self.session.as_ref().map_or(0,|s|s.shared.veyra_focus_error.swap(0,std::sync::atomic::Ordering::AcqRel));
        match focus_error {
            1 => self.toast("未找到可用的 Veyra 主窗口。请先打开 Veyra，再启用映射。",true),
            2 => self.toast("未能将 Veyra 切到前台，映射仍为挂起状态。请点击 Veyra 后按 F8 重试，并检查两款软件是否以相同权限运行。",true),
            3 => self.toast("Veyra 的运行权限高于 X流柄。请让两款软件以相同的普通用户权限运行，再启用映射。",true),
            _ => {}
        }
        // 左上角：和首页一致的状态面板（只读显示）
        {
            let (mut signed_in, mut gamertag) = {
                let b = self.bg.lock().unwrap();
                (b.signed_in, b.gamertag.clone())
            };
            if self.session.as_ref().is_some_and(|s|s.playstation) {
                gamertag = self.ps.as_ref().and_then(|ps|ps.snapshot().account);
                signed_in = gamertag.is_some();
            }
            let account = gamertag.unwrap_or_else(|| {
                if signed_in {
                    crate::i18n::t("读取中…").to_string()
                } else {
                    crate::i18n::t("未登录").to_string()
                }
            });
            let (console_name, power) = match self.session.as_ref() {
                Some(s) => {
                    // 已经在串流了，主机必定是开着的
                    let p = crate::i18n::t("在线");
                    (s.console.name.clone(), p.to_string())
                }
                None => (crate::i18n::t("未选择").into(), crate::i18n::t("未知").into()),
            };
            egui::Area::new(egui::Id::unique("session-status-panel"))
                .anchor(egui::Align2::LEFT_TOP, vec2(16.0, 84.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(KEY)
                        .stroke(Stroke::new(1.0, EDGE))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(200.0);
                            ui.label(RichText::new(crate::i18n::t("账户")).font(mono(11.0)).color(MUTED));
                            ui.label(
                                RichText::new(if signed_in { crate::i18n::t("已登录") } else { crate::i18n::t("未登录") })
                                    .font(bold(14.0))
                                    .color(if signed_in { OK } else { SIGNAL_TEXT }),
                            );
                            ui.label(
                                RichText::new(crate::i18n::label_value("账号：", "Account: ", &account))
                                    .font(body(12.0))
                                    .color(INK),
                            );
                            ui.add_space(6.0);
                            ui.label(RichText::new(crate::i18n::t("主机")).font(mono(11.0)).color(MUTED));
                            ui.label(RichText::new(&console_name).font(bold(13.0)).color(INK));
                            ui.label(
                                RichText::new(crate::i18n::label_value("状态：", "State: ", &power))
                                    .font(body(12.0))
                                    .color(LABEL),
                            );
                            ui.label(
                                RichText::new(crate::i18n::t(if self.session.as_ref().is_some_and(|s| s.local_output) { "连接：本地虚拟手柄" } else { "连接：串流中" }))
                                    .font(body(12.0))
                                    .color(LABEL),
                            );
                        });
                });
        }
        let mut end = false;
        let mut start_capture = false;
        let mut low_toggle: Option<bool> = None;
        let mut reload_stream = false;
        let mut sens_draft = self.profile().clone();
        let mut sens_changed = false;
        let low_now = self.settings.low_latency;
        let input_hz = self.settings.input_hz;
        let smooth = self.settings.pc_smooth_scaling;
        let look = picture_look(&self.settings);
        let s = self.session.as_mut().unwrap();
        let status = s.shared.status();
        let connected = status.phase == Phase::Connected;
        if status.phase == Phase::Ended {
            end = true;
        }

        // With the picture closed, PC Play must receive mapped input in the main window.
        let pc_window = s.mode == PlayMode::Pc;
        let root_input = session_input_in_root(s);
        let input = session_input(s, ctx, root_input);
        let mut save_profile = input.save;
        start_capture |= input.capture;

        // The decoder provides NV12 only when denoising or sharpening needs it.
        // Otherwise egui presents the newest decoded picture directly.
        let pc = s.mode == PlayMode::Pc;
        let gl = frame.gl().cloned();
        let processing = look.cleanup.is_some() || look.sharpen.is_some();
        let mut pipe_error: Option<String> = None;
        if pc && processing && self.pipe.is_none() && !self.pipe_failed {
            if let Some(gl) = gl.as_ref() {
                match Pipeline::new(gl) {
                    Ok(p) => self.pipe = Some(p),
                    Err(e) => {
                        self.pipe_failed = true;
                        pipe_error = Some(format!("{e:#}"));
                    }
                }
            }
        }
        let route = if pc && processing && self.pipe.is_some() && gl.is_some() {
            Route::Pipeline
        } else {
            Route::Plain
        };
        s.shared.want_nv12.store(route == Route::Pipeline, std::sync::atomic::Ordering::Relaxed);
        if s.pic.mode != Some(route) {
            s.pic.mode = Some(route);
            s.picture_tex = None;
            if let Some(p) = self.pipe.as_mut() { p.reset_history(); }
            log::info!("picture: {route:?} route");
        }
        let frames = s.shared.video_frames.load(std::sync::atomic::Ordering::Relaxed);
        let now_i = Instant::now();
        let epoch = *s.pic.epoch.get_or_insert(now_i);
        let now = now_i.saturating_duration_since(epoch).as_secs_f64();
        let mut batch = if pc { s.shared.video.drain() } else { Vec::new() };
        for f in &batch {
            let sig = match &f.frame {
                VideoFrame::Rgba(img) => Signature::from_rgba(&img.pixels, img.size[0], img.size[1]),
                VideoFrame::Nv12 { width, height, data } => Signature::from_luma(data, *width, *height),
            };
            let kind = s.pic.detector.classify(sig);
            s.pic.stats.on_frame(f.at.saturating_duration_since(epoch).as_secs_f64(), kind);
        }
        let newest = batch.pop();
        if let Some(f) = &newest {
            s.video_size = match &f.frame {
                VideoFrame::Rgba(img) => [img.size[0] as u32, img.size[1] as u32],
                VideoFrame::Nv12 { width, height, .. } => [*width as u32, *height as u32],
            };
        }
        if route == Route::Pipeline {
            if let (Some(p), Some(gl)) = (self.pipe.as_mut(), gl.as_ref()) {
                let target = if s.picture_target[0] > 0 { s.picture_target } else { s.video_size };
                let shown = (|| -> anyhow::Result<Option<(egui::TextureId, egui::Vec2)>> {
                    if let Some(f) = &newest { p.submit(gl, &f.frame, look.cleanup)?; }
                    if !p.has_picture() { return Ok(None); }
                    Ok(Some(p.present(gl, frame, target, look)?))
                })();
                match shown {
                    Ok(Some(t)) => {
                        s.picture_tex = Some(t);
                        dump_picture(p, gl, &mut s.pic, frames);
                    }
                    Ok(None) => {}
                    Err(e) => pipe_error = Some(format!("{e:#}")),
                }
            }
        }
        if let Some(e) = &pipe_error {
            log::warn!("picture processing failed, showing the plain picture: {e}");
            self.pipe_failed = true;
            if let (Some(p), Some(gl)) = (self.pipe.take(), gl.as_ref()) { p.destroy(gl); }
            s.picture_tex = None;
            s.shared.want_nv12.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        if route == Route::Plain || pipe_error.is_some() {
            if let Some(img) = newest.and_then(|f| plain_picture(f.frame)) {
                s.picture_tex = None;
                let opts = if smooth { TextureOptions::LINEAR } else { TextureOptions::NEAREST };
                match &mut s.texture {
                    Some(t) => t.set(img, opts),
                    None => s.texture = Some(ctx.load_texture("video", img, opts)),
                }
            }
        }
        if let Some((stream, unique)) = s.pic.stats.report(now, 5.0) {
            let repeats = if stream > 0.0 { (1.0 - unique / stream).max(0.0) * 100.0 } else { 0.0 };
            let mut line = format!(
                "picture: stream {stream:.1} fps, {unique:.1} new pictures a second ({repeats:.0}% repeats): the game runs at about {} fps",
                nominal_fps(unique)
            );
            if route == Route::Pipeline {
                if let Some(p) = &self.pipe {
                    let [clean, output] = p.gpu_ms();
                    line += &format!(" | GPU: frame {clean:.2} ms, output {output:.2} ms");
                }
            }
            log::info!("{line}");
        }

        let (frame, layer, pname, legend) = {
            let m = s.shared.mapper.lock().unwrap();
            // The key list only changes with the layer (a session can't edit bindings), so
            // it is built once per layer instead of on every frame with the mapper locked.
            if s.legend.0.as_deref() != Some(m.layer_name()) {
                let rows = controls_legend_rows(&m);
                s.legend = (Some(m.layer_name().to_string()), Arc::new(rows));
            }
            (
                m.last_frame,
                crate::i18n::layer_name(m.layer_name()),
                crate::i18n::t(&m.profile().name).to_string(),
                s.legend.1.clone(),
            )
        };
        let mode_name = if s.local_output {
            crate::i18n::t("Veyra 联动")
        } else if s.capture_card {
            crate::i18n::t("采集卡模式")
        } else if s.mode == PlayMode::Tv {
            crate::i18n::t("电视模式")
        } else {
            crate::i18n::t("电脑模式")
        };
        let enter = self.nav.show(
            ctx,
            View::Session(match (connected, s.captured) {
                (false, _) => 0,
                (true, false) => 1,
                (true, true) => 2,
            }),
        );
        {
            let back = if s.captured { None } else { Some(crate::i18n::t("断开")) };
            let back_fade = self.nav.back_fade(ctx, back);
            if top_bar(ui, back, Some(format!("{mode_name}  ")), back_fade) {
                end = true;
            }

            // 右上角：灵敏度（与设置里的同一份数据）
            egui::Area::new(egui::Id::unique("sens-toggle"))
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::RIGHT_TOP, vec2(-14.0, 62.0))
                .show(ctx, |ui| {
                    let label = if s.sens_panel { crate::i18n::t("收起灵敏度") } else { crate::i18n::t("灵敏度") };
                    if button3d(ui, label, 118.0, KEY, EDGE, true).clicked() {
                        s.sens_panel = !s.sens_panel;
                    }
                });
            if s.sens_panel {
                egui::Area::new(egui::Id::unique("sens-panel"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::RIGHT_TOP, vec2(-14.0, 102.0))
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(KEY)
                            .stroke(Stroke::new(1.0, EDGE))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::same(12))
                            .show(ui, |ui| {
                                ui.set_width(300.0);
                                let m = &mut sens_draft.mouse;
                                ui.label(
                                    RichText::new(crate::i18n::t("灵敏度")).font(mono(11.0)).color(MUTED),
                                );
                                let row = |ui: &mut Ui, name: &str, v: &mut f32, step: f32, lo: f32, hi: f32| -> bool {
                                    let before = *v;
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(name).font(body(12.0)).color(INK));
                                        if ui.small_button("−").clicked() {
                                            *v = ((*v - step).clamp(lo, hi) * 100.0).round() / 100.0;
                                        }
                                        ui.add(egui::DragValue::new(v).speed(step).range(lo..=hi)
                                            .fixed_decimals(2).update_while_editing(false));
                                        if ui.small_button("+").clicked() {
                                            *v = ((*v + step).clamp(lo, hi) * 100.0).round() / 100.0;
                                        }
                                    });
                                    *v != before
                                };
                                sens_changed |= row(ui, crate::i18n::t("全局灵敏度"), &mut m.global_sensitivity, 0.02, 0.05, 2.0);
                                let mut view_x = m.sensitivity;
                                if row(ui, crate::i18n::t("视角横向"), &mut view_x, 0.02, 0.05, 2.0) {
                                    m.set_view_horizontal(view_x); sens_changed = true;
                                }
                                let mut view_y = m.view_vertical();
                                if row(ui, crate::i18n::t("视角纵向"), &mut view_y, 0.02, 0.05, 2.0) {
                                    m.set_view_vertical(view_y); sens_changed = true;
                                }
                                let mut aim_x = m.aim_horizontal();
                                if row(ui, crate::i18n::t("瞄准横向"), &mut aim_x, 0.02, 0.01, 6.0) {
                                    m.aim_sensitivity = aim_x; sens_changed = true;
                                }
                                let mut aim_y = m.aim_vertical();
                                if row(ui, crate::i18n::t("瞄准纵向"), &mut aim_y, 0.02, 0.01, 6.0) {
                                    m.aim_sensitivity_y = aim_y; sens_changed = true;
                                }
                                sens_changed |= row(ui, crate::i18n::t("死区"), &mut m.deadzone, 0.01, 0.0, 0.6);
                            });
                    });
            }
            let hz_label=crate::i18n::label_value("目标发送 ","Target send ",&format!("{input_hz} Hz"));
            let line = if connected {
                format!(
                    "{mode_name} · {} · {pname} · {layer} · {hz_label} · {} frames sent{}",
                    s.console.name,
                    s.shared
                        .frames_sent
                        .load(std::sync::atomic::Ordering::Relaxed),
                    if s.mode == PlayMode::Pc {
                        format!(" · {frames} video frames")
                    } else {
                        String::new()
                    }
                )
            } else {
                format!("{mode_name} · {} · {}", s.console.name, status.detail)
            };
            status_bar(ui, &line);
        }

        let console_word: &str = if s.playstation { "PlayStation" } else { "Xbox" };
        // The name of PC Play's own window, as its title bar shows it.
        let window_word: &str = if s.playstation { "PlayStation" } else { "Xbox" };
        egui::CentralPanel::default()
            .frame(page_frame())
            .show(ui, |ui| entering(ui, enter, |ui| {
                if !connected {
                    title(ui, crate::i18n::t(if s.local_output {"启动映射"} else {"连接中"}), &s.console.name);
                    narrow(ui, 600.0, |ui| {
                        group(ui, |ui| {
                            let steps = if s.local_output {vec![
                                (Phase::Starting, crate::i18n::t("本地虚拟手柄输出")),
                            ]} else {vec![
                                (Phase::Starting, crate::i18n::t(if s.playstation {"请求 PS 开启会话"} else {"请求 Xbox 开启会话"})),
                                (Phase::WaitingForConsole, crate::i18n::t("等待你的主机")),
                                (Phase::Connecting, crate::i18n::t("通过家庭网络连接")),
                            ]};
                            if s.playstation && ui.button("PS 主机登录密码 / 连接详情").clicked() { self.ps_panel.open=true; }
                            let cur = steps
                                .iter()
                                .position(|(p, _)| *p == status.phase)
                                .unwrap_or(0);
                            for (i, (_, t)) in steps.iter().enumerate() {
                                let sub = if i < cur {
                                    "Done"
                                } else if i == cur {
                                    status.detail.as_str()
                                } else {
                                    ""
                                };
                                row(
                                    ui,
                                    i == 0,
                                    t,
                                    sub,
                                    RowOptions {
                                        lead: Lead::Key((i + 1).to_string(), i == cur),
                                        ..Default::default()
                                    },
                                    |ui| {
                                        if i == cur {
                                            spinner(ui);
                                        }
                                    },
                                );
                            }
                        });
                    });
                    return;
                }
                let height = ui.available_height();
                let mut render_controls = |ui: &mut Ui| {
                // Leave the account card above the main controls clear at normal widths.
                ui.add_space(188.0);
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    if s.captured {
                        let heading = format!("{}{console_word}", crate::i18n::label_value("你正在控制 ", "You are controlling ", ""));
                        let measured = ui.painter().layout_no_wrap(heading.clone(), display(38.0), INK).size().x;
                        // Keep a long English heading clear of the account/status card.
                        let heading_size = (38.0 * (ui.available_width() - 28.0).max(240.0) / measured.max(1.0)).clamp(24.0, 38.0);
                        ui.label(
                            RichText::new(heading)
                                .font(display(heading_size))
                                .color(INK),
                        );
                        ui.label(
                            RichText::new(if s.local_output {
                                crate::i18n::t("画面由 Veyra 显示。F8 挂起映射并释放键鼠。").to_string()
                            } else if s.capture_card {
                                crate::i18n::t("画面来自 HDMI 采集卡。F8 挂起映射。").to_string()
                            } else if s.mode == PlayMode::Tv {
                                crate::i18n::t("画面在电视上。按 F8 挂起映射。").to_string()
                            } else if session_input_in_root(s) {
                                crate::i18n::t("画面已关闭。按 F8 挂起映射并释放键鼠。").to_string()
                            } else {
                                if crate::i18n::is_en() {
                                    format!("Picture: XStreamPad – {window_word}. F8 suspends mapping.")
                                } else {
                                    format!("画面在 X流柄 – {window_word} 窗口里。按 F8 挂起映射。")
                                }
                            })
                            .font(body(18.0))
                            .color(MUTED),
                        );
                        ui.add_space(4.0);
                        keycap_sized(ui, crate::i18n::t("F8  挂起映射"), bold(17.0), 46.0, true, false);
                        ui.label(
                            RichText::new(format!("{} · {}", crate::i18n::t(&pname), crate::i18n::layer_name(&layer)))
                                .font(mono(13.0))
                                .color(LABEL),
                        );
                        ui.add_space(6.0);
                        pad_view(ui, &frame, 260.0);
                        let independent = s.native_input.as_ref().is_some_and(|n| n.active());
                        ui.label(RichText::new(if crate::i18n::is_en() {
                            if independent { "Input: independent Raw Input" } else { "Input: window event fallback" }
                        } else if independent { "输入采集：独立 Raw Input" } else { "输入采集：窗口事件兼容模式" })
                            .font(mono(11.0)).color(LABEL));
                        if let Some(t) = s.shared.input_timing() {
                            let text = if s.local_output {
                                crate::i18n::format_bilingual!("输入 → 虚拟手柄：平均 {:.2} ms · P95 {:.2} ms", "Input → virtual controller: {:.2} ms avg · {:.2} ms P95", t.send_mean_ms, t.send_p95_ms)
                            } else if crate::i18n::is_en() {
                                format!("Input → packet: {:.2} ms avg · {:.2} ms P95", t.send_mean_ms, t.send_p95_ms)
                            } else {
                                format!("输入 → 交给发送：平均 {:.2} ms · P95 {:.2} ms", t.send_mean_ms, t.send_p95_ms)
                            };
                            ui.label(RichText::new(text).font(mono(11.0)).color(LABEL))
                                .on_hover_text(if crate::i18n::is_en() {
                                    format!("Oldest input per output, last 5 seconds ({} outputs, max 512). Input → mapped frame: {:.2} ms average. Excludes the other app, network, Xbox/game and display delay.", t.batches,t.map_mean_ms)
                                } else {
                                    format!("每次输出最早的输入，最近 5 秒（{} 次，最多 512 次）。输入到映射成帧平均 {:.2} ms。不含另一软件、网络、主机游戏和显示延迟。",t.batches,t.map_mean_ms)
                                });
                        } else {
                            ui.label(RichText::new(if crate::i18n::is_en() {
                                "Local input timing: waiting for live input"
                            } else { "软件内输入耗时：等待实际串流输入" }).font(mono(11.0)).color(MUTED));
                        }
                    } else {
                        ui.label(
                            RichText::new(crate::i18n::t(if s.paused { "映射已挂起" } else { "准备就绪" }))
                                .font(display(38.0))
                                .color(INK),
                        );
                        ui.label(
                            RichText::new(if s.paused {
                                crate::i18n::t("键鼠已释放。按 F8 或「恢复映射」继续。")
                                    .to_string()
                            } else if s.local_output && !crate::i18n::is_en() {
                                "在 Veyra 的手柄映射菜单中选择「实体手柄」，选中 X流柄创建的虚拟 Xbox 360 手柄。显示串流画面后，按 F8 启用映射。".to_string()
                            } else if s.local_output {
                                crate::i18n::t("先在 Veyra 开启手柄、关闭内置键鼠映射。切到 Veyra 画面后按 F8 开始。").to_string()
                            } else if session_input_in_root(s) {
                                crate::i18n::t("按 F8 或「启用映射」开始控制。再次按 F8 挂起映射。")
                                    .to_string()
                            } else {
                                if crate::i18n::is_en() {
                                    format!("F8 to enable mapping. Picture: XStreamPad – {window_word}.")
                                } else {
                                    format!("按 F8 或「启用映射」。画面在 X流柄 – {window_word} 窗口里。")
                                }
                            })
                            .font(body(18.0))
                            .color(MUTED),
                        );
                        ui.add_space(6.0);
                        if play_button(ui, crate::i18n::t(if s.paused { "恢复映射" } else { "启用映射" }), true).clicked()
                        {
                            start_capture = true;
                        }
                        if small_link(ui, crate::i18n::t("断开")).clicked() {
                            end = true;
                        }
                        if s.local_output && !crate::i18n::is_en() {
                            ui.label(RichText::new("快捷键提醒：X流柄保留 F8。如果 Veyra 也使用 F8，请在 Veyra 中修改。").font(bold(14.0)).color(SIGNAL_TEXT));
                            ui.label("联动时，X流柄不连接 Xbox，也不接收串流数据。关闭 X流柄不会中断 Veyra 串流。");
                            ui.label("如果还连着实体手柄，请先核对 Veyra 选中的设备；若输入互相干扰，可暂时拔掉实体手柄。");
                            return;
                        }
                        if s.mode == PlayMode::Tv && !s.capture_card && !s.local_output {
                            let mut hidden = s.shared.hide_cursor.load(std::sync::atomic::Ordering::Acquire);
                            if ui.checkbox(&mut hidden, crate::i18n::t("隐藏鼠标")).changed() {
                                s.shared.hide_cursor.store(hidden, std::sync::atomic::Ordering::Release);
                                if s.captured {
                                    ctx.send_viewport_cmd(ViewportCommand::CursorVisible(!hidden));
                                }
                            }
                            ui.label(RichText::new("仅映射启用时生效；F8 挂起后恢复。只在本次会话保留。").font(body(12.0)).color(MUTED));
                            let mut focus = s.shared.auto_focus_veyra.load(std::sync::atomic::Ordering::Acquire);
                            if ui.checkbox(&mut focus,"映射自动发起 Veyra 为前端").changed() {
                                s.shared.auto_focus_veyra.store(focus, std::sync::atomic::Ordering::Release);
                            }
                            ui.label(RichText::new("默认关闭，独立于更多设置；仅本次会话生效。").font(body(12.0)).color(MUTED));
                        }
                        if s.local_output {
                            ui.label(RichText::new(crate::i18n::t("本软件不连接 Xbox，不接收画面。关闭联动不会结束 Veyra 串流。")).font(body(13.0)).color(LABEL));
                            ui.label(RichText::new(crate::i18n::t("若同时连接了实体手柄，请在 Veyra 中选择虚拟 Xbox 360 手柄。")).font(body(13.0)).color(LABEL));
                            return;
                        }
                        if s.capture_card {
                            ui.label(RichText::new(crate::i18n::t("采集卡显示 HDMI 画面；请关闭 Veyra 的 Xbox 串流及采集卡手柄控制连接。")).font(body(13.0)).color(LABEL));
                            return;
                        }
                        ui.add_space(8.0);
                        centered_row(ui, 300.0, |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if button3d(
                                ui,
                                crate::i18n::t("串流直连"),
                                140.0,
                                if !low_now { SIGNAL } else { KEY },
                                if !low_now { SIGNAL_EDGE } else { EDGE },
                                true,
                            )
                            .clicked()
                                && low_now
                            {
                                low_toggle = Some(false);
                            }
                            if button3d(
                                ui,
                                crate::i18n::t("低延迟键鼠"),
                                140.0,
                                if low_now { SIGNAL } else { KEY },
                                if low_now { SIGNAL_EDGE } else { EDGE },
                                true,
                            )
                            .clicked()
                                && !low_now
                            {
                                low_toggle = Some(true);
                            }
                        });
                        if s.mode == PlayMode::Pc {
                            ui.add_space(6.0);
                            let video_off_now = s
                                .shared
                                .video_off
                                .load(std::sync::atomic::Ordering::Relaxed);
                            centered_row(ui, 300.0, |ui| {
                                if video_off_button(ui, video_off_now, low_now).clicked() && low_now {
                                    let nv = !video_off_now;
                                    s.shared
                                        .video_off
                                        .store(nv, std::sync::atomic::Ordering::Relaxed);
                                    let bps = if nv {
                                        600_000
                                    } else if low_now {
                                        4_000_000
                                    } else {
                                        60_000_000
                                    };
                                    s.shared
                                        .remb_bps
                                        .store(bps, std::sync::atomic::Ordering::Relaxed);
                                }
                            });
                            ui.add_space(6.0);
                            centered_row(ui, 300.0, |ui| {
                                if button3d(ui, crate::i18n::t("重载解码器"), 180.0, KEY, EDGE, true).clicked() {
                                    reload_stream = true;
                                }
                            });
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(
                                    crate::i18n::t("（通过关掉画面）优化键鼠的控制延迟，该选项仅在「低延迟键鼠」模式中可用"),
                                )
                                .font(mono(11.0))
                                .color(MUTED),
                            );
                            ui.label(
                                RichText::new(
                                    crate::i18n::t("重新连接串流，使显卡解码设置生效。"),
                                )
                                .font(mono(11.0))
                                .color(MUTED),
                            );
                        }
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("{pname} · {layer}"))
                                .font(mono(13.0))
                                .color(LABEL),
                        );
                    }
                });
                };
                if ui.available_width() >= 780.0 {
                    let table_width = (ui.available_width() * 0.32).clamp(285.0, 350.0);
                    let controls_width = ui.available_width() - table_width - 20.0;
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(vec2(controls_width, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                            egui::ScrollArea::vertical().id_salt("session-controls-scroll")
                                .auto_shrink([false, false]).show(ui, |ui| render_controls(ui));
                        });
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.set_width(table_width);
                            ui.add_space(64.0);
                            session_legend(ui, &layer, &legend, height - 64.0);
                        });
                    });
                } else {
                    egui::ScrollArea::vertical().id_salt("session-narrow-scroll")
                        .auto_shrink([false, false]).show(ui, |ui| {
                            render_controls(ui);
                            ui.add_space(20.0);
                            session_legend(ui, &layer, &legend, 500.0);
                        });
                }
            }));

        if !pc_window {
            if s.captured && crate::native_input::foreground_is_ours() {
                live_frame(ctx);
            }
            finder_overlay(ctx, s);
        } else if !end {
            let video_off = s
                .shared
                .video_off
                .load(std::sync::atomic::Ordering::Relaxed);
            if video_off {
                // 关掉画面：把独立窗口关掉，只留主窗口（键鼠仍可用）
                if !s.player_closed {
                    ctx.send_viewport_cmd_to(player_id(), ViewportCommand::Close);
                    s.player_closed = true;
                    if s.captured && crate::native_input::foreground_is_ours() {
                        s.mods = ctx.input(|i| i.modifiers);
                        grab_capture_of(ctx, egui::ViewportId::ROOT, s.shared.hide_cursor.load(std::sync::atomic::Ordering::Acquire));
                    }
                }
            } else {
                if s.player_closed && s.captured && crate::native_input::foreground_is_ours() {
                    // Transfer capture back to the player when its picture is reopened.
                    release_capture(ctx);
                    ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
                    ctx.send_viewport_cmd_to(player_id(), ViewportCommand::Focus);
                    grab_capture_of(ctx, player_id(), s.shared.hide_cursor.load(std::sync::atomic::Ordering::Acquire));
                }
                s.player_closed = false;
                let r = player_window(ctx, s, connected, &layer, &legend);
                if s.playstation && !end && !r.end && connected && !s.player_closed && frames > self.ps_panel.presented_frame {
                    self.ps_panel.presented_frame=frames;
                    if let Some(ps)=&self.ps { ps.video_presented(); }
                }
                end |= r.end;
                start_capture |= r.capture;
                if r.save.is_some() {
                    save_profile = r.save;
                }
            }
        }

        if start_capture && connected && !s.captured {
            resume_mapping(s, ctx);
        }
        if pc_window && session_input_in_root(s) {
            if s.captured && crate::native_input::foreground_is_ours() {
                live_frame(ctx);
            }
            finder_overlay(ctx, s);
        }
        if let Some(on) = low_toggle {
            self.apply_low_latency(on);
            if let Some(sess) = self.session.as_ref() {
                sess.shared.input_hz.store(
                    self.settings.input_hz,
                    std::sync::atomic::Ordering::Relaxed,
                );
            }
            self.toast(
                if on {
                    crate::i18n::t("已切到低延迟键鼠").to_string()
                } else {
                    crate::i18n::t("已切回串流直连").to_string()
                },
                false,
            );
        }
        ctx.request_repaint_after(Duration::from_millis(33));

        if sens_changed {
            save_profile = Some(sens_draft.clone());
        }
        if let Some(p) = save_profile {
            // Saving alone leaves the input thread running with the old sensitivity.
            if let Some(session) = &self.session {
                session.shared.mapper.lock().unwrap().set_profile(p.clone());
            }
            if let Some(i) = self.profiles.iter().position(|x| x.id == p.id) {
                self.profiles[i] = p.clone();
            }
            match self.storage.save_profile(&p) {
                Ok(()) => self.toast(
                    if sens_changed {
                        crate::i18n::format_bilingual!("灵敏度设置已应用并保存到「{}」", "Sensitivity applied and saved to {}", crate::i18n::t(&p.name))
                    } else {
                        crate::i18n::format_bilingual!("死区 {:.2} 已保存到「{}」", "Dead zone {:.2} saved to {}", p.mouse.deadzone, crate::i18n::t(&p.name))
                    },
                    false,
                ),
                Err(e) => self.toast(crate::i18n::format_bilingual!("无法保存：{e:#}", "Could not save: {e:#}"), true),
            }
        }
        if pipe_error.is_some() {
            self.toast(crate::i18n::t("此显卡无法运行这些画面设置。现在显示普通画面。"), true);
        }
        if reload_stream && !end {
            if self.session.as_ref().is_some_and(|s|s.playstation) {
                if let Some(console) = self.ps.as_ref().and_then(|ps|ps.snapshot().paired.into_iter().find(|c| self.session.as_ref().is_some_and(|s|s.console.server_id==c.id))) {
                    self.ps_panel.pending_start=Some(console);
                    self.end_session(ctx);
                    self.toast("正在重新连接 PS 会话与画面…",false);
                }
                return;
            }
            let (console, mode) = match self.session.as_ref() {
                Some(s) => (s.console.clone(), s.mode),
                None => {
                    return;
                }
            };
            self.end_session(ctx);
            self.start_session(console, mode);
            self.toast(crate::i18n::t("正在用新设置重连…").to_string(), false);
            return;
        }
        if end {
            self.end_session(ctx);
        }
    }
}

/// Optional captures of the processed real picture for rendering checks.
fn dump_picture(p: &Pipeline, gl: &eframe::glow::Context, pic: &mut PictureState, frames: u64) {
    static DIR: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    let Some(dir) = DIR.get_or_init(|| std::env::var_os("XSTREAM_PICTURE_DUMP").map(Into::into)) else { return; };
    let key = p.version();
    if frames < 240 || pic.dumped.0 >= 6 || pic.dumped.1 == key { return; }
    if let Some((w, h, px)) = p.read_output(gl) {
        write_bmp(&dir.join(format!("{}-real.bmp", pic.dumped.0)), w, h, &px);
        pic.dumped = (pic.dumped.0 + 1, key);
    }
}

/// Test runs: XSTREAM_PICTURE_SIZE=2560x1440 makes the GPU scale to that size whatever the
/// window's size is (to look at upscaling without a large window).
fn forced_picture_size() -> Option<[u32; 2]> {
    static SIZE: std::sync::OnceLock<Option<[u32; 2]>> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| {
        let v = std::env::var("XSTREAM_PICTURE_SIZE").ok()?;
        let (w, h) = v.split_once('x')?;
        Some([w.parse().ok()?, h.parse().ok()?])
    })
}

fn player_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("xstreampad-player")
}

#[derive(Default)]
struct PlayerResult {
    end: bool,
    capture: bool,
    save: Option<Profile>,
}

/// PC Play's own window: the picture, mouse capture, hotkeys and F7 binding legend.
/// Closing it ends the session.
fn player_window(
    ctx: &egui::Context,
    s: &mut Session,
    connected: bool,
    layer: &str,
    legend: &ControlsLegend,
) -> PlayerResult {
    let mut out = PlayerResult::default();
    let builder = egui::ViewportBuilder::default()
        .with_title(format!("{} – {}", crate::i18n::t("X流柄"), if s.playstation {"PlayStation"} else {"Xbox"}))
        .with_inner_size([1280.0, 720.0])
        .with_min_inner_size([480.0, 270.0]);
    ctx.show_viewport_immediate(player_id(), builder, |ui, _class| {
        let pctx = ui.ctx().clone();
        if pctx.input(|i| i.viewport().close_requested()) {
            out.end = true;
        }
        let input = session_input(s, &pctx, true);
        out.save = input.save;
        out.capture = input.capture;
        // The picture's on-screen rectangle; overlays sit inside it, not over the black bars.
        let mut picture = pctx.content_rect();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::BLACK))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let click = ui.interact(rect, ui.scope_id().with("stage"), egui::Sense::click());
                // Where the picture goes (aspect-fit), and its size in real pixels for the
                // optional picture processing, which renders at exactly that size.
                let [vw, vh] = s.video_size;
                let aspect = if vw > 0 && vh > 0 {
                    vw as f32 / vh as f32
                } else {
                    16.0 / 9.0
                };
                let fit = if rect.width() / rect.height() > aspect {
                    vec2(rect.height() * aspect, rect.height())
                } else {
                    vec2(rect.width(), rect.width() / aspect)
                };
                let pic = egui::Rect::from_center_size(rect.center(), fit);
                picture = pic;
                let ppp = ui.ctx().pixels_per_point();
                s.picture_target = forced_picture_size().unwrap_or([
                    (fit.x * ppp).round().max(16.0) as u32,
                    (fit.y * ppp).round().max(16.0) as u32,
                ]);
                if let Some((id, uv)) = s.picture_tex {
                    ui.painter().image(
                        id,
                        pic,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), uv.to_pos2()),
                        Color32::WHITE,
                    );
                } else if let Some(tex) = &s.texture {
                    let size = tex.size_vec2();
                    let scale = (rect.width() / size.x).min(rect.height() / size.y);
                    let r = egui::Rect::from_center_size(rect.center(), size * scale);
                    ui.painter().image(
                        tex.id(),
                        r,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if connected {
                            crate::i18n::t("正在等待画面…")
                        } else {
                            crate::i18n::t(if s.playstation {"正在连接你的 PS…"} else {"正在连接你的 Xbox…"})
                        },
                        body(18.0),
                        Color32::from_gray(170),
                    );
                }
                if connected && !s.captured && click.clicked() {
                    out.capture = true;
                }
            });
        if s.captured && crate::native_input::foreground_is_ours() {
            live_frame(&pctx);
        }
        session_overlays(&pctx, s, connected);
        if s.show_hud && connected {
            controls_legend(&pctx, layer, legend, picture);
        }
        game_tip(&pctx, s, connected, picture);
        finder_overlay(&pctx, s);
        pctx.request_repaint_after(Duration::from_millis(16));
    });
    out
}

/// Only the viewport owning capture consumes raw modifier edges and mapped input.
/// Both windows still accept session hotkeys, including F8 to resume from the main page.
fn session_input_in_root(s: &Session) -> bool {
    s.mode != PlayMode::Pc || s.shared.video_off.load(std::sync::atomic::Ordering::Relaxed)
}

fn suspend_mapping(s: &mut Session, ctx: &egui::Context) {
    if let Some(input)=&s.native_input { input.cancel_resume(); }
    if s.captured { crate::desktop_cn::sound::transition(false); }
    s.captured = false;
    s.paused = true;
    s.mods = egui::Modifiers::default();
    s.shared.set_mapping_enabled(false);
    release_session_windows(ctx);
}

fn release_session_windows(ctx: &egui::Context) {
    for id in [egui::ViewportId::ROOT, player_id()] {
        ctx.send_viewport_cmd_to(id, ViewportCommand::CursorGrab(egui::CursorGrab::None));
        ctx.send_viewport_cmd_to(id, ViewportCommand::CursorVisible(true));
        ctx.send_viewport_cmd_to(id, ViewportCommand::Fullscreen(false));
    }
}

fn resume_mapping(s: &mut Session, ctx: &egui::Context) {
    let auto_veyra = s.shared.auto_focus_veyra.load(std::sync::atomic::Ordering::Acquire);
    if auto_veyra && s.native_input.as_ref().is_some_and(|input|input.resume_in_veyra()) {
        // Activation and capture happen together on the independent worker. Do
        // not focus our player while Windows is restoring the Veyra window.
        for id in [egui::ViewportId::ROOT,player_id()] {
            ctx.send_viewport_cmd_to(id,ViewportCommand::CursorGrab(egui::CursorGrab::None));
            ctx.send_viewport_cmd_to(id,ViewportCommand::CursorVisible(true));
        }
        s.mods=egui::Modifiers::default();
        return;
    }
    if let Some(input)=&s.native_input { input.cancel_resume(); }
    if s.local_output {
        if !s.native_input.as_ref().is_some_and(|input|input.resume_foreground()) {
            return;
        }
        crate::desktop_cn::sound::transition(true);
        s.captured = true;
        s.paused = false;
        return;
    }
    s.shared.set_mapping_enabled(true);
    crate::desktop_cn::sound::transition(true);
    s.captured = true;
    s.paused = false;
    s.mods = egui::Modifiers::default();
    let id = if session_input_in_root(s) { egui::ViewportId::ROOT } else { player_id() };
    ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
    grab_capture_of(ctx, id, s.shared.hide_cursor.load(std::sync::atomic::Ordering::Acquire));
    if session_input_in_root(s) {
        s.mods = ctx.input(|i| i.modifiers);
    }
}

/// Returns capture requests and a profile saved by the deadzone finder.
fn session_input(s: &mut Session, ctx: &egui::Context, owns_input: bool) -> PlayerResult {
    let mut out = PlayerResult::default();
    let now = s.shared.now_ms();
    let res = if let Some(native) = s.native_input.as_ref().filter(|n| n.active()) {
        let commands = native.drain();
        if commands.contains(&crate::native_input::Command::BridgeChanged)
            || (s.local_output && commands.contains(&crate::native_input::Command::FocusLost)) {
            // The native worker already applied this transition and played the cue.
            // Never focus or restore a hidden viewport when applying a background F8.
            if !s.local_output && !s.shared.mapping_enabled() { release_session_windows(ctx); }
            s.mods = egui::Modifiers::default();
            s.captured = s.shared.mapping_enabled();
            s.paused = !s.captured;
        }
        InputResult {
            hotkeys: commands.iter().filter_map(|c| match c {
                crate::native_input::Command::Hotkey(k) => Some(*k), _ => None,
            }).collect(),
            lost_focus: !s.local_output && commands.contains(&crate::native_input::Command::FocusLost),
        }
    } else if owns_input {
        let mut m = s.shared.mapper.lock().unwrap();
        feed_input(ctx, &mut m, s.captured, &mut s.mods, now)
    } else {
        InputResult {
            hotkeys: ctx.input(|i| i.events.iter().filter_map(|event| match event {
                egui::Event::Key { key, physical_key, pressed: true, repeat: false, .. }
                    if matches!(physical_key.unwrap_or(*key), KEY_RELEASE | KEY_FINDER | KEY_HUD | KEY_FULLSCREEN) =>
                        Some(physical_key.unwrap_or(*key)),
                _ => None,
            }).collect()),
            lost_focus: false,
        }
    };
    if res.lost_focus && s.captured {
        suspend_mapping(s, ctx);
        return out;
    }
    for k in res.hotkeys {
        match k {
            KEY_RELEASE if s.captured || out.capture => {
                out.capture = false;
                suspend_mapping(s, ctx);
            }
            KEY_RELEASE if s.shared.status().phase == Phase::Connected => out.capture = true,
            KEY_HUD => s.show_hud = !s.show_hud,
            KEY_FULLSCREEN if !s.local_output => {
                let native = s.native_input.as_ref().is_some_and(|n|n.active());
                let id = if native {
                    ctx.input(|i|i.raw.viewports.iter().find_map(|(id,v)|
                        (v.focused==Some(true)).then_some(*id)))
                        .unwrap_or_else(|| if session_input_in_root(s) {egui::ViewportId::ROOT}else{player_id()})
                } else { ctx.viewport_id() };
                let fs=ctx.input(|i|i.raw.viewports.get(&id).and_then(|v|v.fullscreen).unwrap_or(false));
                ctx.send_viewport_cmd_to(id,ViewportCommand::Fullscreen(!fs));
            }
            KEY_FINDER if !s.local_output => {
                let mut f = s.shared.finder.lock().unwrap();
                let mut m = s.shared.mapper.lock().unwrap();
                if let Some(v) = f.take() {
                    let mut p = m.profile().clone();
                    p.mouse.deadzone = (v * 100.0).round() / 100.0;
                    m.set_profile(p.clone());
                    out.save = Some(p);
                } else if s.captured {
                    // Only while you're in control: it moves the camera on the console.
                    *f = Some((m.profile().mouse.deadzone - 0.08).max(0.05));
                }
            }
            _ => {}
        }
    }
    if s.shared.finder.lock().unwrap().is_some() {
        let step = ctx.input(|i| {
            i.events
                .iter()
                .map(|e| match e {
                    egui::Event::Key {
                        key: egui::Key::CloseBracket,
                        pressed: true,
                        ..
                    } => 0.01,
                    egui::Event::Key {
                        key: egui::Key::OpenBracket,
                        pressed: true,
                        ..
                    } => -0.01,
                    _ => 0.0,
                })
                .sum::<f32>()
        });
        if step != 0.0 {
            if let Some(v) = s.shared.finder.lock().unwrap().as_mut() {
                *v = (*v + step).clamp(0.0, 0.6);
            }
        }
    }
    out
}

/// 把一帧手柄状态换算成 ViGEm 的 XInput 报文。
#[cfg(windows)]
fn vigem_report(f: &PadFrame) -> crate::vigem::XusbReport {
    crate::vigem::report(f)
}

fn local_console() -> ConsoleInfo {
    ConsoleInfo { server_id: String::new(), name: "Veyra".into(), console_type: "Xbox".into(),
        power_state: "On".into(), out_of_home: false }
}

/// 齿轮图标 + 设置的小按钮。
/// 带图标的小按钮："save" 软盘 / "load" 文件夹。
/// Picture 视图里的鼠标示意图：左/右/中键、滚轮、两个侧键。


/// 滚轮上/下：独立的小控件，放在鼠标图例左下角。
fn wheel_widget(ui: &mut Ui, look: &dyn Fn(&str) -> (bool, String, String), sel: Option<&str>) -> Option<&'static str> {
    let mut hit = None;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 3.0;
        for (code, name) in [("WheelUp", crate::i18n::t("滚轮上")), ("WheelDown", crate::i18n::t("滚轮下"))] {
            let name = if crate::i18n::is_en() {
                if code == "WheelUp" { "Wheel ↑" } else { "Wheel ↓" }
            } else { name };
            let (bound, chip, label) = look(code);
            let (rect, resp) = ui.allocate_exact_size(vec2(96.0, 24.0), egui::Sense::click());
            let p = ui.painter();
            let fill = if bound { SIGNAL.gamma_multiply(0.18) } else { KEY };
            p.rect_filled(rect, CornerRadius::same(7), fill);
            p.rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::new(1.2, if sel == Some(code) { SIGNAL } else { EDGE }),
                egui::StrokeKind::Inside,
            );
            p.text(
                egui::pos2(rect.left() + 8.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                body(12.0),
                INK,
            );
            let right = if bound {
                format!("{chip} {label}")
            } else {
                crate::i18n::t("空闲").to_string()
            };
            p.text(
                egui::pos2(rect.right() - 8.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                right,
                body(11.0),
                if bound { SIGNAL_TEXT } else { MUTED },
            );
            if resp.clicked() {
                hit = Some(code);
            }
        }
    });
    hit
}

/// 「关掉画面」按钮：右侧指示灯显示画面是否已关闭。
/// The current language; click to switch between Simplified Chinese and English.
/// Page-local controls scroll and clip with the header, with space for the scroll bar.
fn settings_header(ui: &mut Ui, profile_name: &str, enabled: bool) -> egui::Response {
    let controls = |ui: &mut Ui| {
        ui.add_enabled_ui(enabled, |ui| {
            let response = lang_button(ui, crate::i18n::is_en());
            ui.add_space(8.0);
            ui.label(RichText::new(crate::i18n::t("语言：")).font(body(14.0)).color(MUTED));
            response
        }).inner
    };
    ui.add_space(22.0);
    let response = if ui.available_width() >= 760.0 {
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), egui::Sense::hover());
        ui.painter().text(header.center(), egui::Align2::CENTER_CENTER,
            crate::i18n::t("设置"), display(34.0), INK);
        let mut controls_ui = ui.new_child(egui::UiBuilder::new()
            .id_salt("language-control")
            .max_rect(egui::Rect::from_min_max(
                egui::pos2(header.right() - 226.0, header.top()),
                egui::pos2(header.right() - 16.0, header.bottom())))
            .layout(egui::Layout::right_to_left(egui::Align::Center)));
        controls(&mut controls_ui)
    } else {
        let response = ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(16.0);
                controls(ui)
            }).inner
        }).inner;
        ui.add_space(8.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(crate::i18n::t("设置")).font(display(34.0)).color(INK));
        });
        response
    };
    if !profile_name.is_empty() {
        ui.add_space(2.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(crate::i18n::t(profile_name)).font(body(17.0)).color(MUTED));
        });
    }
    ui.add_space(14.0);
    response
}

fn lang_button(ui: &mut Ui, english: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(100.0, 34.0), egui::Sense::click());
    let fill = if resp.hovered() { HOVER } else { KEY };
    ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.2, EDGE),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        if english { "ENG" } else { "CN简体" },
        body(14.0),
        INK,
    );
    resp
}

fn video_off_button(ui: &mut Ui, on: bool, enabled: bool) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(180.0, 34.0), sense);
    let fill = if !enabled {
        IDLE
    } else if resp.hovered() {
        HOVER
    } else {
        KEY
    };
    ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(9),
        Stroke::new(1.2, if on { SIGNAL } else { EDGE }),
        egui::StrokeKind::Inside,
    );
    let text_col = if enabled { INK } else { MUTED };
    ui.painter().text(
        egui::pos2(rect.left() + 14.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::i18n::t("关掉画面"),
        body(14.0),
        text_col,
    );
    let dot = egui::pos2(rect.right() - 18.0, rect.center().y);
    ui.painter().circle_filled(
        dot,
        5.0,
        if on {
            egui::Color32::from_rgb(0x2e, 0xb8, 0x6a)
        } else {
            egui::Color32::from_rgb(0x90, 0x90, 0x90)
        },
    );
    ui.painter()
        .circle_stroke(dot, 5.0, Stroke::new(1.0, EDGE));
    resp
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfileFileAction { Load, Save, New }

/// Keep file actions separate from rendering so native dialogs open after the click is collected.
fn profile_file_toolbar(ui: &mut Ui, profiles: &[Profile], current: usize) -> (Option<usize>, Option<ProfileFileAction>) {
    let mut picked = None;
    let mut action = None;
    let available = ui.available_width();
    let button_width = ((available - 90.0 - 18.0) / 3.0).clamp(56.0, 86.0);
    let filename_width = (available - 3.0 * button_width - 18.0).clamp(90.0, 240.0);
    let total = 3.0 * button_width + filename_width + 18.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add_space(((available - total) / 2.0).max(0.0));
        if icon_button(ui, "load", crate::i18n::t("加载"), button_width)
            .on_hover_text(crate::i18n::t("复制配置到软件中，原文件不变。")).clicked() {
            action = Some(ProfileFileAction::Load);
        }
        let filename = profiles[current].display_file_name();
        egui::ComboBox::from_id_salt("keys-profile-pick")
            .selected_text(&filename).width(filename_width).truncate()
            .show_ui(ui, |ui| {
                for (i, profile) in profiles.iter().enumerate() {
                    if ui.selectable_label(i == current, profile.display_file_name())
                        .on_hover_text(crate::i18n::t(&profile.name)).clicked() && i != current {
                        picked = Some(i);
                    }
                }
            }).response.on_hover_text(crate::i18n::format_bilingual!("配置文件：{filename}", "Profile file: {filename}"));
        if icon_button(ui, "save", crate::i18n::t("保存"), button_width)
            .on_hover_text(crate::i18n::t("只保存软件内的配置副本。")).clicked() {
            action = Some(ProfileFileAction::Save);
        }
        if icon_button(ui, "new", crate::i18n::t("新建"), button_width)
            .on_hover_text(crate::i18n::t("新建空白配置，选择电脑上的保存位置。")).clicked() {
            action = Some(ProfileFileAction::New);
        }
    });
    (picked, action)
}

fn icon_button(ui: &mut Ui, kind: &str, text: &str, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), egui::Sense::click());
    let fill = if resp.hovered() { HOVER } else { KEY };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, EDGE),
        egui::StrokeKind::Inside,
    );
    let c = egui::pos2(rect.left() + 14.0, rect.center().y);
    let col = if resp.hovered() { SIGNAL_TEXT } else { LABEL };
    if kind == "save" {
        ui.painter().rect_stroke(
            egui::Rect::from_center_size(c, vec2(11.0, 11.0)),
            CornerRadius::same(2),
            Stroke::new(1.4, col),
            egui::StrokeKind::Inside,
        );
        ui.painter().rect_filled(
            egui::Rect::from_min_size(egui::pos2(c.x - 3.0, c.y - 5.0), vec2(6.0, 4.0)),
            CornerRadius::same(1),
            col,
        );
    } else if kind == "new" {
        ui.painter().rect_stroke(
            egui::Rect::from_center_size(c, vec2(10.0, 12.0)),
            CornerRadius::same(2), Stroke::new(1.4, col), egui::StrokeKind::Inside,
        );
        for (a, b) in [(vec2(-3.0, 0.0), vec2(3.0, 0.0)), (vec2(0.0, -3.0), vec2(0.0, 3.0))] {
            ui.painter().line_segment([c + a, c + b], Stroke::new(1.2, col));
        }
    } else {
        ui.painter().rect_stroke(
            egui::Rect::from_center_size(egui::pos2(c.x, c.y + 1.0), vec2(12.0, 9.0)),
            CornerRadius::same(2),
            Stroke::new(1.4, col),
            egui::StrokeKind::Inside,
        );
        ui.painter().line_segment(
            [egui::pos2(c.x - 6.0, c.y - 4.0), egui::pos2(c.x - 2.0, c.y - 4.0)],
            Stroke::new(1.4, col),
        );
    }
    ui.painter().text(
        egui::pos2(rect.left() + 26.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        body(13.0),
        INK,
    );
    resp
}

fn gear_button(ui: &mut Ui) -> egui::Response {
    let size = vec2(152.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let fill = if resp.hovered() { HOVER } else { KEY };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), fill);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0, EDGE),
        egui::StrokeKind::Inside,
    );
    let c = egui::pos2(rect.left() + 16.0, rect.center().y);
    let color = if resp.hovered() { SIGNAL_TEXT } else { LABEL };
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::TAU / 8.0;
        let p = egui::pos2(c.x + a.cos() * 7.0, c.y + a.sin() * 7.0);
        ui.painter().circle_filled(p, 2.0, color);
    }
    ui.painter().circle_stroke(c, 5.5, Stroke::new(1.6, color));
    ui.painter().circle_filled(c, 2.0, color);
    ui.painter().text(
        egui::pos2(rect.left() + 30.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        crate::i18n::t("设置"),
        body(13.0),
        INK,
    );
    resp
}

/// The player window's "点击捕获" card. Controller feedback stays on the main page.
fn session_overlays(
    ctx: &egui::Context,
    s: &Session,
    connected: bool,
) {
    if connected && !s.captured {
        egui::Area::new(egui::Id::unique("capture-card"))
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(KEY)
                    .stroke(Stroke::new(1.0, EDGE))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(20))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(crate::i18n::t("点击以捕获鼠标和键盘"))
                                .font(bold(17.0))
                                .color(INK),
                        );
                        hint(ui, crate::i18n::t("F8：启用 / 挂起映射并释放键鼠"));
                    });
            });
    }
}

/// Both legends use the same effective layer resolution and controller ordering.
#[derive(Default, Debug, PartialEq)]
struct ControlsLegend {
    basic: Vec<(String, String)>,
    combinations: Vec<(String, String)>,
}

fn legend_input(input: &str) -> String {
    match input {
        "Up" => "↑".into(), "Down" => "↓".into(),
        "Left" => "←".into(), "Right" => "→".into(),
        _ => input_label(input),
    }
}

fn controls_legend_rows(mapper: &Mapper) -> ControlsLegend {
    use Action::*;
    let bindings = mapper.legend_bindings();
    let mut rows = ControlsLegend::default();
    let inputs_for = |action| {
        let mut inputs = Vec::new();
        for b in &bindings {
            if b.actions().count() == 1 && b.action == action {
                let label = legend_input(&b.input);
                if !inputs.contains(&label) { inputs.push(label); }
            }
        }
        inputs.join(" / ")
    };
    for action in Action::ALL {
        if action == Walk {
            for b in bindings.iter().filter(|b| b.action == Walk && b.actions().count() == 1) {
                let walk = b.walk_settings(mapper.profile().walk_magnitude);
                let stick = if walk.stick == Stick::Left { crate::i18n::t("左摇杆") } else { crate::i18n::t("右摇杆") };
                let title = format!("{} · {} {:.0}%", crate::i18n::t("慢走"), stick, walk.magnitude * 100.0);
                let input = legend_input(&b.input);
                if let Some((_, inputs)) = rows.basic.iter_mut().find(|(t, _)| *t == title) {
                    *inputs += &format!(" / {input}");
                } else { rows.basic.push((title, input)); }
            }
            continue;
        }
        let group = match action {
            DPadUp => Some((crate::i18n::t("十字键"), [DPadUp, DPadDown, DPadLeft, DPadRight], false)),
            LeftStickUp => Some((crate::i18n::t("左摇杆移动"), [LeftStickUp, LeftStickDown, LeftStickLeft, LeftStickRight],
                mapper.profile().mouse.enabled && mapper.profile().mouse.stick == crate::profile::Stick::Left)),
            RightStickUp => Some((crate::i18n::t("右摇杆移动"), [RightStickUp, RightStickDown, RightStickLeft, RightStickRight],
                mapper.profile().mouse.enabled && mapper.profile().mouse.stick == crate::profile::Stick::Right)),
            _ => Option::None,
        };
        if let Some((title, directions, mouse)) = group {
            let inputs = directions.map(inputs_for);
            let mut parts = Vec::new();
            if mouse { parts.push(crate::i18n::t("鼠标").to_string()); }
            if inputs.iter().any(|input| !input.is_empty()) {
                parts.push(inputs.map(|input| if input.is_empty() { "—".into() } else { input }).join(" · "));
            }
            if !parts.is_empty() { rows.basic.push((title.into(), parts.join(" / "))); }
        } else if !matches!(action, DPadDown | DPadLeft | DPadRight | LeftStickDown | LeftStickLeft |
            LeftStickRight | RightStickDown | RightStickLeft | RightStickRight | None) {
            let inputs = inputs_for(action);
            if !inputs.is_empty() {
                rows.basic.push((chip_text(action), inputs));
            }
        }
    }
    for b in &bindings {
        if b.actions().count() < 2 { continue; }
        let controller = binding_chip_text(b);
        let input = legend_input(&b.input);
        if let Some((_, inputs)) = rows.combinations.iter_mut().find(|(title, _)| *title == controller) {
            *inputs += &format!(" / {input}");
        } else { rows.combinations.push((controller, input)); }
    }
    rows
}

fn legend_table(ui: &mut Ui, rows: &ControlsLegend, overlay: bool, size: f32) {
    let ink = if overlay { Color32::from_white_alpha(200) } else { INK };
    let muted = if overlay { Color32::from_white_alpha(170) } else { LABEL };
    egui::Grid::new(if overlay { "controls-legend-grid" } else { "session-legend-grid" })
        .num_columns(2).spacing(vec2(12.0, if overlay { 1.0 } else { 5.0 }))
        .max_col_width((ui.available_width() * 0.55).min(220.0))
        .show(ui, |ui| {
            for title in [crate::i18n::t("手柄"), crate::i18n::t("键鼠按键")] {
                ui.label(RichText::new(title).font(bold(size)).color(muted));
            }
            ui.end_row();
            for (section, items) in [(crate::i18n::t("基础键位"), &rows.basic),
                (crate::i18n::t("组合键"), &rows.combinations)] {
                if items.is_empty() { continue; }
                ui.label(RichText::new(section).font(bold(size)).color(muted));
                ui.label(""); ui.end_row();
                for (controller, input) in items {
                    ui.label(RichText::new(controller).font(body(size)).color(ink));
                    ui.label(RichText::new(input).font(body(size)).color(muted));
                    ui.end_row();
                }
            }
        });
}

/// The main control page table is always visible, independently of the F7 video overlay.
fn session_legend(ui: &mut Ui, layer: &str, rows: &ControlsLegend, height: f32) {
    group(ui, |ui| {
        egui::Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
            ui.label(RichText::new(crate::i18n::t("键位表")).font(bold(18.0)).color(INK));
            ui.label(RichText::new(layer).font(body(12.0)).color(MUTED));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().id_salt("session-legend-scroll")
                .max_height((height - 90.0).max(100.0)).auto_shrink([false, true])
                .show(ui, |ui| legend_table(ui, rows, false, 12.0));
        });
    });
}

/// Controller on the left, effective keyboard/mouse input on the right (F7 hides it).
fn controls_legend(ctx: &egui::Context, layer: &str, rows: &ControlsLegend, picture: egui::Rect) {
    if rows.basic.is_empty() && rows.combinations.is_empty() { return; }
    let count = rows.basic.len() + rows.combinations.len() + 6;
    let size = ((picture.height() - 52.0) / count as f32 - 3.0).clamp(8.5, 11.5);
    egui::Area::new(egui::Id::unique("controls-legend"))
        .pivot(egui::Align2::RIGHT_CENTER)
        .fixed_pos(egui::pos2(picture.right() - 12.0, picture.center().y))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_max_width((picture.width() * 0.48).clamp(210.0, 370.0));
            egui::Frame::new().fill(Color32::from_black_alpha(90))
                .corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.label(RichText::new(layer).font(bold(size + 0.5))
                        .color(Color32::from_white_alpha(180)));
                    legend_table(ui, rows, true, size);
                    ui.add_space(2.0);
                    ui.label(RichText::new(crate::i18n::t("F7 隐藏"))
                        .font(mono(size - 1.0)).color(Color32::from_white_alpha(100)));
                });
        });
}

/// How long the "游戏不认你的按键？" tip stays up after the picture appears.
const TIP_SECS: f32 = 10.0;

/// A short tip at the top of the picture for the first seconds of a session: a game started
/// with another controller ignores X流柄's until you hand it over from the Xbox guide.
fn game_tip(ctx: &egui::Context, s: &mut Session, connected: bool, picture: egui::Rect) {
    if !connected || s.shared.video_frames.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    if s.tip_since.is_none() {
        // A soft notification chime as the tip appears.
        crate::chime::play_notification();
    }
    let age = s.tip_since.get_or_insert_with(Instant::now).elapsed().as_secs_f32();
    if age > TIP_SECS {
        return;
    }
    // Ease in quickly (settling down into place), ease out over the last 1.5 s.
    let fade_in = motion::ease_out(age / 0.4);
    let fade = fade_in.min(1.0 - motion::ease_out(1.0 - (TIP_SECS - age) / 1.5));
    // Name the keys this profile uses for the console's home button and A / Cross.
    let key_for = |action: Action| -> Option<String> {
        let m = s.shared.mapper.lock().unwrap();
        m.profile()
            .layers
            .first()
            .and_then(|l| l.bindings.iter().find(|b| b.actions().any(|a| a == action) && !b.input.is_empty()))
            .map(|b| input_label(&b.input))
    };
    // "Xbox 键" / "A", or "PS 键" / "Cross" on a PlayStation.
    let (home_name, a_name) = (Action::Nexus.label(), Action::A.label());
    let xbox = key_for(Action::Nexus)
        .map(|k| format!("{k}（{home_name}）"))
        .unwrap_or_else(|| format!("{home_name}"));
    let a = key_for(Action::A)
        .map(|k| format!("{k}（{a_name}）"))
        .unwrap_or_else(|| a_name.into());
    let white = |alpha: f32| Color32::from_white_alpha((alpha * fade * 255.0) as u8);
    egui::Area::new(egui::Id::unique("game-tip"))
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(egui::pos2(
            picture.center().x,
            picture.top() + 24.0 - 8.0 * (1.0 - fade_in),
        ))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(Color32::from_black_alpha((170.0 * fade) as u8))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(18, 12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(crate::i18n::t("游戏不认你的按键？"))
                            .font(bold(16.0))
                            .color(white(0.95)),
                    );
                    ui.label(
                        RichText::new(crate::i18n::format_bilingual!("按 {xbox}，选中游戏图标，再按 {a} 用 X流柄 启动它。", "Press {xbox}, select the game tile, then press {a} to start it with XStreamPad."
                        ))
                        .font(body(14.5))
                        .color(white(0.8)),
                    );
                });
        });
}

/// Keyboard hints shared by the settings page and the in-game deadzone finder.
fn deadzone_adjustment_hint(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        keycap_sized(ui, "[", mono(16.0), 24.0, false, false);
        hint(ui, crate::i18n::t("减小"));
        keycap_sized(ui, "]", mono(16.0), 24.0, false, false);
        hint(ui, crate::i18n::t("增大；再按"));
        keycap(ui, "F6");
        hint(ui, crate::i18n::t("保存。"));
    });
}

/// The deadzone finder card (F6), in whichever window takes the input.
fn finder_overlay(ctx: &egui::Context, s: &Session) {
    if let Some(v) = *s.shared.finder.lock().unwrap() {
        egui::Area::new(egui::Id::unique("finder"))
            .anchor(egui::Align2::RIGHT_TOP, vec2(-18.0, 76.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(KEY)
                    .stroke(Stroke::new(1.5, SIGNAL))
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(300.0);
                        ui.label(RichText::new(crate::i18n::t("死区查找")).font(bold(16.0)).color(INK));
                        ui.label(
                            RichText::new(crate::i18n::format_bilingual!("右摇杆：{v:.2}", "Right stick: {v:.2}"))
                                .font(mono(14.0))
                                .color(INK),
                        );
                        hint(ui, crate::i18n::t("观察游戏镜头，调到镜头刚开始转动的位置。"));
                        deadzone_adjustment_hint(ui);
                    });
            });
    }
}

fn short_console(c: &ConsoleInfo) -> String {
    match c.console_type.as_str() {
        "XboxSeriesX" => "Series X",
        "XboxSeriesS" => "Series S",
        "XboxOneX" => "One X",
        "XboxOneS" => "One S",
        _ => "Xbox",
    }
    .to_string()
}

fn short_game(g: &str) -> String {
    let g = crate::i18n::t(g);
    let words: Vec<&str> = g.split_whitespace().collect();
    if words.len() > 4 {
        words[..4].join(" ") + "…"
    } else {
        g.to_string()
    }
}

/// Coverage of the selected layer, shared by the picture and list views.
fn unbound_controls_panel(ui: &mut Ui, profile: &Profile, layer: usize) {
    let missing = crate::mapper::unbound_controls(profile, layer);
    let buttons: Vec<Action> = missing.iter().copied().filter(|a| Action::BUTTONS.contains(a)).collect();
    let sticks: Vec<Action> = missing.iter().copied().filter(|a| !Action::BUTTONS.contains(a)).collect();
    let layer_name = profile.layers.get(layer).map(|l| crate::i18n::layer_name(&l.name)).unwrap_or_default();
    egui::Frame::new()
        .fill(KEY)
        .stroke(egui::Stroke::new(1.0, EDGE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(crate::i18n::t("未绑定的手柄按键")).font(bold(14.0)).color(INK));
                ui.label(RichText::new(crate::i18n::format_bilingual!("当前图层：{layer_name} · 已计入继承绑定和鼠标摇杆", "Layer: {layer_name} · Includes inherited bindings and mouse stick"))
                    .font(body(12.0)).color(LABEL));
            });
            for (label, controls) in [(crate::i18n::t("按键 / 扳机："), &buttons), (crate::i18n::t("摇杆方向："), &sticks)] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(label).font(body(13.0)).color(LABEL));
                    if controls.is_empty() {
                        ui.label(RichText::new(crate::i18n::t("全部已绑定")).font(body(13.0)).color(INK));
                    } else {
                        for action in controls {
                            egui::Frame::new()
                                .fill(IDLE)
                                .stroke(egui::Stroke::new(1.0, EDGE))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(Margin::symmetric(7, 3))
                                .show(ui, |ui| {
                                    ui.label(RichText::new(short_action(*action)).font(body(13.0)).color(SIGNAL));
                                });
                        }
                    }
                });
            }
        });
    ui.add_space(10.0);
}

/// Short controller name for list subtitles (e.g. "RT").
fn short_action(a: Action) -> &'static str {
    if crate::profile::playstation_names() {
        // Action::label already gives the short PlayStation names (L1, R2, Options…).
        return match a {
            Action::LeftThumb => "L3",
            Action::RightThumb => "R3",
            other => other.label(),
        };
    }
    match a {
        Action::LeftShoulder => "LB",
        Action::RightShoulder => "RB",
        Action::LeftTrigger => "LT",
        Action::RightTrigger => "RT",
        Action::LeftThumb => "L3",
        Action::RightThumb => "R3",
        Action::Nexus => crate::i18n::t("Xbox 键"),
        other => other.label(),
    }
}

fn mode_text(m: BindMode) -> &'static str {
    match m {
        BindMode::Hold => "hold",
        BindMode::Toggle => crate::i18n::t("按一次，不用按住"),
        BindMode::Tap => "tap",
        BindMode::Turbo => crate::i18n::t("按住时重复"),
        BindMode::DoubleTapRamp => crate::i18n::t("双击渐进"),
    }
}

fn mode_hint(m: BindMode) -> &'static str {
    match m {
        BindMode::Hold => crate::i18n::t("按住键时一直按下。"),
        BindMode::Toggle => crate::i18n::t("保持按下，直到再按一次。"),
        BindMode::Tap => crate::i18n::t("短按一下。"),
        BindMode::Turbo => crate::i18n::t("按住时反复按下。"),
        BindMode::DoubleTapRamp => crate::i18n::t("单按并按住：100%；300 毫秒内双击并按住第二下：20% → 100%，历时 1.5 秒。松开归零。"),
    }
}

fn setup_group(ui: &mut Ui) {
    group(ui, |ui| {
        let steps = [
            (
                crate::i18n::t("打开远程功能"),
                crate::i18n::t("设置 > 设备和连接 > 远程功能。"),
            ),
            (crate::i18n::t("电源模式：睡眠"), crate::i18n::t("这样 X流柄 才能唤醒主机。")),
            (
                crate::i18n::t("允许连接"),
                crate::i18n::t("Xbox 应用偏好：允许任何设备，或仅已登录档案。"),
            ),
            (
                crate::i18n::t("同一家庭网络"),
                crate::i18n::t("有线以太网延迟最低。"),
            ),
        ];
        for (i, (t, s)) in steps.iter().enumerate() {
            row(
                ui,
                i == 0,
                t,
                s,
                RowOptions {
                    lead: Lead::Key((i + 1).to_string(), false),
                    ..Default::default()
                },
                |_| {},
            );
        }
    });
}

fn confirm(question: &str) -> bool {
    rfd::MessageDialog::new()
        .set_title(crate::i18n::t("X流柄"))
        .set_description(question)
        .set_buttons(rfd::MessageButtons::YesNo)
        .show()
        == rfd::MessageDialogResult::Yes
}

/// The next key / mouse button / wheel notch / modifier pressed this frame, as a binding code.
/// A modifier on its own is bound when it's let go, so Shift+Esc can still mean "绑定 Esc".
fn next_input(ctx: &egui::Context) -> Option<String> {
    next_input_with_modifier_mask(ctx, crate::keys::has_sided_modifiers().then(crate::keys::mask))
}

fn next_input_with_modifier_mask(ctx: &egui::Context, side_mask: Option<u32>) -> Option<String> {
    enum Mods {
        None,
        Alone(&'static str),
        Several,
    }
    let held_id = next_input_held_id();
    let (found, mods) = next_input_event(ctx);
    if found.is_some() {
        ctx.data_mut(|d| d.remove_temp::<String>(held_id));
        return found;
    }
    let mods = if let Some(mask) = side_mask {
        match mask.count_ones() {
            0 => Mods::None,
            1 => Mods::Alone(crate::keys::MODS.iter().find(|(bit, _)| mask & bit != 0).unwrap().1),
            _ => Mods::Several,
        }
    } else { match mods {
        (true, false, false) => Mods::Alone("Shift"),
        (false, true, false) => Mods::Alone("Ctrl"),
        (false, false, true) => Mods::Alone("Alt"),
        (false, false, false) => Mods::None,
        _ => Mods::Several,
    }};
    match mods {
        Mods::Alone(m) => {
            ctx.data_mut(|d| d.insert_temp(held_id, m.to_string()));
            None
        }
        Mods::Several => {
            ctx.data_mut(|d| d.remove_temp::<String>(held_id));
            None
        }
        // Released with nothing else pressed in between: that modifier is the binding.
        Mods::None => ctx.data_mut(|d| d.remove_temp::<String>(held_id)),
    }
}

fn next_input_held_id() -> egui::Id {
    egui::Id::unique("next-input-held-modifier")
}

/// Forget a modifier remembered by an earlier key pick (call when a new pick starts).
fn reset_next_input(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove_temp::<String>(next_input_held_id()));
}

/// This frame's first key / button / wheel input as a binding code, and which of
/// (Shift, Ctrl, Alt) are held.
fn next_input_event(ctx: &egui::Context) -> (Option<String>, (bool, bool, bool)) {
    let m = ctx.input(|i| i.modifiers);
    let mods = (m.shift, m.ctrl, m.alt);
    let found = ctx.input(|i| {
        for e in &i.events {
            match e {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    let k = physical_key.unwrap_or(*key);
                    if matches!(k, KEY_RELEASE | KEY_FINDER | KEY_HUD | KEY_FULLSCREEN) { continue; }
                    if k == egui::Key::Escape && !modifiers.shift {
                        return Some("__cancel".to_string());
                    }
                    // Keep physical sides when a backend supplies modifier key events.
                    return Some(
                        match k.name() {
                            "ShiftLeft" => "LShift", "ShiftRight" => "RShift",
                            "ControlLeft" => "LCtrl", "ControlRight" => "RCtrl",
                            "AltLeft" => "LAlt", "AltRight" => "RAlt",
                            other => other,
                        }
                        .to_string(),
                    );
                }
                egui::Event::PointerButton {
                    button,
                    pressed: true,
                    ..
                } => return Some(mouse_name(*button).to_string()),
                egui::Event::MouseWheel { delta, .. } if delta.y != 0.0 => {
                    return Some(
                        if delta.y > 0.0 {
                            "WheelUp"
                        } else {
                            "WheelDown"
                        }
                        .to_string(),
                    )
                }
                _ => {}
            }
        }
        None
    });
    (found, mods)
}

fn open_folder(path: &std::path::Path) {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "windows")]
    let cmd = "explorer";
    #[cfg(target_os = "macos")]
    let cmd = "open";
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let cmd = "xdg-open";
    let _ = std::process::Command::new(cmd).arg(path).spawn();
}

enum PanelCmd {
    Close,
    Assign(Action),
    Combo(Vec<Action>),
    Combination(Vec<Action>),
    Free,
    Mode(BindMode),
    Walk(WalkSettings),
    Name(String),
    Switch(Option<LayerTarget>),
}

/// Controller name on keycaps and chips (ASCII so every font has it).
fn chip_text(a: Action) -> String {
    match a {
        Action::LeftStickUp => "LS up".into(),
        Action::LeftStickDown => "LS dn".into(),
        Action::LeftStickLeft => "LS lt".into(),
        Action::LeftStickRight => "LS rt".into(),
        Action::RightStickUp => "RS up".into(),
        Action::RightStickDown => "RS dn".into(),
        Action::RightStickLeft => "RS lt".into(),
        Action::RightStickRight => "RS rt".into(),
        Action::DPadUp => "D up".into(),
        Action::DPadDown => "D dn".into(),
        Action::DPadLeft => "D lt".into(),
        Action::DPadRight => "D rt".into(),
        Action::Nexus if crate::profile::playstation_names() => "PS".into(),
        Action::Nexus => "Xbox".into(),
        Action::A if crate::profile::playstation_names() => "×".into(),
        Action::B if crate::profile::playstation_names() => "O".into(),
        Action::X if crate::profile::playstation_names() => "Sq".into(),
        Action::Y if crate::profile::playstation_names() => "Tri".into(),
        Action::Walk => "Walk".into(),
        Action::None => "".into(),
        other => short_action(other).to_string(),
    }
}

fn binding_chip_text(binding: &Binding) -> String {
    binding.actions().map(chip_text).collect::<Vec<_>>().join(" + ")
}

fn set_binding_combination(binding: &mut Binding, actions: Vec<Action>) {
    if actions.len() < 2 { return; }
    binding.action = actions[0];
    binding.extra_actions = actions[1..].to_vec();
    binding.normalize_combo();
}

/// Keep edits in a draft until Apply; cancel never changes the saved binding.
fn combination_picker(ui: &mut Ui, id: egui::Id) -> Option<Vec<Action>> {
    let mut draft = ui.data_mut(|d| d.get_temp::<Vec<Action>>(id))?;
    let mut apply = false;
    let mut cancel = false;
    let response = egui::Modal::new(id.with("modal")).show(ui.ctx(), |ui| {
        ui.set_width(360.0);
        ui.label(RichText::new(crate::i18n::t("组合键")).font(display(22.0)));
        hint(ui, crate::i18n::t("选择至少两个手柄按键；按下和松开时一起触发。"));
        ui.add_space(8.0);
        egui::Grid::new(id.with("buttons")).num_columns(2).spacing(vec2(20.0, 8.0)).show(ui, |ui| {
            for (i, action) in Action::BUTTONS.into_iter().enumerate() {
                let mut selected = draft.contains(&action);
                if ui.checkbox(&mut selected, action.label()).changed() {
                    if selected { draft.push(action); } else { draft.retain(|a| *a != action); }
                }
                if i % 2 == 1 { ui.end_row(); }
            }
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.label(draft.iter().map(|a| chip_text(*a)).collect::<Vec<_>>().join(" + "));
        ui.horizontal(|ui| {
            apply = ui.add_enabled(draft.len() >= 2, egui::Button::new(crate::i18n::t("应用组合键"))).clicked();
            cancel = ui.button(crate::i18n::t("取消")).clicked();
        });
    });
    if apply || cancel || response.should_close() {
        ui.data_mut(|d| d.remove::<Vec<Action>>(id));
        apply.then_some(draft)
    } else {
        ui.data_mut(|d| d.insert_temp(id, draft));
        None
    }
}

/// The primary action stays in the normal selector; extras share its activation mode.
fn combo_binding_editor(ui: &mut Ui, binding: &mut Binding) -> bool {
    let mut changed = false;
    control_row(ui, false, crate::i18n::t("组合按键"),
        crate::i18n::t("与主按键同时按下和松开；可多选。"), |ui| {
        ui.add_enabled_ui(binding.action != Action::None, |ui| {
            egui::ComboBox::from_id_salt("combo-actions")
                .width(210.0)
                .selected_text(if binding.extra_actions.is_empty() {
                    crate::i18n::t("添加组合按键").to_string()
                } else { binding_chip_text(binding) })
                .show_ui(ui, |ui| {
                    for action in Action::BUTTONS {
                        if action == binding.action { continue; }
                        let mut selected = binding.extra_actions.contains(&action);
                        if ui.checkbox(&mut selected, action.label()).changed() {
                            changed = true;
                            if selected { binding.extra_actions.push(action); }
                            else { binding.extra_actions.retain(|a| *a != action); }
                        }
                    }
                    if !binding.extra_actions.is_empty()
                        && ui.button(crate::i18n::t("清除组合按键")).clicked() {
                        binding.extra_actions.clear();
                        changed = true;
                    }
                });
        });
    });
    changed
}

/// Slow-stick controls belong to the individual Walk key in either Keys editing view.
fn walk_binding_editor(ui: &mut Ui, binding: &mut Binding, legacy_magnitude: f32) -> bool {
    if binding.action != Action::Walk { return false; }
    let mut settings = binding.walk_settings(legacy_magnitude);
    let mut changed = false;
    control_row(ui, false, crate::i18n::t("控制摇杆"), crate::i18n::t("慢走只影响选定的摇杆。"), |ui| {
        let items = [(crate::i18n::t("左摇杆").to_string(), None), (crate::i18n::t("右摇杆").to_string(), None)];
        let current = if settings.stick == Stick::Left { 0 } else { 1 };
        if let Some(i) = segmented(ui, "walk-stick", &items, current) {
            settings.stick = if i == 0 { Stick::Left } else { Stick::Right };
            changed = true;
        }
    });
    control_row(ui, false, crate::i18n::t("走路速度"),
        crate::i18n::t("慢走生效时的推杆幅度；40% 相当于轻推摇杆。"), |ui| {
        let mut percent = settings.magnitude * 100.0;
        if number_stepper(ui, &mut percent, 5.0, 1.0..=100.0, 0, " %") {
            settings.magnitude = percent / 100.0;
            changed = true;
        }
    });
    if changed { binding.walk = Some(settings); }
    changed
}

/// Right-hand panel of the drawn keyboard: "W：它应该做什么？"
fn layer_shortcut_editor(ui: &mut Ui, p: &Profile, li: usize, current: Option<&LayerShortcut>) -> Option<Option<LayerTarget>> {
    let mut target = current.map(|s| s.target.clone());
    let mut changed = false;
    ui.label(RichText::new(crate::i18n::t("切换图层")).font(bold(16.0)).color(INK));
    if let Some(name) = current.and_then(|s| s.from_layer.as_deref()) {
        hint(ui, &crate::i18n::format_bilingual!("旧配置仅在「{}」中生效；重新选择切换方式后对所有图层生效。",
            "Legacy shortcut in {} only. Selecting a switch mode applies it to every layer.", crate::i18n::layer_name(name)));
    } else {
        hint(ui, crate::i18n::t("独立快捷键，在所有图层中生效；每次按下切换一次。"));
    }
    control_row(ui, true, crate::i18n::t("切换方式"), "", |ui| {
        egui::ComboBox::from_id_salt("layer-switch-mode").width(205.0)
            .selected_text(match &target {
                None => crate::i18n::t("未设置"),
                Some(LayerTarget::Next) => crate::i18n::t("按顺序循环切换"),
                Some(LayerTarget::Target(_)) => crate::i18n::t("切换到指定图层"),
            }).show_ui(ui, |ui| {
                changed |= ui.selectable_value(&mut target, None, crate::i18n::t("未设置")).changed();
                changed |= ui.selectable_value(&mut target, Some(LayerTarget::Next), crate::i18n::t("按顺序循环切换")).changed();
                if ui.selectable_label(matches!(target, Some(LayerTarget::Target(_))), crate::i18n::t("切换到指定图层")).clicked()
                    && !matches!(target, Some(LayerTarget::Target(_))) {
                    target = Some(LayerTarget::Target(p.layers[(li + 1) % p.layers.len()].name.clone()));
                    changed = true;
                }
            });
    });
    if let Some(LayerTarget::Target(name)) = &mut target {
        control_row(ui, false, crate::i18n::t("目标图层"), "", |ui| {
            egui::ComboBox::from_id_salt("layer-switch-target").width(205.0)
                .selected_text(crate::i18n::layer_name(name)).show_ui(ui, |ui| {
                    for layer in &p.layers {
                        changed |= ui.selectable_value(name, layer.name.clone(), crate::i18n::layer_name(&layer.name)).changed();
                    }
                });
        });
    } else if target == Some(LayerTarget::Next) {
        hint(ui, crate::i18n::t("按上方图层的排列顺序切换，最后一层回到第一层。"));
    }
    if p.layers.len() < 2 { hint(ui, crate::i18n::t("点击图层栏右侧的 ＋ 添加更多图层。")); }
    changed.then_some(target)
}

fn key_panel(
    ui: &mut Ui,
    p: &Profile,
    li: usize,
    code: Option<&str>,
    search: &mut String,
) -> Option<PanelCmd> {
    let mut cmd = None;
    let Some(code) = code else {
        group(ui, |ui| {
            egui::Frame::new().inner_margin(Margin::same(18)).show(ui, |ui| {
                ui.label(RichText::new(crate::i18n::t("点按键")).font(display(22.0)).color(INK));
                ui.add_space(4.0);
                hint(ui, crate::i18n::t("点上面任意键或鼠标键，再选它在手柄上做什么。"));
                ui.add_space(6.0);
                hint(ui, crate::i18n::t("黑色的键属于 X流柄，虚线键不能使用。"));
            });
        });
        return None;
    };
    let layer = &p.layers[li];
    let binding = layer.bindings.iter().find(|b| b.input == code).cloned();
    let inherited = if binding.is_none() {
        crate::mapper::effective_bindings(p, li, code).into_iter().next()
    } else { None };
    let shortcut = p.layer_shortcut(li, code);
    let label = input_label(code);
    let combo_id = egui::Id::unique(("key-combo", &p.id, li, code));

    group(ui, |ui| {
        egui::Frame::new()
            .inner_margin(Margin {
                left: 18,
                right: 14,
                top: 16,
                bottom: 10,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(crate::i18n::format_bilingual!("{label}：它应该做什么？", "{label}: what should it do?"))
                            .font(display(20.0))
                            .color(INK),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        if small_link(ui, crate::i18n::t("关闭")).clicked() {
                            cmd = Some(PanelCmd::Close);
                        }
                    });
                });
                let now = if let Some(shortcut) = shortcut {
                    crate::i18n::format_bilingual!("当前：{}", "Now: {}", shortcut.target.label())
                } else { match (&binding, &inherited) {
                    (Some(b), _) => crate::i18n::format_bilingual!("当前：{} · {}", "Now: {} · {}", b.title(), binding_chip_text(b)),
                    (None, Some(b)) => {
                        let source = if layer.bindings.contains(b) { &layer.name } else { &p.layers[0].name };
                        crate::i18n::format_bilingual!("当前：{}（来自「{}」的 {}）", "Now: {} (from {}: {})",
                            b.title(), crate::i18n::layer_name(source), input_label(&b.input))
                    },
                    _ => crate::i18n::t("当前：空闲").to_string(),
                }
                };
                ui.label(RichText::new(now).font(body(15.0)).color(MUTED));
            });
        divider(ui);
        // 三大板块横向：手柄按钮 / 名称 / 触发方式
        ui.horizontal_top(|ui| {
            let total = ui.available_width();
            ui.vertical(|ui| {
                ui.set_width((total * 0.40).max(280.0));
                ui.label(RichText::new(crate::i18n::t("手柄按钮")).font(mono(12.0)).color(LABEL));
                text_field(
                    ui,
                    egui::TextEdit::singleline(search)
                        .hint_text(crate::i18n::t("搜索动作"))
                        .desired_width(f32::INFINITY)
                        .font(medium(14.0))
                        .margin(vec2(8.0, 6.0)),
                );
                let q = search.to_lowercase();
                // A fixed entry stays reachable even when the controller list is scrolled.
                let selected = binding.as_ref().or(inherited.as_ref())
                    .is_some_and(|b| !b.extra_actions.is_empty());
                if row(ui, true, crate::i18n::t("组合键"), "", RowOptions { clickable: true, selected, ..Default::default() },
                    |ui| { pad_chip(ui, "+"); }).clicked() {
                    let actions = binding.as_ref().or(inherited.as_ref()).map(|b|
                        b.actions().filter(|a| Action::BUTTONS.contains(a)).collect::<Vec<_>>()).unwrap_or_default();
                    ui.data_mut(|d| d.insert_temp(combo_id, actions));
                }
                if row(ui, false, crate::i18n::t("切换图层"), "", RowOptions {
                    clickable: true, selected: shortcut.is_some(), ..Default::default()
                }, |ui| { pad_chip(ui, ">>"); }).clicked() {
                    cmd = Some(PanelCmd::Switch(Some(LayerTarget::Next)));
                }
                divider(ui);
                egui::ScrollArea::vertical()
                    .id_salt("actions")
                    .max_height(300.0)
                    .min_scrolled_height(300.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let mut first = true;
                        for a in Action::ALL {
                            if a == Action::None {
                                continue;
                            }
                            let name = a.label();
                            if !q.is_empty()
                                && !name.to_lowercase().contains(&q)
                                && !chip_text(a).to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            let selected =
                                binding.as_ref().or(inherited.as_ref()).map(|b| b.action == a && b.extra_actions.is_empty()).unwrap_or(false);
                            let r = row(
                                ui,
                                first,
                                name,
                                "",
                                RowOptions {
                                    clickable: true,
                                    selected,
                                    ..Default::default()
                                },
                                |ui| {
                                    pad_chip(ui, &chip_text(a));
                                },
                            );
                            if r.clicked() {
                                cmd = Some(PanelCmd::Assign(a));
                            }
                            first = false;
                        }
                    });
            });
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.set_width((total * 0.55).max(320.0));
                if let Some(b) = binding.as_ref().or(inherited.as_ref()).filter(|b| b.action == Action::Walk) {
                    let mut draft = b.clone();
                    if walk_binding_editor(ui, &mut draft, p.walk_magnitude) {
                        cmd = Some(PanelCmd::Walk(draft.walk.unwrap()));
                    }
                }
                if shortcut.is_some() || binding.as_ref().or(inherited.as_ref()).is_none_or(|b| !b.does_something()) {
                    if let Some(target) = layer_shortcut_editor(ui, p, li, shortcut) {
                        cmd = Some(PanelCmd::Switch(target));
                    }
                }
                if let Some(b) = binding.as_ref().filter(|b| b.action != Action::None) {
                    let mut name = crate::i18n::binding_name(&b.label).into_owned();
                    control_row(ui, true, crate::i18n::t("名称"), crate::i18n::t("它在游戏里的作用。"), |ui| {
                        if text_field(
                            ui,
                            egui::TextEdit::singleline(&mut name)
                                .hint_text("e.g. Reload")
                                .desired_width(170.0)
                                .font(medium(15.0)),
                        )
                        .changed()
                        {
                            cmd = Some(PanelCmd::Name(name.clone()));
                        }
                    });
                    let mut combo = b.clone();
                    if combo_binding_editor(ui, &mut combo) {
                        cmd = Some(PanelCmd::Combo(combo.extra_actions));
                    }
                    let modes: Vec<BindMode> = BindMode::ALL.into_iter()
                        .filter(|m| b.supports_mode(*m)).collect();
                    let items: Vec<(String, Option<String>)> = modes.iter()
                        .map(|m| (m.label().to_string(), None)).collect();
                    control_row(ui, false, crate::i18n::t("触发方式"), mode_hint(b.mode), |ui| {
                        if modes.len() > 4 {
                            egui::ComboBox::from_id_salt("kp-analog-mode")
                                .width(190.0)
                                .selected_text(b.mode.label())
                                .show_ui(ui, |ui| {
                                    for m in &modes {
                                        if ui.selectable_label(*m == b.mode, m.label()).clicked() {
                                            cmd = Some(PanelCmd::Mode(*m));
                                        }
                                    }
                                });
                        } else {
                            let cur = modes.iter().position(|m| *m == b.mode).unwrap_or(0);
                            if let Some(i) = segmented(ui, "mode", &items, cur) {
                                cmd = Some(PanelCmd::Mode(modes[i]));
                            }
                        }
                    });
                } else if shortcut.is_some() {
                    // Layer settings above replace controller settings for this key.
                } else if inherited.is_some() {
                    hint(ui, &crate::i18n::format_bilingual!(
                        "这个键正在使用上方显示的绑定。从左边选择动作可单独覆盖这个键。",
                        "This key uses the binding shown above. Pick an action on the left to override this key."));
                } else {
                    hint(ui, crate::i18n::t("这个键现在是空的：从左边选一个手柄按钮给它。"));
                }
                if binding.is_some() || inherited.is_some() || shortcut.is_some() {
                    if row(
                        ui,
                        false,
                        crate::i18n::t("释放这个键"),
                        "",
                        RowOptions {
                            danger: true,
                            ..RowOptions::link()
                        },
                        |_| {},
                    )
                    .clicked()
                    {
                        cmd = Some(PanelCmd::Free);
                    }
                }
            });
        });
    });
    if let Some(actions) = combination_picker(ui, combo_id) {
        cmd = Some(PanelCmd::Combination(actions));
    }
    cmd
}

#[cfg(test)]
#[path = "app_profile_tests.rs"]
mod profile_regression;

#[cfg(test)]
mod tests {
    use super::*;

    fn input_session(mode: PlayMode) -> Session {
        let shared = Shared::new(Mapper::new(crate::profile::builtin_profiles().remove(0)));
        shared.set(Phase::Connected, "Test connection");
        shared.set_mapping_enabled(false);
        Session {
            playstation: false,
            native_input: None,
            paused: false, sens_panel: false, player_closed: false, shared,
            console: ConsoleInfo { server_id: "test".into(), name: "Test".into(),
                console_type: "XboxSeriesX".into(), power_state: "On".into(), out_of_home: false },
            mode, local_output: false, capture_card: false, captured: false, show_hud: true, texture: None, picture_tex: None,
            picture_target: [0; 2], video_size: [0; 2], mods: Default::default(),
            tip_since: None, legend: (None, Arc::new(ControlsLegend::default())), pic: PictureState::default(),
        }
    }

    fn input_frame(ctx: &egui::Context, s: &mut Session, owns_input: bool, events: Vec<egui::Event>) {
        let _ = crate::test_frame(&ctx, egui::RawInput { events, ..Default::default() }, |ui| {
            let out = session_input(s, ui.ctx(), owns_input);
            if out.capture { resume_mapping(s, ui.ctx()); }
        });
    }

    fn key_event(key: egui::Key, pressed: bool, repeat: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: Some(key), pressed, repeat, modifiers: Default::default() }
    }

    #[test]
    fn mapping_never_forces_fullscreen_from_button_and_f8() {
        for from_hotkey in [false, true] {
            for (mode, video_off, capture_card) in [
                (PlayMode::Tv, false, false), (PlayMode::Tv, true, true),
                (PlayMode::Pc, false, false), (PlayMode::Pc, true, false),
            ] {
                let ctx = egui::Context::default();
                let mut s = input_session(mode);
                s.capture_card = capture_card;
                s.shared.video_off.store(video_off, std::sync::atomic::Ordering::Relaxed);
                let input = egui::RawInput {
                    events: if from_hotkey { vec![key_event(KEY_RELEASE, true, false)] } else { vec![] },
                    ..Default::default()
                };
                let output = crate::test_frame(&ctx, input, |ui| {
                    if from_hotkey {
                        let result = session_input(&mut s, ui.ctx(), true);
                        if result.capture { resume_mapping(&mut s, ui.ctx()); }
                    } else {
                        resume_mapping(&mut s, ui.ctx());
                    }
                });
                assert!(s.captured && !s.paused && s.shared.mapping_enabled());
                assert!(!output.viewport_output.values().any(|v| v.commands.iter()
                    .any(|c| matches!(c, ViewportCommand::Fullscreen(true)))),
                    "Mapping must not force fullscreen (hotkey={from_hotkey}, video_off={video_off}, capture_card={capture_card})");
            }
        }
    }

    #[test]
    fn background_f8_keeps_all_direct_modes_hidden_and_tracks_mapping_state() {
        use crate::native_input::{NativeInput, Command};
        for (mode, video_off, capture_card) in [
            (PlayMode::Tv, false, false), (PlayMode::Tv, true, true),
            (PlayMode::Pc, false, false), (PlayMode::Pc, true, false),
        ] {
        let ctx = egui::Context::default();
        let mut s = input_session(mode);
        s.capture_card = capture_card;
        s.shared.video_off.store(video_off, std::sync::atomic::Ordering::Relaxed);
        for enabled in [true, false, true] {
            // The input worker applies background F8 before the GUI receives the command.
            s.shared.set_mapping_enabled(enabled);
            s.native_input = Some(NativeInput::test_commands(vec![Command::BridgeChanged]));
            let mut input = egui::RawInput::default();
            let viewport = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            viewport.minimized = Some(true);
            viewport.focused = Some(false);
            viewport.fullscreen = Some(false);
            let output = crate::test_frame(&ctx, input, |ui| {
                assert!(!session_input(&mut s, ui.ctx(), true).capture);
            });
            assert_eq!(s.captured, enabled);
            assert_eq!(s.paused, !enabled);
            assert_eq!(s.shared.mapping_enabled(), enabled);
            assert!(!output.viewport_output.values().any(|v| v.commands.iter().any(|c|
                matches!(c, ViewportCommand::Fullscreen(true) | ViewportCommand::Focus
                    | ViewportCommand::Minimized(false) | ViewportCommand::Visible(true)))),
                "background F8 must not restore, focus, or fullscreen the window");
        }
        }
    }

    #[test]
    fn native_route_consumes_hotkeys_once_and_never_dispatches_egui_bindings_twice() {
        use crate::native_input::{NativeInput,Command};
        let ctx=egui::Context::default(); let mut s=input_session(PlayMode::Pc);
        s.captured=true; s.shared.set_mapping_enabled(true);
        s.native_input=Some(NativeInput::test_commands(vec![Command::Hotkey(KEY_HUD)]));
        let hud=s.show_hud;
        input_frame(&ctx,&mut s,true,vec![key_event(KEY_HUD,true,false),key_event(egui::Key::W,true,false)]);
        assert_eq!(s.show_hud,!hud);
        assert!(!s.shared.mapper.lock().unwrap().is_held("W"));
        input_frame(&ctx,&mut s,false,vec![key_event(KEY_HUD,true,false)]);
        assert_eq!(s.show_hud,!hud,"the second viewport must not toggle the same native hotkey again");
        s.native_input=Some(NativeInput::test_commands(vec![Command::Hotkey(KEY_RELEASE)]));
        s.shared.set_mapping_enabled(false); // immediate F8 neutralization on input worker
        input_frame(&ctx,&mut s,true,vec![key_event(KEY_RELEASE,true,false)]);
        assert!(!s.captured && s.paused);
        s.native_input=Some(NativeInput::test_commands(vec![Command::Hotkey(KEY_RELEASE)]));
        input_frame(&ctx,&mut s,false,vec![]);
        assert!(s.captured && !s.paused);
        s.native_input=Some(NativeInput::test_commands(vec![Command::FocusLost]));
        s.shared.set_mapping_enabled(false);
        input_frame(&ctx,&mut s,true,vec![]);
        assert!(!s.captured && s.paused);
        s.native_input=Some(NativeInput::test_commands(vec![Command::Hotkey(KEY_RELEASE),Command::Hotkey(KEY_RELEASE)]));
        input_frame(&ctx,&mut s,true,vec![]);
        assert!(!s.captured && s.paused,"two queued presses must cancel instead of both resuming");
    }

    #[test]
    fn f8_resumes_and_suspends_from_either_window_without_repeating() {
        for owns_input in [false, true] {
            let ctx = egui::Context::default();
            let mut s = input_session(PlayMode::Pc);
            input_frame(&ctx, &mut s, owns_input, vec![key_event(KEY_RELEASE, true, false)]);
            assert!(s.captured && !s.paused);
            input_frame(&ctx, &mut s, owns_input, vec![key_event(KEY_RELEASE, true, true)]);
            assert!(s.captured, "OS key repeat must not toggle mapping");
            input_frame(&ctx, &mut s, owns_input, vec![key_event(KEY_RELEASE, false, false)]);
            input_frame(&ctx, &mut s, owns_input, vec![key_event(KEY_RELEASE, true, false)]);
            assert!(!s.captured && s.paused);
            assert_eq!(s.shared.frame(), PadFrame::default());
            input_frame(&ctx, &mut s, owns_input, vec![key_event(KEY_RELEASE, false, false)]);
            input_frame(&ctx, &mut s, owns_input, vec![key_event(KEY_RELEASE, true, false)]);
            assert!(s.captured && !s.paused, "second F8 must restore mapping");
        }
    }

    #[test]
    fn root_owns_input_for_tv_and_picture_off_but_never_duplicates_player_keys() {
        let ctx = egui::Context::default();
        let mut s = input_session(PlayMode::Tv);
        assert!(session_input_in_root(&s));
        s.mode = PlayMode::Pc;
        assert!(!session_input_in_root(&s));
        let mut p = s.shared.mapper.lock().unwrap().profile().clone();
        p.mouse.enabled = false;
        p.layers.truncate(1);
        p.layers[0].bindings = vec![Binding { input: "J".into(), action: Action::LeftThumb,
            extra_actions: vec![Action::RightThumb], walk: None, mode: BindMode::Hold,
            switch_layer: None, label: String::new() }];
        s.shared.mapper.lock().unwrap().set_profile(p);
        resume_mapping(&mut s, &ctx);
        input_frame(&ctx, &mut s, false, vec![key_event(egui::Key::J, true, false)]);
        assert_eq!(s.shared.frame(), PadFrame::default());
        input_frame(&ctx, &mut s, true, vec![key_event(egui::Key::J, true, false)]);
        let frame = s.shared.frame();
        assert!(frame.pressed(Action::LeftThumb) && frame.pressed(Action::RightThumb));
        input_frame(&ctx, &mut s, true, vec![egui::Event::WindowFocused(false)]);
        assert!(!s.captured && s.paused);
        assert_eq!(s.shared.frame(), PadFrame::default());
        s.shared.video_off.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(session_input_in_root(&s));
        input_frame(&ctx, &mut s, true, vec![key_event(KEY_RELEASE, true, false)]);
        input_frame(&ctx, &mut s, true, vec![key_event(egui::Key::J, true, false)]);
        assert!(s.shared.frame().pressed(Action::LeftThumb));
    }

    #[test]
    fn f8_cannot_capture_before_the_stream_is_connected() {
        let ctx = egui::Context::default();
        let mut s = input_session(PlayMode::Tv);
        s.shared.set(Phase::Connecting, "Connecting");
        input_frame(&ctx, &mut s, true, vec![key_event(KEY_RELEASE, true, false)]);
        assert!(!s.captured);
    }

    #[test]
    fn f7_rows_put_controller_buttons_before_inputs_and_separate_combinations() {
        let mut p = crate::profile::builtin_profiles().remove(0);
        p.layers.truncate(1);
        p.layers[0].bindings = vec![
            Binding { input: "Z".into(), action: Action::RightTrigger,
                extra_actions: vec![], walk: None, mode: BindMode::Hold, switch_layer: None, label: "Shoot".into() },
            Binding { input: "V".into(), action: Action::LeftThumb,
                extra_actions: vec![Action::RightThumb], walk: None, mode: BindMode::Hold, switch_layer: None, label: "Focus mode".into() },
        ];
        let rows = controls_legend_rows(&Mapper::new(p));
        assert_eq!(rows.basic, vec![("RT".into(), "Z".into()),
            (crate::i18n::t("右摇杆移动").into(), crate::i18n::t("鼠标").into())]);
        assert_eq!(rows.combinations, vec![("L3 + R3".into(), "V".into())]);
    }

    fn legend_binding(input: &str, action: Action) -> Binding {
        Binding { input: input.into(), action, extra_actions: vec![], walk: None, mode: BindMode::Hold,
            switch_layer: None, label: String::new() }
    }

    #[test]
    fn legend_sorts_by_controller_and_groups_directions_with_actual_inputs() {
        use Action::*;
        let mut p = crate::profile::builtin_profiles().remove(0);
        p.layers.truncate(1);
        p.layers[0].bindings = vec![
            legend_binding("D", LeftStickRight), legend_binding("Right", DPadRight),
            legend_binding("Z", Y), legend_binding("S", LeftStickDown),
            legend_binding("Down", DPadDown), legend_binding("J", A),
            legend_binding("A", LeftStickLeft), legend_binding("Up", DPadUp),
            legend_binding("K", A), legend_binding("W", LeftStickUp),
            legend_binding("Left", DPadLeft), legend_binding("F7", B),
        ];
        let rows = controls_legend_rows(&Mapper::new(p));
        assert_eq!(rows.basic, vec![
            ("A".into(), "J / K".into()), ("Y".into(), "Z".into()),
            (crate::i18n::t("十字键").into(), "↑ · ↓ · ← · →".into()),
            (crate::i18n::t("左摇杆移动").into(), "W · S · A · D".into()),
            (crate::i18n::t("右摇杆移动").into(), crate::i18n::t("鼠标").into()),
        ]);
        assert!(rows.combinations.is_empty());
    }

    #[test]
    fn grouped_legend_keeps_layer_overrides_masks_and_mouse_target() {
        use Action::*;
        let mut p = crate::profile::builtin_profiles().remove(0);
        p.layers.truncate(1);
        p.mouse.stick = crate::profile::Stick::Left;
        p.layers[0].bindings = vec![legend_binding("W", LeftStickUp), legend_binding("S", LeftStickDown),
            legend_binding("A", LeftStickLeft), legend_binding("D", LeftStickRight)];
        p.layers.push(crate::profile::Layer { name: "Custom".into(), bindings: vec![
            legend_binding("W", RightTrigger), legend_binding("S", None), legend_binding("I", LeftStickUp)] });
        let mut switch = legend_binding("F", None);
        switch.switch_layer = Some("Custom".into());
        p.layers[0].bindings.push(switch);
        let mut mapper = Mapper::new(p);
        mapper.press("F", 0.0);
        let rows = controls_legend_rows(&mapper);
        assert!(rows.basic.contains(&("RT".into(), "W".into())));
        assert!(rows.basic.contains(&(crate::i18n::t("左摇杆移动").into(),
            format!("{} / I · — · A · D", crate::i18n::t("鼠标")))));
        assert!(!rows.basic.iter().any(|(title, _)| title == crate::i18n::t("右摇杆移动")));
    }

    fn feed_modifier_fixture(ctx: &egui::Context, mapper: &mut Mapper, previous: &mut egui::Modifiers,
        current: egui::Modifiers, edges: Option<(u32, u32)>, captured: bool, now: f64) -> PadFrame {
        let _ = crate::test_frame(&ctx, egui::RawInput { events: vec![egui::Event::ModifiersChanged(current)], ..Default::default() }, |_ui| {
            feed_input_with_modifier_edges(ctx, mapper, captured, previous, now, edges);
        });
        mapper.tick(now)
    }

    fn walk_release_profile(mode: BindMode) -> Profile {
        let mut p = crate::profile::builtin_profiles().remove(0);
        p.mouse.enabled = false;
        let mut slow = legend_binding("LAlt", Action::Walk);
        slow.mode = mode;
        slow.walk = Some(WalkSettings { stick: Stick::Left, magnitude: 0.3 });
        // Match the user's explicit left Alt, legacy Alt fallback and disabled right Alt.
        p.layers = vec![Layer { name: "Base".into(), bindings: vec![
            legend_binding("W", Action::LeftStickUp), legend_binding("D", Action::LeftStickRight),
            legend_binding("Alt", Action::Walk), slow, legend_binding("RAlt", Action::None),
            legend_binding("LCtrl", Action::RightShoulder),
        ] }];
        p.layer_shortcuts.clear();
        p
    }

    fn snapshot_fixture(ctx: &egui::Context, mapper: &mut Mapper, mask: u32,
        events: Vec<egui::Event>, captured: bool, now: f64) {
        let mut previous = Default::default();
        let _ = crate::test_frame(&ctx, egui::RawInput { events, ..Default::default() }, |_ui| {
            feed_input_with_modifier_mask(ctx, mapper, captured, &mut previous, now, Some(mask));
        });
    }

    #[test]
    fn stream_walk_release_restores_held_movement_and_encoded_axes_without_keyup_event() {
        let ctx = egui::Context::default();
        let s = input_session(PlayMode::Pc);
        s.shared.mapper.lock().unwrap().set_profile(walk_release_profile(BindMode::Hold));
        s.shared.set_mapping_enabled(true);
        let feed = |mask, events| snapshot_fixture(&ctx, &mut s.shared.mapper.lock().unwrap(),
            mask, events, true, s.shared.now_ms());
        feed(0, vec![key_event(egui::Key::W, true, false)]);
        assert_eq!(s.shared.frame().ly, -1.0);
        feed(crate::keys::LALT, vec![]);
        assert_eq!(s.shared.frame().ly, -0.3);
        // No release edge or egui key-up is delivered. Even a stale generic Alt flag
        // cannot keep walking enabled when the physical key is now up.
        feed(0, vec![egui::Event::ModifiersChanged(egui::Modifiers { alt: true, ..Default::default() })]);
        let restored = s.shared.frame();
        assert_eq!(restored.ly, -1.0);
        assert!(s.shared.mapper.lock().unwrap().is_held("W"));
        let bytes = crate::packet::input_packet(1, &[], Some(&restored), s.shared.now_ms());
        assert_eq!(crate::packet::parse(&bytes).unwrap().3.unwrap().ly, 32767);
        feed(0, vec![key_event(egui::Key::D, true, false)]);
        let diagonal = s.shared.frame();
        assert!((diagonal.lx.hypot(diagonal.ly) - 1.0).abs() < 1e-5);
        feed(0, vec![key_event(egui::Key::W, false, false), key_event(egui::Key::D, false, false)]);
        assert_eq!(s.shared.frame(), PadFrame::default());
    }

    #[test]
    fn modifier_snapshots_are_local_to_each_mapper_and_release_walk_independently() {
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let mut mapper = Mapper::new(walk_release_profile(BindMode::Hold));
            mapper.press("W", 0.0);
            snapshot_fixture(&ctx, &mut mapper, crate::keys::LALT | crate::keys::LCTRL, vec![], true, 1.0);
            assert_eq!(mapper.tick(1.0).ly, -0.3);
            snapshot_fixture(&ctx, &mut mapper, crate::keys::LCTRL, vec![], true, 2.0);
            let frame = mapper.tick(2.0);
            assert_eq!(frame.ly, -1.0);
            assert!(frame.pressed(Action::RightShoulder));
            assert!(!mapper.is_held("Alt") && !mapper.is_held("LAlt"));
        }
    }

    #[test]
    fn physical_snapshot_reconciliation_preserves_toggle_and_capture_semantics() {
        let ctx = egui::Context::default();
        let mut mapper = Mapper::new(walk_release_profile(BindMode::Toggle));
        mapper.press("W", 0.0);
        snapshot_fixture(&ctx, &mut mapper, crate::keys::LALT, vec![], false, 1.0);
        assert_eq!(mapper.tick(1.0).ly, -1.0);
        for now in 2..6 {
            snapshot_fixture(&ctx, &mut mapper, crate::keys::LALT, vec![], true, now as f64);
            assert_eq!(mapper.tick(now as f64).ly, -0.3, "one physical hold must toggle only once");
        }
        snapshot_fixture(&ctx, &mut mapper, 0, vec![], true, 6.0);
        assert_eq!(mapper.tick(6.0).ly, -0.3, "an intentional toggle remains active on release");
        snapshot_fixture(&ctx, &mut mapper, crate::keys::LALT, vec![], true, 7.0);
        assert_eq!(mapper.tick(7.0).ly, -1.0);
        mapper.reset();
        snapshot_fixture(&ctx, &mut mapper, 0, vec![], true, 8.0);
        assert_eq!(mapper.tick(8.0), PadFrame::default());
    }

    #[test]
    fn physical_shift_and_ctrl_override_legacy_generics_without_double_dispatch() {
        for (generic, left, right, left_bit, right_bit, current) in [
            ("Shift", "LShift", "RShift", crate::keys::LSHIFT, crate::keys::RSHIFT, egui::Modifiers { shift: true, ..Default::default() }),
            ("Ctrl", "LCtrl", "RCtrl", crate::keys::LCTRL, crate::keys::RCTRL, egui::Modifiers { ctrl: true, ..Default::default() }),
            ("Alt", "LAlt", "RAlt", crate::keys::LALT, crate::keys::RALT, egui::Modifiers { alt: true, ..Default::default() }),
        ] {
            let mut p = crate::profile::builtin_profiles().remove(0);
            p.mouse.enabled = false;
            p.layers.truncate(1);
            let (legacy, custom_left, custom_right) = if generic == "Ctrl" {
                (Action::LeftThumb, Action::RightShoulder, Action::B)
            } else { (Action::A, Action::LeftThumb, Action::RightShoulder) };
            p.layers[0].bindings = vec![legend_binding(generic, legacy),
                legend_binding(left, custom_left), legend_binding(right, custom_right)];
            let mut mapper = Mapper::new(p);
            let ctx = egui::Context::default();
            let mut previous = egui::Modifiers::default();
            let frame = feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current, Some((left_bit, 0)), true, 0.0);
            assert!(frame.pressed(custom_left), "{left} did not trigger its custom binding");
            assert!(!frame.pressed(legacy) && !frame.pressed(custom_right), "generic binding leaked through {left}");
            // Press the other side while the generic OS modifier flag stays true.
            let frame = feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current, Some((right_bit, 0)), true, 10.0);
            assert!(frame.pressed(custom_left) && frame.pressed(custom_right));
            assert!(!frame.pressed(legacy));
            let frame = feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current, Some((0, left_bit)), true, 20.0);
            assert!(!frame.pressed(custom_left) && frame.pressed(custom_right));
            let frame = feed_modifier_fixture(&ctx, &mut mapper, &mut previous, Default::default(), Some((0, right_bit)), true, 30.0);
            assert_eq!(frame, PadFrame::default());
        }
    }

    #[test]
    fn native_modifier_fallback_and_explicit_none_follow_the_same_resolver_as_keys() {
        let mut p = crate::profile::builtin_profiles().remove(0);
        p.mouse.enabled = false; p.layers.truncate(1);
        p.layers[0].bindings = vec![legend_binding("Shift", Action::A), legend_binding("LShift", Action::None)];
        let ctx = egui::Context::default(); let mut mapper = Mapper::new(p);
        let mut previous = egui::Modifiers::default();
        let current = egui::Modifiers { shift: true, ..Default::default() };
        assert_eq!(feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current,
            Some((crate::keys::LSHIFT, 0)), true, 0.0), PadFrame::default());
        assert!(feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current,
            Some((crate::keys::RSHIFT, 0)), true, 10.0).pressed(Action::A));
        assert_eq!(feed_modifier_fixture(&ctx, &mut mapper, &mut previous, Default::default(),
            Some((0, crate::keys::LSHIFT | crate::keys::RSHIFT)), true, 20.0), PadFrame::default());
    }

    #[test]
    fn generic_modifier_backends_still_work_and_suspended_input_cannot_leak() {
        let mut p = crate::profile::builtin_profiles().remove(0);
        p.mouse.enabled = false; p.layers.truncate(1);
        p.layers[0].bindings = vec![legend_binding("Shift", Action::A), legend_binding("LShift", Action::LeftThumb)];
        let ctx = egui::Context::default(); let mut mapper = Mapper::new(p);
        let mut previous = egui::Modifiers::default();
        let current = egui::Modifiers { shift: true, ..Default::default() };
        assert!(feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current, None, true, 0.0).pressed(Action::A));
        assert_eq!(feed_modifier_fixture(&ctx, &mut mapper, &mut previous, Default::default(), None, true, 10.0), PadFrame::default());
        assert_eq!(feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current,
            Some((crate::keys::LSHIFT, 0)), false, 20.0), PadFrame::default());
        assert_eq!(feed_modifier_fixture(&ctx, &mut mapper, &mut previous, current,
            Some((0, 0)), true, 30.0), PadFrame::default());
    }

    #[test]
    fn binding_recorder_keeps_physical_modifier_sides() {
        for (bit, expected) in crate::keys::MODS {
            let ctx = egui::Context::default();
            let _ = crate::test_frame(&ctx, Default::default(), |_ui| {
                assert_eq!(next_input_with_modifier_mask(&ctx, Some(bit)), None);
            });
            let _ = crate::test_frame(&ctx, Default::default(), |_ui| {
                assert_eq!(next_input_with_modifier_mask(&ctx, Some(0)).as_deref(), Some(expected));
            });
        }
    }

    #[test]
    fn language_control_respects_scroll_content_and_guest_lock() {
        for width in [1304.0, 800.0, 560.0, 360.0] {
            for enabled in [true, false] {
                let ctx = egui::Context::default();
                crate::theme::install(&ctx);
                for offset in [0.0, 200.0] {
                    let input = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 500.0))),
                        ..Default::default()
                    };
                    let _ = crate::test_frame(&ctx, input, |ui| {
                        egui::CentralPanel::default().frame(page_frame()).show(ui, |ui| {
                            let output = egui::ScrollArea::vertical()
                                .auto_shrink([false, false]).vertical_scroll_offset(offset)
                                .show(ui, |ui| {
                                    let response = settings_header(ui, "GTA VI", enabled);
                                    ui.allocate_space(vec2(100.0, 1200.0));
                                    response
                                });
                            let response = &output.inner;
                            assert_eq!(response.enabled(), enabled);
                            assert!(response.rect.left() >= output.inner_rect.left());
                            assert!(response.rect.right() <= output.inner_rect.right() - 15.0,
                                "Language button overlaps the scrollbar at width {width}");
                            if offset > 0.0 {
                                assert!(response.rect.bottom() < output.inner_rect.top(),
                                    "Language controls must scroll with the page");
                            }
                        });
                    });
                }
            }
        }
    }

    #[test]
    fn unsigned_visitors_can_only_open_home_and_settings() {
        assert!(Page::Home.available_without_login());
        assert!(Page::More.available_without_login());
        for page in [Page::Consoles, Page::PressOnce, Page::Profiles, Page::Keys,
                     Page::Mouse, Page::Test, Page::Picture, Page::Setup] {
            assert!(!page.available_without_login(), "{page:?} must require login");
        }
    }

    #[test]
    fn page_transitions_go_the_way_you_navigate() {
        let page = View::Page;
        assert_eq!(transition_direction(page(Page::Home), page(Page::More)), 1.0);
        assert_eq!(transition_direction(page(Page::More), page(Page::Keys)), 1.0);
        assert_eq!(transition_direction(page(Page::Keys), page(Page::Test)), 1.0);
        assert_eq!(transition_direction(page(Page::Test), page(Page::Keys)), -1.0);
        assert_eq!(transition_direction(page(Page::Keys), page(Page::More)), -1.0);
        assert_eq!(transition_direction(page(Page::Consoles), page(Page::Home)), -1.0);
        // Same depth, or not between pages at all: a plain rise.
        assert_eq!(transition_direction(page(Page::Keys), page(Page::Mouse)), 0.0);
        assert_eq!(transition_direction(View::SignIn, page(Page::Home)), 0.0);
        assert_eq!(transition_direction(page(Page::Home), View::Session(0)), 0.0);
    }

    #[test]
    fn nav_animates_changes_but_not_the_first_view() {
        let ctx = egui::Context::default();
        let mut nav = Nav::new();
        let frame = |nav: &mut Nav, time: f64, view: View| {
            let mut out = (0.0, 0.0);
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            let _ = crate::test_frame(&ctx, input, |ui| out = nav.show(ui.ctx(), view));
            out
        };
        assert_eq!(frame(&mut nav, 0.0, View::Page(Page::Home)).0, 1.0, "no fade at launch");
        assert!(!nav.fresh);
        let (t, dir) = frame(&mut nav, 1.0, View::Page(Page::More));
        assert_eq!((t, dir), (0.0, 1.0), "a new page starts invisible, coming from the right");
        assert!(nav.fresh, "and scrolled to its top");
        let (mid, _) = frame(&mut nav, 1.0 + motion::SLOW as f64 / 2.0, View::Page(Page::More));
        assert!(mid > 0.5 && mid < 1.0, "eased: more than half way at half time, got {mid}");
        assert_eq!(frame(&mut nav, 2.0, View::Page(Page::More)).0, 1.0);
        assert_eq!(frame(&mut nav, 3.0, View::Page(Page::Home)), (0.0, -1.0));
    }

    #[test]
    fn toasts_stay_long_enough_to_read_and_ease_in_and_out() {
        assert_eq!(toast_secs("Signed in"), 5.0);
        assert!(toast_secs(&"x".repeat(120)) > 9.0);
        assert_eq!(toast_secs(&"x".repeat(2000)), 12.0);
        assert_eq!(toast_phase(0.0, 5.0), (0.0, 1.0));
        assert_eq!(toast_phase(1.0, 4.0), (1.0, 1.0));
        assert_eq!(toast_phase(5.0, 0.0), (1.0, 0.0));
        let (t_in, _) = toast_phase(motion::SLOW / 2.0, 4.0);
        assert!(t_in > 0.5 && t_in < 1.0);
    }

    #[test]
    fn cards_wrap_instead_of_overflowing() {
        assert_eq!(per_line(852.0, 260.0, 16.0), 3);
        assert_eq!(per_line(1232.0, 220.0, 16.0), 5);
        assert_eq!(per_line(100.0, 260.0, 16.0), 1, "never zero");
    }
}
