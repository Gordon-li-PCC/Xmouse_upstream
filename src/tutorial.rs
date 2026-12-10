//! The supplied offline tutorial, hosted inside the main window only while it is open.
use std::{path::{Path, PathBuf}, sync::mpsc, time::Duration};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde::{Deserialize, Serialize};
use wry::{dpi::{PhysicalPosition, PhysicalSize}, Rect, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtWindows};

const HTML: &str = include_str!("../assets/tutorial/X流柄-Web互动教程.html");
const STATE_FILE: &str = "tutorial-state.json";
// Adapt only host actions; the original tutorial and all of its assets stay offline.
const HOST_SCRIPT: &str = r#"
(() => {
    const send = message => window.ipc.postMessage(message);
    const close = () => send('close');
    window.addEventListener('xflow:tutorial-close', close);
    window.close = close;
    document.addEventListener('click', event => {
        if (event.target.closest?.('#skip')) {
            event.preventDefault();
            event.stopImmediatePropagation();
            close();
        }
    }, true);
    document.addEventListener('DOMContentLoaded', () => {
        const skip = document.getElementById('skip');
        if (skip) skip.title = '跳过教程，返回软件';
        const edition = document.querySelector('.edition');
        if (edition) edition.textContent = '软件内置互动教程';
        if (window.XFlowTutorial) send('ready');
    }, { once: true });
})();
"#;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    shown: bool,
}

impl State {
    fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(STATE_FILE)).ok()
            .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default()
    }

    fn save_shown(dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join(STATE_FILE), b"{\"shown\":true}\n")
    }
}

pub(crate) struct Tutorial {
    dir: PathBuf,
    auto_pending: bool,
    requested: bool,
    active: bool,
    loaded: bool,
    error: Option<String>,
    view: Option<WebView>,
    context: Option<WebContext>,
    messages: Option<mpsc::Receiver<String>>,
    size: (u32, u32),
    loading_since: Option<std::time::Instant>,
    open_pending: bool,
}

impl Tutorial {
    pub(crate) fn new(dir: &Path) -> Self {
        Self {
            dir: dir.into(), auto_pending: !State::load(dir).shown,
            requested: false, active: false, loaded: false, error: None,
            view: None, context: None, messages: None, size: (0, 0), loading_since: None,
            open_pending: false,
        }
    }

    pub(crate) fn home_link(&mut self, ui: &egui::Ui) {
        let en = crate::i18n::is_en();
        egui::Area::new(egui::Id::unique("home-tutorial"))
            .anchor(egui::Align2::LEFT_BOTTOM, [20.0, -46.0])
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                if ui.add(egui::Button::new(egui::RichText::new(
                    if en { "User tutorial" } else { "使用教程" }).size(14.0))
                    .min_size(egui::vec2(132.0, 40.0)))
                    .on_hover_text(if en { "Reopen the interactive tutorial (Chinese)" }
                        else { "随时重新查看互动操作教程" }).clicked() {
                    self.requested = true;
                    ui.ctx().request_repaint();
                }
            });
    }

    fn mark_shown(&self) {
        if let Err(error) = State::save_shown(&self.dir) {
            log::warn!("Could not remember that the tutorial was shown: {error}");
        }
    }

    pub(crate) fn close(&mut self) {
        if let Some(view) = self.view.take() {
            let _ = view.set_visible(false);
            let _ = view.focus_parent();
            drop(view);
        }
        self.active = false;
        self.messages = None;
        self.loading_since = None;
        self.open_pending = false;
        // Release the browser environment as well as the view while the tutorial is closed.
        self.context.take();
    }

    /// Returns true while the tutorial owns the window and its keyboard input.
    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, frame: &eframe::Frame) -> bool {
        let messages: Vec<_> = self.messages.as_ref()
            .map(|rx| rx.try_iter().collect()).unwrap_or_default();
        for message in messages {
            match message.as_str() {
                "ready" => {
                    self.loaded = true;
                    self.mark_shown();
                    log::info!("Embedded tutorial ready");
                }
                "close" => {
                    self.close();
                    ui.ctx().request_repaint();
                    log::info!("Embedded tutorial closed");
                }
                _ => {}
            }
        }
        // Let eframe finish displaying its first native frame before WebView2 pumps messages.
        if self.open_pending {
            self.open_pending = false;
            log::debug!("Opening embedded tutorial");
            if let Err(error) = self.open(frame, ui.ctx()) {
                log::error!("Could not open embedded tutorial: {error}");
                self.error = Some(error);
            }
            log::debug!("Embedded tutorial creation returned");
        }
        if self.auto_pending || self.requested {
            self.auto_pending = false;
            self.requested = false;
            self.active = true;
            self.loaded = false;
            self.error = None;
            self.loading_since = Some(std::time::Instant::now());
            self.open_pending = true;
        }
        if !self.active { return false; }
        ui.painter().rect_filled(ui.max_rect(), 0.0, crate::theme::PAGE);

        if let Some(view) = self.view.as_ref() {
            if let Ok(size) = client_size(frame) {
                if size != self.size && size.0 > 0 && size.1 > 0 {
                    if let Err(error) = view.set_bounds(bounds(size)) {
                        log::warn!("Could not resize the tutorial: {error}");
                    }
                    self.size = size;
                }
            }
        }
        if !self.loaded && self.error.is_none()
            && self.loading_since.is_some_and(|start| start.elapsed() > Duration::from_secs(20)) {
            self.view.take();
            self.context.take();
            self.messages = None;
            self.error = Some("教程加载超时，请重试。".into());
        }
        let mut close = false;
        let mut retry = false;
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() * 0.35).max(20.0));
            ui.heading("使用教程");
            if let Some(error) = self.error.as_ref() {
                ui.label("暂时无法打开内置教程。");
                ui.label("请确认已安装 Microsoft Edge WebView2 Runtime，然后重试。");
                ui.collapsing("详细信息", |ui| { ui.label(error); });
                retry = ui.button("重试").clicked();
            } else {
                ui.spinner();
                ui.label("正在打开互动教程…");
            }
            close = ui.button("跳过教程，返回软件").clicked();
        });
        if retry { self.requested = true; }
        if close {
            self.mark_shown();
            self.close();
        }
        ui.ctx().request_repaint_after(Duration::from_millis(50));
        self.active
    }

    fn open(&mut self, frame: &eframe::Frame, ctx: &egui::Context) -> Result<(), String> {
        self.view.take();
        let size = client_size(frame)?;
        let (tx, rx) = mpsc::channel();
        let wake = ctx.clone();
        let context = self.context.get_or_insert_with(||
            WebContext::new(Some(self.dir.join("tutorial-webview"))));
        let view = WebViewBuilder::new_with_web_context(context)
            // Serve the embedded bytes directly: NavigateToString has a UTF-16 size limit.
            .with_custom_protocol("xsp-tutorial".into(), |_, request| {
                let found = request.uri().path() == "/";
                wry::http::Response::builder()
                    .status(if found { 200 } else { 404 })
                    .header("Content-Type", "text/html; charset=utf-8")
                    .header("Content-Security-Policy", "default-src 'none'; img-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; font-src data:")
                    .body(std::borrow::Cow::Borrowed(if found { HTML.as_bytes() } else { b"" }))
                    .expect("static tutorial response")
            })
            .with_url("xsp-tutorial://localhost/")
            .with_background_color((18, 18, 22, 255))
            .with_bounds(bounds(size))
            .with_focused(true)
            .with_devtools(false)
            .with_hotkeys_zoom(false)
            .with_default_context_menus(false)
            .with_browser_accelerator_keys(false)
            .with_navigation_handler(|url| {
                let page = url.split('#').next().unwrap_or(&url);
                matches!(page, "xsp-tutorial://localhost/" | "http://xsp-tutorial.localhost/" | "about:blank")
            })
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_initialization_script_for_main_only(HOST_SCRIPT, true)
            .with_ipc_handler(move |request| {
                if matches!(request.body().as_str(), "ready" | "close") {
                    let _ = tx.send(request.into_body());
                    wake.request_repaint();
                }
            })
            .build_as_child(frame);
        let view = match view {
            Ok(view) => view,
            Err(error) => {
                // Wry creates its native child before initializing WebView2. An initialization
                // failure must not leave an empty child covering the native Retry/Skip controls.
                remove_failed_child(frame);
                self.context.take();
                return Err(error.to_string());
            }
        };
        self.messages = Some(rx);
        self.size = size;
        self.view = Some(view);
        Ok(())
    }
}

fn remove_failed_child(frame: &eframe::Frame) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let Ok(handle) = frame.window_handle() else { return; };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else { return; };
    unsafe {
        let mut child = GetWindow(handle.hwnd.get() as _, GW_CHILD);
        while !child.is_null() {
            let next = GetWindow(child, GW_HWNDNEXT);
            let mut class = [0u16; 64];
            let len = GetClassNameW(child, class.as_mut_ptr(), class.len() as i32);
            if String::from_utf16_lossy(&class[..len.max(0) as usize]) == "WRY_WEBVIEW" {
                DestroyWindow(child);
            }
            child = next;
        }
    }
}

fn bounds((width, height): (u32, u32)) -> Rect {
    Rect { position: PhysicalPosition::new(0, 0).into(),
        size: PhysicalSize::new(width, height).into() }
}

fn client_size(frame: &eframe::Frame) -> Result<(u32, u32), String> {
    let handle = frame.window_handle().map_err(|error| error.to_string())?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return Err("The embedded tutorial requires a Windows window.".into());
    };
    let mut rect = windows_sys::Win32::Foundation::RECT::default();
    // The frame owns this HWND for the duration of the UI callback.
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect(
        handle.hwnd.get() as _, &mut rect) } == 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(((rect.right - rect.left).max(0) as u32, (rect.bottom - rect.top).max(0) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_launch_is_remembered_even_if_the_tutorial_is_skipped() {
        let dir = std::env::temp_dir().join(format!("xsp-tutorial-{}", uuid::Uuid::new_v4()));
        let tutorial = Tutorial::new(&dir);
        assert!(tutorial.auto_pending);
        tutorial.mark_shown();
        let mut reopened = Tutorial::new(&dir);
        assert!(!reopened.auto_pending);
        reopened.requested = true;
        reopened.close();
        assert!(!Tutorial::new(&dir).auto_pending);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empty_older_or_bom_prefixed_state_is_compatible() {
        let dir = std::env::temp_dir().join(format!("xsp-tutorial-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for content in ["{}", "invalid", "{\"shown\":false}"] {
            std::fs::write(dir.join(STATE_FILE), content).unwrap();
            assert!(Tutorial::new(&dir).auto_pending);
        }
        std::fs::write(dir.join(STATE_FILE), "\u{feff}{\"shown\":true}").unwrap();
        assert!(!Tutorial::new(&dir).auto_pending);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
