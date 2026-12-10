//! Session-lifetime Windows keyboard/button hooks and raw mouse motion.
//! Restores winit's registrations when the streaming session ends.
use std::{collections::VecDeque, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}};
use crate::stream::Shared;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command { Hotkey(egui::Key), FocusLost, BridgeChanged }

pub(crate) struct NativeInput {
    stop: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    commands: Arc<Mutex<VecDeque<Command>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(windows)]
    target: Option<(Arc<win::InputScope>, Arc<Shared>)>,
}
impl NativeInput {
    pub(crate) fn start(shared: Arc<Shared>, wake: Arc<dyn Fn() + Send + Sync>) -> Option<Self> {
        if std::env::var("XSTREAM_INPUT_BACKEND").is_ok_and(|v|v.eq_ignore_ascii_case("window")) {
            return None;
        }
        #[cfg(windows)]
        {
            let scope = Arc::new(win::InputScope::new(&shared));
            let stop = Arc::new(AtomicBool::new(false));
            let alive = Arc::new(AtomicBool::new(false));
            let commands = Arc::new(Mutex::new(VecDeque::new()));
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let (s, a, q) = (stop.clone(), alive.clone(), commands.clone());
            let worker_scope = scope.clone();
            let worker_shared = shared.clone();
            let thread = std::thread::Builder::new().name("xstream-raw-input".into()).spawn(move || {
                if let Err(e) = win::run(worker_shared, worker_scope, s, a.clone(), q.clone(), wake.clone(), tx) {
                    log::warn!("Independent input unavailable: {e}");
                }
                a.store(false, Ordering::Release);
            }).ok()?;
            let mut driver = Self { stop, alive, commands, thread: Some(thread), target:Some((scope,shared)) };
            if rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or(false) {
                Some(driver)
            } else { driver.shutdown(); None }
        }
        #[cfg(not(windows))]
        { let _ = (shared, wake); None }
    }
    pub(crate) fn active(&self) -> bool { self.alive.load(Ordering::Acquire) }
    pub(crate) fn drain(&self) -> Vec<Command> { self.commands.lock().unwrap().drain(..).collect() }
    /// Bind the actual foreground app after an explicit mapping request, without
    /// moving capture onto the XStreamPad control page or painting its red frame there.
    pub(crate) fn resume_foreground(&self) -> bool {
        #[cfg(windows)]
        if let Some((scope,shared)) = &self.target {
            if !self.active() { return false; }
            return scope.resume_foreground(shared);
        }
        false
    }
    /// Window activation is handled by the hook worker, outside low-level callbacks.
    pub(crate) fn resume_in_veyra(&self) -> bool {
        #[cfg(windows)]
        if let Some((scope, _)) = &self.target {
            if self.active() && win::veyra_window().is_some() { scope.request_veyra(); return true; }
        }
        false
    }
    pub(crate) fn cancel_resume(&self) {
        #[cfg(windows)]
        if let Some((scope, _)) = &self.target { scope.cancel_resume(); }
    }
    #[cfg(test)]
    pub(crate) fn test_commands(commands: Vec<Command>) -> Self {
        Self { stop: Arc::new(AtomicBool::new(false)), alive: Arc::new(AtomicBool::new(true)),
            commands: Arc::new(Mutex::new(commands.into())), thread:None,
            #[cfg(windows)] target:None }
    }
    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            #[cfg(windows)] win::join_worker(thread);
            #[cfg(not(windows))] { let _=thread.join(); }
        }
    }
}
impl Drop for NativeInput { fn drop(&mut self) { self.shutdown(); } }

pub(crate) fn veyra_window() -> Option<(u32, usize)> {
    #[cfg(windows)] { win::veyra_window() }
    #[cfg(not(windows))] { None }
}
pub(crate) fn foreground_is_ours() -> bool {
    #[cfg(windows)] { unsafe { win::foreground_pid() == std::process::id() } }
    #[cfg(not(windows))] { true }
}

/// Physical positions, matching egui's profile input codes regardless of keyboard layout.
fn keyboard_code(scan: u16, flags: u16, vk: u16) -> Option<&'static str> {
    let e0 = flags & 2 != 0;
    if vk == 255 || scan == 255 { return None; }
    if flags & 4 != 0 { return (vk == 0x13).then_some("Pause"); }
    if scan == 0 { return match vk { 0x13 => Some("Pause"), 0x2C => Some("PrintScreen"), _ => None }; }
    if e0 {
        return Some(match scan {
            0x1C => "Enter", 0x1D => "RCtrl", 0x35 => "Slash", 0x37 => "PrintScreen",
            0x38 => "RAlt", 0x47 => "Home", 0x48 => "Up", 0x49 => "PageUp",
            0x4B => "Left", 0x4D => "Right", 0x4F => "End", 0x50 => "Down",
            0x51 => "PageDown", 0x52 => "Insert", 0x53 => "Delete", 0x5B => "LWin", 0x5C => "RWin",
            _ => return None, // includes synthetic Shift in PrintScreen packets
        });
    }
    Some(match scan {
        0x01 => "Escape", 0x02 => "1", 0x03 => "2", 0x04 => "3", 0x05 => "4", 0x06 => "5",
        0x07 => "6", 0x08 => "7", 0x09 => "8", 0x0A => "9", 0x0B => "0", 0x0C => "Minus",
        0x0D => "Equals", 0x0E => "Backspace", 0x0F => "Tab", 0x10 => "Q", 0x11 => "W",
        0x12 => "E", 0x13 => "R", 0x14 => "T", 0x15 => "Y", 0x16 => "U", 0x17 => "I",
        0x18 => "O", 0x19 => "P", 0x1A => "OpenBracket", 0x1B => "CloseBracket", 0x1C => "Enter",
        0x1D => "LCtrl", 0x1E => "A", 0x1F => "S", 0x20 => "D", 0x21 => "F", 0x22 => "G",
        0x23 => "H", 0x24 => "J", 0x25 => "K", 0x26 => "L", 0x27 => "Semicolon",
        0x28 => "Quote", 0x29 => "Backtick", 0x2A => "LShift", 0x2B | 0x56 => "Backslash",
        0x2C => "Z", 0x2D => "X", 0x2E => "C", 0x2F => "V", 0x30 => "B", 0x31 => "N",
        0x32 => "M", 0x33 => "Comma", 0x34 => "Period", 0x35 => "Slash", 0x36 => "RShift",
        0x37 => return None, 0x38 => "LAlt", 0x39 => "Space", 0x3A => return None,
        0x3B => "F1", 0x3C => "F2", 0x3D => "F3", 0x3E => "F4", 0x3F => "F5", 0x40 => "F6",
        0x41 => "F7", 0x42 => "F8", 0x43 => "F9", 0x44 => "F10", 0x45 if vk == 0x13 => "Pause",
        // egui aliases the numpad with the main number/operators keys too.
        0x47 => "7", 0x48 => "8", 0x49 => "9", 0x4A => "Minus", 0x4B => "4", 0x4C => "5",
        0x4D => "6", 0x4E => "Plus", 0x4F => "1", 0x50 => "2", 0x51 => "3", 0x52 => "0",
        0x53 => "Period", 0x57 => "F11", 0x58 => "F12",
        _ => return None,
    })
}

fn hotkey(code: &str) -> Option<egui::Key> {
    Some(match code { "F6" => egui::Key::F6, "F7" => egui::Key::F7,
        "F8" => egui::Key::F8, "F11" => egui::Key::F11, _ => return None })
}

#[cfg(all(windows,test))]
#[path="native_input_background_test.rs"]
mod background_test;

#[cfg(test)]
const MOUSE_BUTTONS: [(u16, u16, &str); 5] = [
    (1,2,"Mouse0"), (4,8,"Mouse2"), (16,32,"Mouse1"), (64,128,"Mouse3"), (256,512,"Mouse4"),
];

#[cfg(windows)]
mod win {
    use super::*;
    use std::{collections::HashSet, mem::size_of, ptr::{null, null_mut}, sync::atomic::AtomicU32, time::Instant};
    use windows_sys::{core::w, Win32::{Foundation::*, Graphics::Gdi::ClientToScreen, System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{Input::{*, KeyboardAndMouse::{MapVirtualKeyW,MAPVK_VK_TO_VSC_EX}}, WindowsAndMessaging::*}}};

    pub(super) fn join_worker(thread: std::thread::JoinHandle<()>) { unsafe {
        // A Windows hook can be waiting for a synchronous message to the owner.
        // Service sent messages while joining, without removing queued UI events.
        while !thread.is_finished() {
            let mut msg=MSG::default();
            PeekMessageW(&mut msg,null_mut(),0,0,PM_NOREMOVE);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let _=thread.join();
    } }

    struct Registration { hwnd: HWND, original: Vec<RAWINPUTDEVICE> }
    impl Registration {
        unsafe fn new() -> Result<Self, String> {
            let mut n = 0;
            let size = size_of::<RAWINPUTDEVICE>() as u32;
            if GetRegisteredRawInputDevices(null_mut(), &mut n, size) == u32::MAX {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let mut original = vec![RAWINPUTDEVICE::default(); n as usize];
            if n > 0 && GetRegisteredRawInputDevices(original.as_mut_ptr(), &mut n, size) == u32::MAX {
                return Err(std::io::Error::last_os_error().to_string());
            }
            original.truncate(n as usize);
            original.retain(|d| d.usUsagePage == 1 && matches!(d.usUsage,2|6));
            let hwnd = CreateWindowExW(0, w!("STATIC"), w!("XStreamPad Input"), 0, 0,0,0,0,
                HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
            if hwnd.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
            let guard = Self { hwnd, original };
            // Every mode uses the independent keyboard/button hooks, including
            // direct sessions in the tray. Raw Input retains only mouse motion.
            let keyboard=RAWINPUTDEVICE {usUsagePage:1,usUsage:6,
                dwFlags:RIDEV_REMOVE,hwndTarget:null_mut()};
            if RegisterRawInputDevices(&keyboard,1,size)==0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            let usages: &[u16] = &[2];
            let devices: Vec<_> = usages.iter().map(|&us_usage| RAWINPUTDEVICE { usUsagePage:1, usUsage: us_usage,
                dwFlags: RIDEV_INPUTSINK, hwndTarget: hwnd }).collect();
            if RegisterRawInputDevices(devices.as_ptr(), devices.len() as u32, size) == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(guard)
        }
    }
    impl Drop for Registration {
        fn drop(&mut self) { unsafe {
            let remove = [2,6].map(|us_usage| RAWINPUTDEVICE { usUsagePage:1, usUsage: us_usage,
                dwFlags:RIDEV_REMOVE, hwndTarget:null_mut() });
            RegisterRawInputDevices(remove.as_ptr(),2,size_of::<RAWINPUTDEVICE>() as u32);
            // The owner may already have destroyed a viewport during app shutdown.
            self.original.retain(|d|d.hwndTarget.is_null() || IsWindow(d.hwndTarget)!=0);
            if !self.original.is_empty() && RegisterRawInputDevices(self.original.as_ptr(),
                self.original.len() as u32,size_of::<RAWINPUTDEVICE>() as u32) == 0 {
                log::error!("Could not restore window input registrations: {}",std::io::Error::last_os_error());
            }
            DestroyWindow(self.hwnd);
        }}
    }
    pub(super) unsafe fn foreground_pid() -> u32 {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        pid
    }
    pub(super) struct InputScope {
        own: u32,
        external: u32,
        background: AtomicU32,
        transition: Mutex<()>,
        auto_resume: Mutex<AutoResume>,
    }
    #[derive(Clone, Copy, Default)]
    struct AutoResume { serial: u64, origin: Option<u32> }
    impl InputScope {
        pub(super) fn new(shared: &Shared) -> Self {
            Self { own: std::process::id(), external: shared.external_input_pid.load(Ordering::Acquire),
                background: AtomicU32::new(0), transition:Mutex::new(()), auto_resume:Mutex::new(AutoResume::default()) }
        }
        fn contains(&self, foreground: u32) -> bool {
            if foreground==0 { return false; }
            if self.external!=0 { return foreground==self.external; }
            let target=self.background.load(Ordering::Acquire);
            if target!=0 { foreground==target } else { foreground==self.own }
        }
        fn can_bind_background(&self, foreground: u32) -> bool {
            // F8 explicitly selects the foreground application. The owner may
            // remain visible behind it, be minimized, or be hidden in the tray.
            self.external==0 && foreground!=0 && foreground!=self.own
        }
        unsafe fn foreground(&self) -> bool { self.contains(foreground_pid()) }
        fn reset(&self) { self.background.store(0,Ordering::Release); }
        // Callers holding transition always take auto_resume second. Never call
        // window APIs while holding either lock: activation can dispatch hooks.
        fn request_veyra_locked(&self, origin: u32) {
            let mut request = self.auto_resume.lock().unwrap();
            request.serial = request.serial.wrapping_add(1);
            request.origin = Some(origin);
        }
        pub(super) fn request_veyra(&self) {
            let _guard = self.transition.lock().unwrap();
            self.request_veyra_locked(unsafe { foreground_pid() });
        }
        fn cancel_resume_locked(&self) {
            let mut request = self.auto_resume.lock().unwrap();
            request.serial = request.serial.wrapping_add(1);
            request.origin = None;
        }
        pub(super) fn cancel_resume(&self) {
            let _guard = self.transition.lock().unwrap();
            self.cancel_resume_locked();
        }
        fn auto_veyra_f8(&self, shared: &Shared, origin: u32, q: &Mutex<VecDeque<Command>>, wake: &dyn Fn()) -> bool {
            let pending=self.auto_resume.lock().unwrap().origin.is_some();
            if shared.status().phase!=crate::stream::Phase::Connected
                || (!shared.auto_focus_veyra.load(Ordering::Acquire) && !pending) { return false; }
            if pending || shared.mapping_enabled() {
                self.cancel_resume_locked();
                self.reset();
                crate::desktop_cn::bridge_state(shared,false);
                queue(q,Command::BridgeChanged,wake);
            } else {
                self.request_veyra_locked(origin);
            }
            true
        }
        pub(super) fn resume_foreground(&self, shared: &Shared) -> bool {
            let _guard = self.transition.lock().unwrap();
            let pid = unsafe { foreground_pid() };
            if pid == 0 || (self.external != 0 && self.external != pid) { return false; }
            self.background.store(if pid != self.own && self.external == 0 {pid}else{0},Ordering::Release);
            shared.set_mapping_enabled(true);
            true
        }
    }

    #[cfg(test)]
    mod scope_tests {
        use super::*;
        fn scope(external: u32) -> InputScope {
            InputScope { own: 10, external, background: AtomicU32::new(0), transition:Mutex::new(()),
                auto_resume:Mutex::new(AutoResume::default()) }
        }
        #[test]
        fn direct_background_requires_external_foreground_and_explicit_f8_target() {
            let s=scope(0);
            assert!(s.contains(10));
            assert!(!s.contains(20),"covering or minimizing the owner alone must not capture another app");
            assert!(s.can_bind_background(20),"F8 must work with a visible but unfocused owner");
            assert!(!s.can_bind_background(0));
            assert!(!s.can_bind_background(10));
            s.background.store(20,Ordering::Release);
            assert!(s.contains(20),"owner visibility must not cancel the selected foreground target");
            assert!(!s.contains(30),"changing target must suspend mapping");
            assert!(!s.contains(10),"switching back to the owner leaves the selected target");
            assert!(!s.contains(0));
            s.reset();
            assert!(!s.contains(20));
            assert!(s.contains(10));
        }
        #[test]
        fn veyra_scope_stays_bound_to_veyra_in_foreground_and_tray() {
            let s=scope(20);
            assert!(s.contains(20));
            assert!(!s.contains(10));
            assert!(!s.contains(30));
            assert!(!s.can_bind_background(30));
        }
        fn connected() -> Arc<Shared> {
            let shared=Shared::new(crate::mapper::Mapper::new(crate::profile::builtin_profiles().remove(0)));
            shared.set(crate::stream::Phase::Connected,"focus regression");
            shared.set_mapping_enabled(false);
            shared.auto_focus_veyra.store(true,Ordering::Release);
            shared
        }
        #[test]
        fn auto_veyra_f8_defers_capture_and_cancels_from_own_and_background_windows() {
            for (external,origin) in [(0,10),(0,20),(20,10),(20,20),(20,30)] {
                let scope=scope(external);
                let shared=connected();
                let q=Mutex::new(VecDeque::new());
                assert!(scope.auto_veyra_f8(&shared,origin,&q,&||{}));
                let pending=*scope.auto_resume.lock().unwrap();
                assert_eq!(pending.origin,Some(origin));
                assert!(!shared.mapping_enabled(),"capture must wait for actual foreground activation");
                assert_eq!(scope.background.load(Ordering::Acquire),0);
                assert!(q.lock().unwrap().is_empty(),"the GUI must not capture its viewport during activation");
                assert!(scope.auto_veyra_f8(&shared,origin,&q,&||{}));
                assert!(scope.auto_resume.lock().unwrap().origin.is_none());
                assert!(!complete_auto_resume(&scope,&shared,pending,Ok(origin),&q,&||{}),
                    "a cancelled activation cannot enable mapping later");
                assert!(!shared.mapping_enabled());
                shared.set_mapping_enabled(true);
                assert!(scope.auto_veyra_f8(&shared,origin,&q,&||{}));
                assert!(!shared.mapping_enabled(),"F8 must still suspend immediately");
            }
        }
        #[test]
        fn auto_veyra_f8_respects_switch_and_connection_state() {
            let scope=scope(0);
            let shared=connected();
            let q=Mutex::new(VecDeque::new());
            shared.auto_focus_veyra.store(false,Ordering::Release);
            assert!(!scope.auto_veyra_f8(&shared,20,&q,&||{}));
            shared.auto_focus_veyra.store(true,Ordering::Release);
            shared.set(crate::stream::Phase::Starting,"connecting");
            assert!(!scope.auto_veyra_f8(&shared,20,&q,&||{}));
            assert!(scope.auto_resume.lock().unwrap().origin.is_none());
        }
        #[test]
        fn failed_activation_stays_suspended_and_old_requests_cannot_overwrite_new_ones() {
            let scope=scope(0);
            let shared=connected();
            let q=Mutex::new(VecDeque::new());
            scope.request_veyra_locked(10);
            let old=*scope.auto_resume.lock().unwrap();
            scope.request_veyra_locked(20);
            let current=*scope.auto_resume.lock().unwrap();
            assert!(!complete_auto_resume(&scope,&shared,old,Err(2),&q,&||{}));
            assert_eq!(scope.auto_resume.lock().unwrap().origin,Some(20));
            assert_eq!(shared.veyra_focus_error.load(Ordering::Acquire),0);
            assert!(complete_auto_resume(&scope,&shared,current,Err(2),&q,&||{}));
            assert!(!shared.mapping_enabled());
            assert_eq!(scope.background.load(Ordering::Acquire),0);
            assert_eq!(shared.veyra_focus_error.load(Ordering::Acquire),2);
            assert_eq!(*q.lock().unwrap(),VecDeque::from([Command::BridgeChanged]));
        }
        #[test]
        fn minimized_zero_sized_veyra_main_window_is_valid_but_helper_windows_are_not() { unsafe {
            // Hidden disposable windows exercise the same Win32 classification
            // without activating Veyra or interrupting a user's stream.
            struct Windows { windows: Vec<HWND>, classes: Vec<*const u16> }
            impl Drop for Windows { fn drop(&mut self) { unsafe {
                for &hwnd in &self.windows { DestroyWindow(hwnd); }
                for &class in &self.classes { UnregisterClassW(class,GetModuleHandleW(null())); }
            } } }
            let previous=GetForegroundWindow();
            let mut guard=Windows {windows:vec![],classes:vec![]};
            for class in [w!("QtXSPRegressionQWindowIcon"),w!("QtXSPRegressionScreenChangeObserverWindow")] {
                let wc=WNDCLASSW {lpfnWndProc:Some(DefWindowProcW),hInstance:GetModuleHandleW(null()),
                    lpszClassName:class,..Default::default()};
                assert_ne!(RegisterClassW(&wc),0);
                guard.classes.push(class);
            }
            let mut create=|class,title,style,ex_style,width,height,owner| {
                let hwnd=CreateWindowExW(ex_style,class,title,style,0,0,width,height,owner,null_mut(),GetModuleHandleW(null()),null());
                assert!(!hwnd.is_null());guard.windows.push(hwnd);hwnd
            };
            let main=create(w!("QtXSPRegressionQWindowIcon"),w!("Veyra 2.2.5"),WS_POPUP|WS_MINIMIZE,0,0,0,null_mut());
            assert_ne!(IsIconic(main),0);
            assert_eq!(veyra_window_score(main),Some((true,0)));
            let observer=create(w!("QtXSPRegressionScreenChangeObserverWindow"),w!("Veyra observer"),WS_POPUP,0,2800,1500,null_mut());
            assert!(veyra_window_score(observer).is_none());
            let video=create(w!("QtXSPRegressionQWindowIcon"),w!("ActiveMovie Window"),WS_POPUP,0,300,200,null_mut());
            assert!(veyra_window_score(video).is_none());
            let tool=create(w!("QtXSPRegressionQWindowIcon"),w!("Veyra helper"),WS_POPUP,WS_EX_TOOLWINDOW,300,200,null_mut());
            assert!(veyra_window_score(tool).is_none());
            let owned=create(w!("QtXSPRegressionQWindowIcon"),w!("Veyra dialog"),WS_POPUP,0,300,200,main);
            assert!(veyra_window_score(owned).is_none());
            assert_eq!(GetForegroundWindow(),previous,"the regression must not take focus");
        } }
        #[test]
        #[ignore="briefly activates a disposable window; no input injection or console connection"]
        fn veyra_activation_restores_minimized_window_from_worker_and_preserves_maximized_state() { unsafe {
            struct Window { hwnd: HWND, previous: HWND }
            impl Drop for Window { fn drop(&mut self) { unsafe {
                DestroyWindow(self.hwnd);
                if !self.previous.is_null() {SetForegroundWindow(self.previous);}
            } } }
            let guard=Window {previous:GetForegroundWindow(),hwnd:CreateWindowExW(0,w!("STATIC"),
                w!("XSP isolated Veyra activation check"),WS_OVERLAPPEDWINDOW|WS_MINIMIZE,
                80,80,480,240,null_mut(),null_mut(),GetModuleHandleW(null()),null())};
            assert!(!guard.hwnd.is_null());
            assert_ne!(IsIconic(guard.hwnd),0);
            let run=|| {
                let origin=foreground_pid();
                let hwnd=guard.hwnd as usize;
                let thread=std::thread::spawn(move|| {
                    let at=Instant::now();
                    let mut job=FocusJob {request:AutoResume {serial:1,origin:Some(origin)},pid:std::process::id(),
                        hwnd:hwnd as HWND,deadline:at+std::time::Duration::from_millis(1200),next_attempt:at};
                    loop {
                        if let Some(result)=job.poll() {return result;}
                        std::thread::sleep(std::time::Duration::from_millis(4));
                    }
                });
                while !thread.is_finished() {
                    let mut msg=MSG::default();
                    while PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)!=0 {TranslateMessage(&msg);DispatchMessageW(&msg);}
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                assert_eq!(thread.join().unwrap(),Ok(std::process::id()));
                assert_eq!(GetForegroundWindow(),guard.hwnd);
            };
            run();
            assert_eq!(IsIconic(guard.hwnd),0);
            assert_ne!(IsWindowVisible(guard.hwnd),0);
            ShowWindow(guard.hwnd,SW_MAXIMIZE);
            assert_ne!(IsZoomed(guard.hwnd),0);
            run();
            assert_ne!(IsZoomed(guard.hwnd),0,"activation must not restore an already maximized window");
        } }
    }
    /// Ignore video filter/observer/IME windows even when the real Qt window is
    /// minimized or hidden. A minimized Veyra can legitimately have a 0x0 client.
    unsafe fn veyra_window_score(hwnd: HWND) -> Option<(bool, u64)> {
        if !GetWindow(hwnd,GW_OWNER).is_null() || GetWindowLongPtrW(hwnd,GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0 {
            return None;
        }
        let mut title=[0u16;256];
        let n=GetWindowTextW(hwnd,title.as_mut_ptr(),title.len() as i32);
        let title=String::from_utf16_lossy(&title[..n.max(0) as usize]).to_ascii_lowercase();
        if !title.starts_with("veyra") { return None; }
        let mut class=[0u16;128];
        let n=GetClassNameW(hwnd,class.as_mut_ptr(),class.len() as i32);
        let class=String::from_utf16_lossy(&class[..n.max(0) as usize]);
        let main=class.starts_with("Qt") && class.ends_with("QWindowIcon");
        let mut rect=RECT::default(); GetClientRect(hwnd,&mut rect);
        let area=(rect.right-rect.left).max(0) as u64 * (rect.bottom-rect.top).max(0) as u64;
        (main || (IsWindowVisible(hwnd)!=0 && area>0)).then_some((main,area))
    }
    pub(super) fn veyra_window() -> Option<(u32,usize)> { veyra_window_for(None) }
    fn veyra_window_for(wanted: Option<u32>) -> Option<(u32,usize)> { unsafe {
        unsafe extern "system" fn each(hwnd: HWND, param: LPARAM) -> windows_sys::core::BOOL {
            let Some(score)=veyra_window_score(hwnd) else { return 1; };
            let (wanted,best) = &mut *(param as *mut (Option<u32>,Option<(u32,usize,(bool,u64))>));
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if wanted.is_some_and(|wanted|wanted!=pid) {return 1;}
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid);
            if process.is_null() { return 1; }
            let mut path = [0u16; 32768]; let mut len = path.len() as u32;
            let ok = QueryFullProcessImageNameW(process,0,path.as_mut_ptr(),&mut len);
            CloseHandle(process);
            if ok == 0 { return 1; }
            let path = String::from_utf16_lossy(&path[..len as usize]);
            let name = path.rsplit(['\\','/']).next().unwrap_or("");
            if !name.eq_ignore_ascii_case("veyra_qml_ui.exe") && !name.eq_ignore_ascii_case("Veyra.exe") { return 1; }
            if best.is_none_or(|(_,_,old)| score > old) { *best = Some((pid,hwnd as usize,score)); }
            1
        }
        let wanted=wanted.or_else(||std::env::var_os("XSTREAM_DEMO").and_then(|_|std::env::var("XSTREAM_DEMO_TARGET_PID").ok()).and_then(|p|p.parse::<u32>().ok()));
        let mut search: (Option<u32>,Option<(u32,usize,(bool,u64))>) = (wanted,None);
        EnumWindows(Some(each), &mut search as *mut _ as isize);
        search.1.map(|(pid,hwnd,_)|(pid,hwnd))
    }}
    struct FocusJob {
        request: AutoResume, pid: u32, hwnd: HWND,
        deadline: Instant, next_attempt: Instant,
    }
    impl FocusJob {
        unsafe fn poll(&mut self) -> Option<Result<u32,u32>> {
            let mut pid=0;
            if IsWindow(self.hwnd)==0 { return Some(Err(1)); }
            GetWindowThreadProcessId(self.hwnd,&mut pid);
            if pid!=self.pid { return Some(Err(1)); }
            let foreground=foreground_pid();
            // A user switching applications during restoration cancels capture.
            if foreground!=0 && Some(foreground)!=self.request.origin && foreground!=self.pid {
                return Some(Err(0));
            }
            let now=Instant::now();
            let mut rect=RECT::default(); GetClientRect(self.hwnd,&mut rect);
            let ready=IsWindowVisible(self.hwnd)!=0 && IsIconic(self.hwnd)==0
                && rect.right>rect.left && rect.bottom>rect.top;
            if foreground==self.pid && ready { return Some(Ok(self.pid)); }
            if now>=self.deadline { return Some(Err(2)); }
            if now<self.next_attempt { return None; }
            self.next_attempt=now+std::time::Duration::from_millis(80);
            if IsIconic(self.hwnd)!=0 { ShowWindowAsync(self.hwnd,SW_RESTORE); }
            else if IsWindowVisible(self.hwnd)==0 { ShowWindowAsync(self.hwnd,SW_SHOW); }
            else if ready {
                SetForegroundWindow(self.hwnd);
                if foreground_pid()!=self.pid {
                    // Keyboard F8 can originate outside our UI. Temporarily join
                    // its input queue for activation; never leave queues attached.
                    let me=GetCurrentThreadId();
                    let fg=GetWindowThreadProcessId(GetForegroundWindow(),null_mut());
                    if fg!=0 && fg!=me && AttachThreadInput(me,fg,1)!=0 {
                        SetForegroundWindow(self.hwnd);
                        AttachThreadInput(me,fg,0);
                    }
                }
            }
            None
        }
    }

    // Keep the low-level hook pump separate from the Raw Input window. Each
    // thread must be able to service synchronous Windows callbacks independently.
    struct BridgeWorker { stop: Arc<AtomicBool>, thread: Option<std::thread::JoinHandle<()>> }
    impl BridgeWorker {
        fn new(shared: Arc<Shared>, scope: Arc<InputScope>, q: Arc<Mutex<VecDeque<Command>>>, wake: Arc<dyn Fn()+Send+Sync>) -> Result<Self,String> {
            let stop=Arc::new(AtomicBool::new(false)); let thread_stop=stop.clone();
            let (tx,rx)=std::sync::mpsc::sync_channel(1);
            let thread=std::thread::Builder::new().name("xstream-input-hooks".into()).spawn(move || unsafe {
                let mut hooks=match BridgeHooks::new(shared.clone(),scope.clone(),q.clone(),wake.clone()) {
                    Ok(hooks)=>hooks,
                    Err(error)=>{let _=tx.send(Err(error));return;}
                };
                let _=tx.send(Ok(()));
                while !thread_stop.load(Ordering::Acquire) && !shared.stopped() {
                    hooks.update_auto_focus(&shared,&scope,&q,&*wake);
                    // Focus checks and F8 transitions share the hook thread, so a
                    // delayed UI frame cannot cancel a newly selected background target.
                    {
                        let _guard = scope.transition.lock().unwrap();
                        if !shared.mapping_enabled() { scope.reset(); }
                        if !scope.foreground() && shared.mapping_enabled() {
                            crate::desktop_cn::bridge_state(&shared,false);
                            scope.reset();
                            queue(&q,Command::BridgeChanged,&*wake);
                        }
                    }
                    let active = scope.foreground() && shared.mapping_enabled();
                    hooks.update_clip(active);
                    hooks.update_cursor(active && shared.hide_cursor.load(Ordering::Acquire));
                    let mut msg=MSG::default();
                    for _ in 0..256 {
                        if PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)==0 {break;}
                        TranslateMessage(&msg); DispatchMessageW(&msg);
                    }
                    if scope.external==0 && scope.foreground() && shared.mapping_enabled() {
                        // Hook-consumed modifiers are absent from GetAsyncKeyState.
                        // Reconcile from physical hook edges, including keys held at F8.
                        let mask=BRIDGE.with(|slot|slot.borrow().as_ref().map_or(0,|state|
                            crate::keys::MODS.iter().filter(|(_,key)|state.held.contains(key))
                                .fold(0,|mask,(bit,_)|mask|bit)));
                        shared.native_reconcile_modifiers(mask);
                    }
                    MsgWaitForMultipleObjectsEx(0,null(),4,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
                }
            }).map_err(|e|e.to_string())?;
            let worker=Self {stop,thread:Some(thread)};
            rx.recv_timeout(std::time::Duration::from_secs(2))
                .map_err(|_|"Controller input hooks did not initialize".to_string())??;
            Ok(worker)
        }
    }
    impl Drop for BridgeWorker { fn drop(&mut self) {
        self.stop.store(true,Ordering::Release);
        if let Some(thread)=self.thread.take() {join_worker(thread);}
    } }

    struct BridgeHooks {
        keyboard: HHOOK, mouse: HHOOK, clipped: bool,
        cursor: Option<crate::native_cursor::CursorVisibility>, cursor_failed: bool,
        focus_job: Option<FocusJob>,
    }
    struct HookState {
        shared: Arc<Shared>, q: Arc<Mutex<VecDeque<Command>>>, wake: Arc<dyn Fn()+Send+Sync>,
        scope: Arc<InputScope>,
        held: HashSet<&'static str>, swallowed: HashSet<u32>, wheel: i32,
    }
    thread_local! { static BRIDGE: std::cell::RefCell<Option<HookState>> = const { std::cell::RefCell::new(None) }; }
    impl BridgeHooks {
        unsafe fn new(shared: Arc<Shared>, scope: Arc<InputScope>, q: Arc<Mutex<VecDeque<Command>>>, wake: Arc<dyn Fn()+Send+Sync>) -> Result<Self,String> {
            BRIDGE.with(|slot| *slot.borrow_mut()=Some(HookState { shared,scope,q,wake,held:HashSet::new(),swallowed:HashSet::new(),wheel:0 }));
            let module=GetModuleHandleW(null());
            let keyboard=SetWindowsHookExW(WH_KEYBOARD_LL,Some(bridge_keyboard),module,0);
            let mouse=SetWindowsHookExW(WH_MOUSE_LL,Some(bridge_mouse),module,0);
            let hooks=Self {keyboard,mouse,clipped:false,cursor:None,cursor_failed:false,focus_job:None};
            if keyboard.is_null() || mouse.is_null() { return Err("Could not install the local controller input hooks".into()); }
            Ok(hooks)
        }
        unsafe fn update_auto_focus(&mut self, shared: &Shared, scope: &InputScope,
            q: &Mutex<VecDeque<Command>>, wake: &dyn Fn())
        {
            let request=*scope.auto_resume.lock().unwrap();
            let Some(origin)=request.origin else { self.focus_job=None; return; };
            if !shared.auto_focus_veyra.load(Ordering::Acquire) || shared.status().phase!=crate::stream::Phase::Connected {
                self.focus_job=None;
                complete_auto_resume(scope,shared,request,Err(0),q,wake);
                return;
            }
            if self.focus_job.as_ref().is_none_or(|job|job.request.serial!=request.serial) {
                let target=veyra_window_for((scope.external!=0).then_some(scope.external));
                let Some((pid,hwnd))=target else {
                    self.focus_job=None;
                    if scope.external==0 && origin==scope.own {
                        // With no Veyra running, retain normal GUI/player capture.
                        if complete_auto_resume(scope,shared,request,Err(0),q,wake) {
                            queue(q,Command::Hotkey(egui::Key::F8),wake);
                        }
                    } else {
                        let result=if scope.external==0 {Ok(origin)}else{Err(1)};
                        complete_auto_resume(scope,shared,request,result,q,wake);
                    }
                    return;
                };
                if crate::desktop_cn::integrity::target_higher(pid) {
                    complete_auto_resume(scope,shared,request,Err(3),q,wake);
                    return;
                }
                let now=Instant::now();
                self.focus_job=Some(FocusJob {request,pid,hwnd:hwnd as HWND,
                    deadline:now+std::time::Duration::from_millis(1200),next_attempt:now});
            }
            if let Some(result)=self.focus_job.as_mut().and_then(|job|job.poll()) {
                self.focus_job=None;
                complete_auto_resume(scope,shared,request,result,q,wake);
            }
        }
        unsafe fn update_clip(&mut self, active: bool) {
            if active {
                let hwnd=GetForegroundWindow(); let mut rect=RECT::default();
                if GetClientRect(hwnd,&mut rect)!=0 {
                    let mut top=POINT{x:rect.left,y:rect.top}; let mut bottom=POINT{x:rect.right,y:rect.bottom};
                    ClientToScreen(hwnd,&mut top); ClientToScreen(hwnd,&mut bottom);
                    rect=RECT{left:top.x,top:top.y,right:bottom.x,bottom:bottom.y};
                    if rect.right>rect.left && rect.bottom>rect.top { self.clipped=ClipCursor(&rect)!=0; }
                }
            } else if self.clipped { ClipCursor(null()); self.clipped=false; }
        }
        fn update_cursor(&mut self, hidden: bool) {
            if hidden && self.cursor.is_none() && !self.cursor_failed {
                match crate::native_cursor::CursorVisibility::new() {
                    Ok(cursor) => self.cursor = Some(cursor),
                    Err(error) => { log::warn!("{error}"); self.cursor_failed = true; self.cursor_notice(); }
                }
            }
            if let Some(cursor) = &mut self.cursor {
                if !cursor.set_hidden(hidden) && !self.cursor_failed {
                    self.cursor_failed = true;
                    self.cursor_notice();
                }
            }
        }
        fn cursor_notice(&self) {
            BRIDGE.with(|slot| { if let Some(state) = slot.borrow().as_ref() {
                state.shared.cursor_error.store(true, Ordering::Release);
                (state.wake)();
            } });
        }
    }
    impl Drop for BridgeHooks { fn drop(&mut self) { unsafe {
        if self.clipped { ClipCursor(null()); }
        if !self.keyboard.is_null() { UnhookWindowsHookEx(self.keyboard); }
        if !self.mouse.is_null() { UnhookWindowsHookEx(self.mouse); }
        BRIDGE.with(|slot| *slot.borrow_mut()=None);
    } } }
    fn complete_auto_resume(scope: &InputScope, shared: &Shared, request: AutoResume,
        result: Result<u32,u32>, q: &Mutex<VecDeque<Command>>, wake: &dyn Fn()) -> bool
    {
        {
            let _guard=scope.transition.lock().unwrap();
            let mut current=scope.auto_resume.lock().unwrap();
            if current.serial!=request.serial || current.origin.is_none() { return false; }
            current.origin=None;
            let valid=shared.auto_focus_veyra.load(Ordering::Acquire)
                && shared.status().phase==crate::stream::Phase::Connected && !shared.stopped();
            let target=result.ok().filter(|&pid|valid && pid!=0 && unsafe {foreground_pid()==pid}
                && (scope.external==0 || scope.external==pid));
            scope.background.store(target.filter(|&pid|scope.external==0 && pid!=scope.own).unwrap_or(0),Ordering::Release);
            crate::desktop_cn::bridge_state(shared,target.is_some());
            if valid {
                if let Err(error)=result {
                    if error!=0 { shared.veyra_focus_error.store(error,Ordering::Release); }
                }
            }
        }
        queue(q,Command::BridgeChanged,wake);
        true
    }
    unsafe extern "system" fn bridge_keyboard(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code < 0 { return CallNextHookEx(null_mut(),code,wp,lp); }
        let key=&*(lp as *const KBDLLHOOKSTRUCT);
        let pressed=matches!(wp as u32,WM_KEYDOWN|WM_SYSKEYDOWN);
        let consume=BRIDGE.with(|slot| {
            let Ok(mut slot)=slot.try_borrow_mut() else { return false; }; let Some(state)=slot.as_mut() else { return false; };
            let _transition = state.scope.transition.lock().unwrap();
            let at=Instant::now();
            let vk=key.vkCode;
            if pressed && matches!(vk,0x5b|0x5c) && state.scope.foreground() && state.shared.mapping_enabled() {
                crate::desktop_cn::bridge_state(&state.shared,false);
                queue(&state.q,Command::FocusLost,&*state.wake);
                return false;
            }
            let scan=if key.scanCode==0 {MapVirtualKeyW(vk,MAPVK_VK_TO_VSC_EX)}else{key.scanCode};
            let flags=if key.flags & LLKHF_EXTENDED !=0 || scan & 0xff00==0xe000 {2} else {0};
            let Some(input)=keyboard_code(scan as u16 & 0xff,flags,vk as u16) else { return false; };
            let edge=if pressed {state.held.insert(input)} else {state.held.remove(input)};
            let was_swallowed=if !pressed { state.swallowed.remove(&vk) } else { false };
            let pid=foreground_pid();
            let target=state.scope.contains(pid);
            // Let Windows perform Alt+Tab and Win shortcuts, suspending immediately.
            if pressed && vk==0x09 && key.flags & LLKHF_ALTDOWN !=0 && target && state.shared.mapping_enabled() {
                crate::desktop_cn::bridge_state(&state.shared,false);
                queue(&state.q,Command::FocusLost,&*state.wake);
                return false;
            }
            let active=target && state.shared.mapping_enabled();
            let background_f8=state.scope.can_bind_background(pid);
            let auto_veyra=pid!=0 && state.shared.auto_focus_veyra.load(Ordering::Acquire)
                && state.shared.status().phase==crate::stream::Phase::Connected;
            if input=="F8" && (target || pid==state.scope.own || background_f8 || auto_veyra) {
                if pressed && edge {
                    if state.scope.auto_veyra_f8(&state.shared,pid,&state.q,&*state.wake) {
                        // The worker restores/focuses Veyra after this callback returns.
                    } else if state.scope.external==0 && pid==state.scope.own {
                        state.scope.reset();
                        // Foreground capture still belongs to the GUI viewport.
                        // Suspend immediately even if that viewport is busy.
                        if state.shared.mapping_enabled() { state.shared.set_mapping_enabled(false); }
                        queue(&state.q,Command::Hotkey(egui::Key::F8),&*state.wake);
                    } else if (target || background_f8) && state.shared.status().phase == crate::stream::Phase::Connected {
                        let on=!state.shared.mapping_enabled();
                        state.scope.background.store(if on && background_f8 {pid}else{0},Ordering::Release);
                        crate::desktop_cn::bridge_state(&state.shared,on);
                        queue(&state.q,Command::BridgeChanged,&*state.wake);
                    } else if !target && pid==state.scope.own {
                        queue(&state.q,Command::Hotkey(egui::Key::F8),&*state.wake);
                    }
                }
                if pressed {state.swallowed.insert(vk);}
                return true;
            }
            if active {
                // Fullscreen belongs to the application displaying the picture.
                if input=="F11" && (state.scope.external!=0 || pid!=state.scope.own) { return false; }
                if let Some(hotkey)=hotkey(input) {
                    if pressed && edge { queue(&state.q,Command::Hotkey(hotkey),&*state.wake); }
                    if pressed {state.swallowed.insert(vk);}
                    return true;
                }
                if edge { state.shared.native_event(at,|m,now| { if pressed {m.press(input,now);} else {m.release(input);} }); }
                // Preserve OS Alt+Tab even when Alt itself is a mapped slow-walk key.
                if matches!(input,"LAlt"|"RAlt") { return false; }
                if pressed {state.swallowed.insert(vk);}
                return true;
            }
            was_swallowed
        });
        if consume {1} else {CallNextHookEx(null_mut(),code,wp,lp)}
    }
    unsafe extern "system" fn bridge_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if code < 0 { return CallNextHookEx(null_mut(),code,wp,lp); }
        let mouse=&*(lp as *const MSLLHOOKSTRUCT);
        let consume=BRIDGE.with(|slot| {
            let Ok(mut slot)=slot.try_borrow_mut() else { return false; }; let Some(state)=slot.as_mut() else {return false;};
            if !state.scope.foreground() || !state.shared.mapping_enabled() {state.wheel=0;return false;}
            let (input,pressed)=match wp as u32 {
                WM_LBUTTONDOWN=>("Mouse0",true), WM_LBUTTONUP=>("Mouse0",false),
                WM_RBUTTONDOWN=>("Mouse2",true), WM_RBUTTONUP=>("Mouse2",false),
                WM_MBUTTONDOWN=>("Mouse1",true), WM_MBUTTONUP=>("Mouse1",false),
                WM_XBUTTONDOWN|WM_XBUTTONUP => (if mouse.mouseData>>16==1 {"Mouse3"} else {"Mouse4"},wp as u32==WM_XBUTTONDOWN),
                WM_MOUSEWHEEL => {
                    state.wheel+=(mouse.mouseData>>16) as i16 as i32;
                    state.shared.native_event(Instant::now(),|m,now| {
                        while state.wheel.abs()>=120 {let up=state.wheel>0;m.wheel(up,now);state.wheel+=if up {-120}else{120};}
                    });
                    return true;
                }
                _=>return false, // Raw Input retains unaccelerated relative movement.
            };
            state.shared.native_event(Instant::now(),|m,now| {if pressed {m.press(input,now);}else{m.release(input);}});
            true
        });
        if consume {1} else {CallNextHookEx(null_mut(),code,wp,lp)}
    }
    fn queue(q: &Mutex<VecDeque<Command>>, c: Command, wake: &dyn Fn()) {
        let mut q = q.lock().unwrap();
        if q.len() < 32 { q.push_back(c); }
        drop(q); wake();
    }

    pub(super) fn run(shared: Arc<Shared>, scope: Arc<InputScope>, stop: Arc<AtomicBool>, alive: Arc<AtomicBool>,
        q: Arc<Mutex<VecDeque<Command>>>, wake: Arc<dyn Fn()+Send+Sync>,
        ready: std::sync::mpsc::SyncSender<bool>) -> Result<(),String>
    { unsafe {
        let _registration = Registration::new()?;
        let _hooks=BridgeWorker::new(shared.clone(),scope.clone(),q,wake)?;
        alive.store(true, Ordering::Release);
        let _ = ready.send(true);
        log::info!("Independent Windows input started (keyboard/button hooks + raw mouse motion)");
        while !stop.load(Ordering::Acquire) && !shared.stopped() {
            let mut msg = MSG::default();
            // Bound each pass so sustained motion cannot starve shutdown.
            for _ in 0..256 {
                if PeekMessageW(&mut msg, null_mut(), 0,0, PM_REMOVE) == 0 { break; }
                if msg.message == WM_INPUT {
                    let at = Instant::now();
                    let mut raw = RAWINPUT::default(); let mut size = size_of::<RAWINPUT>() as u32;
                    let got = GetRawInputData(msg.lParam as HRAWINPUT, RID_INPUT,
                        (&mut raw as *mut RAWINPUT).cast(), &mut size, size_of::<RAWINPUTHEADER>() as u32);
                    if got != u32::MAX && got >= size_of::<RAWINPUTHEADER>() as u32
                        && raw.header.dwType == RIM_TYPEMOUSE && scope.foreground() {
                        let m = raw.data.mouse;
                        if m.usFlags & 1 == 0 && (m.lLastX != 0 || m.lLastY != 0) {
                            shared.native_event(at, |mapper,now| {
                                mapper.mouse_move_at(m.lLastX as f64,m.lLastY as f64,now);
                            });
                        }
                    }
                    // Required cleanup of foreground WM_INPUT.
                    DefWindowProcW(msg.hwnd,msg.message,msg.wParam,msg.lParam);
                } else { TranslateMessage(&msg); DispatchMessageW(&msg); }
            }
            MsgWaitForMultipleObjectsEx(0,null(),4,QS_ALLINPUT,MWMO_INPUTAVAILABLE);
        }
        log::info!("Independent Windows input stopped; restoring window input");
        Ok(())
    }}
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_keys_keep_sides_positions_and_navigation() {
        for (scan,flags,vk,code) in [(0x2a,0,0x10,"LShift"),(0x36,0,0x10,"RShift"),
            (0x1d,0,0x11,"LCtrl"),(0x1d,2,0x11,"RCtrl"),(0x38,0,0x12,"LAlt"),
            (0x38,2,0x12,"RAlt"),(0x11,0,0x5A,"W"),(0x48,2,0x26,"Up"),
            (0x48,0,0x68,"8"),(0x1a,0,0xdb,"OpenBracket")] {
            assert_eq!(keyboard_code(scan,flags,vk),Some(code));
        }
        assert_eq!(keyboard_code(0x2a,2,0x10),None);
        assert_eq!(keyboard_code(255,0,255),None);
    }
    #[test]
    fn raw_mouse_button_order_matches_existing_profiles() {
        assert_eq!(MOUSE_BUTTONS.map(|b|b.2),["Mouse0","Mouse2","Mouse1","Mouse3","Mouse4"]);
        for (down,up,_) in MOUSE_BUTTONS { assert_eq!(down<<1,up); }
    }
    #[test]
    fn keyboard_codes_are_existing_editor_or_egui_codes() {
        for flags in [0,2,4] { for scan in 1..256 {
            if let Some(code) = keyboard_code(scan,flags,0) {
                assert!(crate::keys::MODS.iter().any(|(_,c)|*c==code) ||
                    egui::Key::ALL.iter().any(|k|k.name()==code),"{code}");
            }
        }}
    }

    /// Explicit desktop check: the owner window never pumps or renders while the
    /// independent receiver processes actual Windows input, including F8 suspension.
    #[cfg(windows)]
    #[test]
    #[ignore = "requires an interactive Windows desktop and briefly takes focus"]
    fn native_receiver_maps_while_owner_ui_is_blocked_and_restores_registration() {
        exercise_native_receiver(false);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an interactive Windows desktop and briefly takes focus"]
    fn external_bridge_maps_modifiers_side_buttons_and_f8_without_ui() {
        exercise_native_receiver(true);
    }

    #[cfg(windows)]
    fn exercise_native_receiver(external: bool) {
        use std::{ptr::{null,null_mut}, mem::size_of, time::{Duration,Instant}};
        use windows_sys::{core::w, Win32::{System::{LibraryLoader::GetModuleHandleW,Threading::AttachThreadInput},
            UI::{WindowsAndMessaging::*, Input::{*,KeyboardAndMouse::*}}}};
        use crate::{mapper::{Mapper,PadFrame},profile::{Action,Binding,BindMode,Layer,Stick,WalkSettings}};
        unsafe fn registrations() -> Vec<(u16,u32,usize)> {
            let mut n=0; let size=size_of::<RAWINPUTDEVICE>() as u32;
            assert_ne!(GetRegisteredRawInputDevices(null_mut(),&mut n,size),u32::MAX);
            let mut d=vec![RAWINPUTDEVICE::default();n as usize];
            if n>0 {assert_ne!(GetRegisteredRawInputDevices(d.as_mut_ptr(),&mut n,size),u32::MAX);}
            let mut out:Vec<_>=d.into_iter().filter(|d|d.usUsagePage==1 && matches!(d.usUsage,2|6))
                .map(|d|(d.usUsage,d.dwFlags,d.hwndTarget as usize)).collect();out.sort();out
        }
        fn key(scan:u16,up:bool) { unsafe {
            let i=INPUT {r#type:INPUT_KEYBOARD,Anonymous:INPUT_0 {ki:KEYBDINPUT {
                wScan:scan,dwFlags:KEYEVENTF_SCANCODE | if up {KEYEVENTF_KEYUP}else{0},..Default::default()}}};
            assert_eq!(SendInput(1,&i,size_of::<INPUT>() as i32),1);
        }}
        fn virtual_key(vk:u16,up:bool) { unsafe {
            let i=INPUT {r#type:INPUT_KEYBOARD,Anonymous:INPUT_0 {ki:KEYBDINPUT {
                wVk:vk,dwFlags:if up {KEYEVENTF_KEYUP}else{0},..Default::default()}}};
            assert_eq!(SendInput(1,&i,size_of::<INPUT>() as i32),1);
        }}
        fn side(button:u32,up:bool) { unsafe {
            let i=INPUT {r#type:INPUT_MOUSE,Anonymous:INPUT_0 {mi:MOUSEINPUT {
                mouseData:button,dwFlags:if up {MOUSEEVENTF_XUP}else{MOUSEEVENTF_XDOWN},..Default::default()}}};
            assert_eq!(SendInput(1,&i,size_of::<INPUT>() as i32),1);
        }}
        struct Releases;
        impl Drop for Releases {fn drop(&mut self) {for s in [0x11,0x38,0x2a,0x1d,0x2f,0x42] {key(s,true);}side(1,true);side(2,true);}}
        fn wait(s:&Shared,what:&str,p:impl Fn(PadFrame)->bool) {
            let start=Instant::now();
            loop {let f=s.frame();if p(f){eprintln!("{what}: {:.3} ms",start.elapsed().as_secs_f64()*1000.0);break;}
                assert!(start.elapsed()<Duration::from_millis(500),"timed out {what}: {f:?}");
                std::thread::sleep(Duration::from_millis(1));}
        }
        unsafe extern "system" fn test_window(hwnd: windows_sys::Win32::Foundation::HWND,
            message: u32, wp: usize, lp: isize) -> isize {
            // Like winit, don't enter DefWindowProc's modal system-menu loop
            // when the slow-walk Alt key is released on this bare test window.
            if message == WM_SYSCOMMAND && wp & 0xfff0 == SC_KEYMENU as usize { return 0; }
            DefWindowProcW(hwnd,message,wp,lp)
        }
        unsafe {
            let previous=GetForegroundWindow();
            let class=WNDCLASSW {lpfnWndProc:Some(test_window),hInstance:GetModuleHandleW(null()),
                lpszClassName:w!("XStreamPad.InputRegression"),..Default::default()};
            assert_ne!(RegisterClassW(&class),0);
            let hwnd=CreateWindowExW(0,class.lpszClassName,w!("XStreamPad isolated input regression"),
                WS_VISIBLE|WS_OVERLAPPEDWINDOW,80,80,480,240,null_mut(),null_mut(),GetModuleHandleW(null()),null());
            assert!(!hwnd.is_null());
            struct WindowGuard { hwnd: windows_sys::Win32::Foundation::HWND, previous: windows_sys::Win32::Foundation::HWND, cursor: windows_sys::Win32::Foundation::POINT }
            impl Drop for WindowGuard { fn drop(&mut self) { unsafe {
                DestroyWindow(self.hwnd);
                UnregisterClassW(w!("XStreamPad.InputRegression"),GetModuleHandleW(null()));
                if !self.previous.is_null() {SetForegroundWindow(self.previous);}
                SetCursorPos(self.cursor.x,self.cursor.y);
            } } }
            let mut cursor=windows_sys::Win32::Foundation::POINT::default();GetCursorPos(&mut cursor);
            let window_guard=WindowGuard {hwnd,previous,cursor};
            ShowWindow(hwnd,SW_RESTORE);
            // A background cargo process may be denied foreground activation.
            // Make this interactive test the last input sender before taking focus.
            virtual_key(0x12,false);virtual_key(0x12,true);
            let own=GetWindowThreadProcessId(hwnd,null_mut());
            let foreground=GetWindowThreadProcessId(previous,null_mut());
            let attached=foreground!=0 && foreground!=own && AttachThreadInput(own,foreground,1)!=0;
            BringWindowToTop(hwnd);SetForegroundWindow(hwnd);SetFocus(hwnd);
            if attached {AttachThreadInput(own,foreground,0);}
            let mut msg=MSG::default();
            while PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)!=0 {TranslateMessage(&msg);DispatchMessageW(&msg);}
            let focus_deadline=Instant::now()+Duration::from_secs(3);
            while GetForegroundWindow()!=hwnd && Instant::now()<focus_deadline {
                while PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)!=0 {TranslateMessage(&msg);DispatchMessageW(&msg);}
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(GetForegroundWindow(),hwnd,"interactive desktop could not give test focus");
            SetCursorPos(200,180);
            if external {
                let keyboard=RAWINPUTDEVICE {usUsagePage:1,usUsage:6,
                    dwFlags:RIDEV_INPUTSINK,hwndTarget:hwnd};
                assert_ne!(RegisterRawInputDevices(&keyboard,1,size_of::<RAWINPUTDEVICE>() as u32),0);
            }
            let original=registrations();
            let b=|input:&str,action|Binding {input:input.into(),action,extra_actions:vec![],walk:None,
                mode:BindMode::Hold,switch_layer:None,label:String::new()};
            let mut p=crate::profile::builtin_profiles().remove(0);p.mouse.enabled=false;p.layer_shortcuts.clear();
            let mut walk=b("LAlt",Action::Walk);walk.walk=Some(WalkSettings{stick:Stick::Left,magnitude:0.3});
            let mut combo=b("V",Action::LeftThumb);combo.extra_actions.push(Action::RightThumb);
            p.layers=vec![Layer{name:"Test".into(),bindings:vec![b("W",Action::LeftStickUp),walk,
                b("LShift",Action::LeftThumb),b("LCtrl",Action::RightShoulder),
                b("Mouse3",Action::X),b("Mouse4",Action::Y),combo]}];
            let s=Shared::new(Mapper::new(p));
            s.set(crate::stream::Phase::Connected,"test");
            if external { s.external_input_pid.store(std::process::id(),Ordering::Release); }
            let driver=NativeInput::start(s.clone(),Arc::new(||{})).unwrap();
            let sampler=s.clone();
            // Joining here deliberately blocks the window owner throughout the check.
            let worker=std::thread::spawn(move|| {
                let _release=Releases;
                virtual_key(0x57,false);wait(&sampler,"zero-scan virtual W without UI",|f|f.ly==-1.0);
                virtual_key(0x57,true);wait(&sampler,"zero-scan virtual W release",|f|f.ly==0.0);
                key(0x11,false);wait(&sampler,"W without UI",|f|f.ly==-1.0);
                key(0x38,false);wait(&sampler,"walk",|f|(f.ly+0.3).abs()<1e-5);
                key(0x38,true);wait(&sampler,"walk release",|f|f.ly==-1.0);
                key(0x2a,false);key(0x1d,false);
                wait(&sampler,"sided modifiers",|f|f.pressed(Action::LeftThumb)&&f.pressed(Action::RightShoulder)&&!f.pressed(Action::A));
                side(1,false);side(2,false);key(0x2f,false);
                wait(&sampler,"side buttons and combo",|f|[Action::X,Action::Y,Action::LeftThumb,Action::RightThumb].iter().all(|a|f.pressed(*a)));
                virtual_key(0x77,false);virtual_key(0x77,false);virtual_key(0x77,false);
                wait(&sampler,"F8 suspends without UI",|f|f==PadFrame::default());
                assert!(!sampler.mapping_enabled());
            });
            if external {
                // Veyra owns and pumps its foreground window independently.
                while !worker.is_finished() {
                    while PeekMessageW(&mut msg,null_mut(),0,0,PM_REMOVE)!=0 {TranslateMessage(&msg);DispatchMessageW(&msg);}
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            let result=worker.join();
            let commands=driver.drain();
            drop(driver);
            assert_eq!(registrations(),original,"window backend must regain its registrations");
            if external {
                let keyboard=RAWINPUTDEVICE {usUsagePage:1,usUsage:6,
                    dwFlags:RIDEV_REMOVE,hwndTarget:null_mut()};
                assert_ne!(RegisterRawInputDevices(&keyboard,1,size_of::<RAWINPUTDEVICE>() as u32),0);
            }
            drop(window_guard);
            result.unwrap();
            assert_eq!(commands,vec![if external { Command::BridgeChanged } else { Command::Hotkey(egui::Key::F8) }]);
        }
    }
}
