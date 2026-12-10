//! Offline, on-demand release guide in its own native WebView window.
use std::{num::NonZeroIsize, path::{Path, PathBuf}, sync::mpsc};
use raw_window_handle::{HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
use windows_sys::{core::w, Win32::{Foundation::*, System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*}};
use wry::{WebContext, WebView, WebViewBuilder, WebViewBuilderExtWindows};

const HTML: &str = include_str!("../assets/features/index.html");
const RELEASES: &str = include_str!("../assets/features/releases.json");

pub(crate) struct FeatureGuide {
    dir: PathBuf,
    window: Option<GuideWindow>,
    error: Option<String>,
}

impl FeatureGuide {
    pub(crate) fn new(dir: &Path) -> Self { Self { dir: dir.into(), window: None, error: None } }

    pub(crate) fn home_link(&mut self, ui: &egui::Ui) {
        egui::Area::new(egui::Id::unique("home-feature-guide"))
            .anchor(egui::Align2::LEFT_BOTTOM, [164.0, -46.0])
            .order(egui::Order::Foreground).show(ui.ctx(), |ui| {
                if ui.add(egui::Button::new(egui::RichText::new(
                    if crate::i18n::is_en() { "What's new" } else { "新功能引导" }).size(14.0))
                    .min_size(egui::vec2(132.0, 40.0)))
                    .on_hover_text("独立窗口查看本版新功能和历代更新介绍").clicked() {
                    if let Some(window) = &self.window { window.activate(); }
                    else { match GuideWindow::open(&self.dir, ui.ctx()) {
                        Ok(window) => { self.window = Some(window); self.error = None; }
                        Err(error) => self.error = Some(error),
                    } }
                }
            });
    }

    pub(crate) fn update(&mut self, ctx: &egui::Context) {
        let close = self.window.as_mut().is_some_and(|window| window.update());
        if close { self.close(); }
        if self.window.is_some() { ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
        if let Some(error) = self.error.clone() {
            egui::Window::new("新功能引导").collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label("无法打开引导窗口，请检查 Microsoft Edge WebView2 Runtime。");
                ui.collapsing("详细信息", |ui| { ui.label(error); });
                if ui.button("关闭").clicked() { self.error = None; }
            });
        }
    }

    pub(crate) fn close(&mut self) { self.window.take(); }
}

struct GuideWindow {
    hwnd: HWND,
    // Drop WebView before its browser environment and native parent.
    view: Option<WebView>,
    context: Option<WebContext>,
    messages: mpsc::Receiver<()>,
    size: (u32, u32),
}

struct Host(HWND);
impl HasWindowHandle for Host {
    fn window_handle(&self) -> Result<WindowHandle<'_>, raw_window_handle::HandleError> {
        let handle = Win32WindowHandle::new(NonZeroIsize::new(self.0 as isize)
            .ok_or(raw_window_handle::HandleError::Unavailable)?);
        // GuideWindow keeps the HWND alive until the WebView is destroyed.
        Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(handle)) })
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        // Let the owner destroy WebView2 before destroying this HWND.
        WM_CLOSE => { ShowWindow(hwnd, SW_HIDE); 0 }
        WM_GETMINMAXINFO => {
            let info = &mut *(lp as *mut MINMAXINFO);
            info.ptMinTrackSize = POINT { x: 560, y: 420 };
            0
        }
        _ => DefWindowProcW(hwnd, message, wp, lp),
    }
}

impl GuideWindow {
    fn open(dir: &Path, ctx: &egui::Context) -> Result<Self, String> { unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let class = WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: module,
            lpszClassName: w!("XStreamPadFeatureGuide"), hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            ..Default::default() };
        RegisterClassW(&class); // An existing class from a previously closed guide is reusable.
        let hwnd = CreateWindowExW(0, class.lpszClassName, w!("X流柄 · 新功能引导"),
            WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, 1040, 760,
            std::ptr::null_mut(), std::ptr::null_mut(), module, std::ptr::null());
        if hwnd.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
        let (tx, messages) = mpsc::channel();
        let mut window = Self { hwnd, view: None, context: None, messages, size: (0, 0) };
        let mut rect = RECT::default();
        GetClientRect(hwnd, &mut rect);
        window.size = (rect.right.max(1) as u32, rect.bottom.max(1) as u32);
        window.context = Some(WebContext::new(Some(dir.join("feature-guide-webview"))));
        let wake = ctx.clone();
        let view = WebViewBuilder::new_with_web_context(window.context.as_mut().unwrap())
            .with_custom_protocol("xsp-features".into(), |_, request| {
                let (body, content_type, status): (&[u8], _, _) = match request.uri().path() {
                    "/" => (HTML.as_bytes(), "text/html; charset=utf-8", 200),
                    "/releases.json" => (RELEASES.as_bytes(), "application/json; charset=utf-8", 200),
                    _ => (b"", "text/plain", 404),
                };
                wry::http::Response::builder().status(status)
                    .header("Content-Type", content_type)
                    .header("Content-Security-Policy", "default-src 'none'; connect-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'")
                    .body(std::borrow::Cow::Borrowed(body)).expect("static guide response")
            })
            .with_url("xsp-features://localhost/")
            .with_bounds(Self::bounds(window.size))
            .with_background_color((247, 244, 238, 255))
            .with_devtools(false).with_hotkeys_zoom(false)
            .with_browser_accelerator_keys(false).with_default_context_menus(false)
            .with_navigation_handler(|url| matches!(url.split('#').next().unwrap_or(&url),
                "xsp-features://localhost/" | "http://xsp-features.localhost/" | "about:blank"))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_ipc_handler(move |request| { if request.body() == "close" {
                let _ = tx.send(()); wake.request_repaint();
            } })
            .build_as_child(&Host(hwnd)).map_err(|error| error.to_string())?;
        window.view = Some(view);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        Ok(window)
    } }

    fn bounds((width, height): (u32, u32)) -> wry::Rect {
        wry::Rect { position: wry::dpi::PhysicalPosition::new(0, 0).into(),
            size: wry::dpi::PhysicalSize::new(width, height).into() }
    }

    fn activate(&self) { unsafe { ShowWindow(self.hwnd, SW_RESTORE); SetForegroundWindow(self.hwnd); } }

    fn update(&mut self) -> bool { unsafe {
        if self.messages.try_recv().is_ok() || IsWindow(self.hwnd) == 0 || IsWindowVisible(self.hwnd) == 0 { return true; }
        let mut rect = RECT::default();
        if IsIconic(self.hwnd) == 0 && GetClientRect(self.hwnd, &mut rect) != 0 {
            let size = (rect.right.max(1) as u32, rect.bottom.max(1) as u32);
            if size != self.size {
                if let Some(view) = &self.view { let _ = view.set_bounds(Self::bounds(size)); }
                self.size = size;
            }
        }
        false
    } }
}

impl Drop for GuideWindow {
    fn drop(&mut self) {
        self.view.take();
        self.context.take();
        unsafe { if IsWindow(self.hwnd) != 0 { DestroyWindow(self.hwnd); } }
    }
}
