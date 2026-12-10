//! 本地虚拟 Xbox 手柄：通过 ViGEmBus 驱动，把键鼠映射结果作为真实手柄输出。
//!
//! 用它在"官方 Xbox 应用串流"时也能用键鼠 —— 完全不需要登录微软账号。
//! 运行时加载 ViGEmClient.dll（与本程序放在同一目录即可）。

use std::ffi::c_void;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type H = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct XusbReport {
    pub w_buttons: u16,
    pub b_left_trigger: u8,
    pub b_right_trigger: u8,
    pub s_thumb_lx: i16,
    pub s_thumb_ly: i16,
    pub s_thumb_rx: i16,
    pub s_thumb_ry: i16,
}

type FnAlloc = unsafe extern "system" fn() -> H;
type FnFree = unsafe extern "system" fn(H);
type FnConnect = unsafe extern "system" fn(H) -> u32;
type FnDisconnect = unsafe extern "system" fn(H);
type FnTargetAlloc = unsafe extern "system" fn() -> H;
type FnTargetFree = unsafe extern "system" fn(H);
type FnTargetAdd = unsafe extern "system" fn(H, H) -> u32;
type FnTargetRemove = unsafe extern "system" fn(H, H) -> u32;
type FnUpdate = unsafe extern "system" fn(H, H, XusbReport) -> u32;
type FnUserIndex = unsafe extern "system" fn(H, H, *mut u32) -> u32;

#[repr(C)]
#[derive(Default)]
struct XinputState {
    packet: u32,
    report: XusbReport,
}

type FnGetState = unsafe extern "system" fn(u32, *mut XinputState) -> u32;

struct XinputProbe {
    dll: windows_sys::Win32::Foundation::HMODULE,
    get_state: FnGetState,
}

impl XinputProbe {
    fn new() -> Option<Self> {
        use windows_sys::Win32::{Foundation::FreeLibrary, System::LibraryLoader::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
        }};
        let name: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
        unsafe {
            let dll = LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if dll.is_null() { return None; }
            let Some(symbol) = GetProcAddress(dll, b"XInputGetState\0".as_ptr()) else {
                FreeLibrary(dll);
                return None;
            };
            Some(Self { dll, get_state: std::mem::transmute(symbol) })
        }
    }

    fn neutral(&self, slot: u32) -> bool {
        let mut state = XinputState::default();
        (unsafe { (self.get_state)(slot, &mut state) == 0 })
            && state.report == XusbReport::default()
    }
}

impl Drop for XinputProbe {
    fn drop(&mut self) { unsafe { windows_sys::Win32::Foundation::FreeLibrary(self.dll); } }
}

/// ViGEm 的成功值不是 0，而是 0x20000000（VIGEM_ERROR_NONE）。
const VIGEM_OK: u32 = 0x2000_0000;
const VIGEM_OK_ZERO: u32 = 0;

fn vigem_ok(err: u32) -> bool {
    err == VIGEM_OK || err == VIGEM_OK_ZERO
}

pub struct VirtualPad {
    client: H,
    target: H,
    f_free: FnFree,
    f_disconnect: FnDisconnect,
    f_target_free: FnTargetFree,
    f_target_remove: FnTargetRemove,
    f_update: FnUpdate,
    _dll: windows::Win32::Foundation::HMODULE,
}

impl VirtualPad {
    /// 创建一个虚拟 Xbox 360 手柄；找不到驱动或 DLL 时返回 None。
    pub fn new() -> Option<Self> {
        unsafe {
            let dll = match load_dll() {
                Some(d) => d,
                None => {
                    eprintln!("[vigem] 找不到 ViGEmClient.dll");
                    return None;
                }
            };
            let sym = |name: &[u8]| -> Option<*const c_void> {
                let addr = GetProcAddress(dll, PCSTR(name.as_ptr()));
                addr.map(|f| f as *const c_void)
            };
            let f_alloc: FnAlloc = std::mem::transmute(sym(b"vigem_alloc\0")?);
            let f_free: FnFree = std::mem::transmute(sym(b"vigem_free\0")?);
            let f_connect: FnConnect = std::mem::transmute(sym(b"vigem_connect\0")?);
            let f_disconnect: FnDisconnect = std::mem::transmute(sym(b"vigem_disconnect\0")?);
            let f_talloc: FnTargetAlloc = std::mem::transmute(sym(b"vigem_target_x360_alloc\0")?);
            let f_target_free: FnTargetFree =
                std::mem::transmute(sym(b"vigem_target_free\0")?);
            let f_target_add: FnTargetAdd = std::mem::transmute(sym(b"vigem_target_add\0")?);
            let f_target_remove: FnTargetRemove =
                std::mem::transmute(sym(b"vigem_target_remove\0")?);
            let f_update: FnUpdate =
                std::mem::transmute(sym(b"vigem_target_x360_update\0")?);
            let f_user_index: FnUserIndex =
                std::mem::transmute(sym(b"vigem_target_x360_get_user_index\0")?);
            let probe = XinputProbe::new()?;

            let client = f_alloc();
            if client.is_null() {
                return None;
            }
            let err = f_connect(client);
            if !vigem_ok(err) {
                eprintln!("[vigem] vigem_connect 失败: 0x{:08X}", err);
                f_free(client);
                return None;
            }
            let target = f_talloc();
            if target.is_null() {
                f_disconnect(client);
                f_free(client);
                return None;
            }
            let err = f_target_add(client, target);
            if !vigem_ok(err) {
                eprintln!("[vigem] vigem_target_add 失败: 0x{:08X}", err);
                f_target_free(target);
                f_disconnect(client);
                f_free(client);
                return None;
            }
            let pad = Self {
                client,
                target,
                f_free,
                f_disconnect,
                f_target_free,
                f_target_remove,
                f_update,
                _dll: dll,
            };
            // Device enumeration and the first bus reports can race. Verify this
            // target's actual XInput slot before announcing it is ready. Retries
            // stay below the stick deadzone and never press a controller button.
            if !pad.initialize_neutral(f_user_index, &probe) {
                eprintln!("[vigem] 新建手柄未能确认归零");
                return None;
            }
            Some(pad)
        }
    }

    fn initialize_neutral(&self, user_index: FnUserIndex, probe: &XinputProbe) -> bool {
        use std::{thread::sleep, time::{Duration, Instant}};
        let deadline = Instant::now() + Duration::from_millis(500);
        let mut consecutive = 0;
        while Instant::now() < deadline {
            let mut slot = u32::MAX;
            let indexed = unsafe { vigem_ok(user_index(self.client, self.target, &mut slot)) };
            if self.try_update(XusbReport::default()).is_err() { return false; }
            sleep(Duration::from_millis(10));
            if indexed && slot < 4 && probe.neutral(slot) {
                consecutive += 1;
                if consecutive == 3 { return true; }
            } else {
                consecutive = 0;
                if self.try_update(XusbReport { s_thumb_lx: 100, ..Default::default() }).is_err() {
                    return false;
                }
                sleep(Duration::from_millis(10));
                if self.try_update(XusbReport::default()).is_err() { return false; }
            }
        }
        false
    }

    /// 发送一帧手柄状态（按键位图见 `XusbReport`）。
    pub fn update(&self, r: XusbReport) {
        let _ = self.try_update(r);
    }

    pub(crate) fn try_update(&self, r: XusbReport) -> Result<(), u32> {
        unsafe {
            let result = (self.f_update)(self.client, self.target, r);
            if vigem_ok(result) { Ok(()) } else { Err(result) }
        }
    }
}

impl Drop for VirtualPad {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.f_update)(self.client, self.target, XusbReport::default());
            let _ = (self.f_target_remove)(self.client, self.target);
            (self.f_target_free)(self.target);
            (self.f_disconnect)(self.client);
            (self.f_free)(self.client);
        }
    }
}

pub(crate) fn report(frame: &crate::mapper::PadFrame) -> XusbReport {
    let axis = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
    XusbReport {
        w_buttons: xusb_buttons(frame.buttons),
        b_left_trigger: (frame.lt.clamp(0.0, 1.0) * 255.0) as u8,
        b_right_trigger: (frame.rt.clamp(0.0, 1.0) * 255.0) as u8,
        s_thumb_lx: axis(frame.lx), s_thumb_ly: axis(-frame.ly),
        s_thumb_rx: axis(frame.rx), s_thumb_ry: axis(-frame.ry),
    }
}

fn load_dll() -> Option<windows::Win32::Foundation::HMODULE> {
    let mut candidates: Vec<String> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ViGEmClient.dll").to_string_lossy().into_owned());
        }
    }
    candidates.push("ViGEmClient.dll".to_string());
    for c in candidates {
        let wide: Vec<u16> = c.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            if let Ok(h) = LoadLibraryW(PCWSTR(wide.as_ptr())) {
                return Some(h);
            }
        }
    }
    None
}

/// X流柄 的按键位图（Action::button_bit）转成 XInput 位图。
pub fn xusb_buttons(buttons: u16) -> u16 {
    let mut out = 0u16;
    // XUSB_GAMEPAD_* 常量
    const START: u16 = 0x0010;
    const BACK: u16 = 0x0020;
    const LEFT_THUMB: u16 = 0x0040;
    const RIGHT_THUMB: u16 = 0x0080;
    const LEFT_SHOULDER: u16 = 0x0100;
    const RIGHT_SHOULDER: u16 = 0x0200;
    const GUIDE: u16 = 0x0400;
    const A: u16 = 0x1000;
    const B: u16 = 0x2000;
    const X: u16 = 0x4000;
    const Y: u16 = 0x8000;
    const DPAD_UP: u16 = 0x0001;
    const DPAD_DOWN: u16 = 0x0002;
    const DPAD_LEFT: u16 = 0x0004;
    const DPAD_RIGHT: u16 = 0x0008;

    // X流柄：2 Nexus, 4 Menu, 8 View, 16 A, 32 B, 64 X, 128 Y,
    //         256 上, 512 下, 1024 左, 2048 右, 4096 LB, 8192 RB, 16384 L3, 32768 R3
    if buttons & 2 != 0 { out |= GUIDE; }
    if buttons & 4 != 0 { out |= START; }
    if buttons & 8 != 0 { out |= BACK; }
    if buttons & 16 != 0 { out |= A; }
    if buttons & 32 != 0 { out |= B; }
    if buttons & 64 != 0 { out |= X; }
    if buttons & 128 != 0 { out |= Y; }
    if buttons & 256 != 0 { out |= DPAD_UP; }
    if buttons & 512 != 0 { out |= DPAD_DOWN; }
    if buttons & 1024 != 0 { out |= DPAD_LEFT; }
    if buttons & 2048 != 0 { out |= DPAD_RIGHT; }
    if buttons & 4096 != 0 { out |= LEFT_SHOULDER; }
    if buttons & 8192 != 0 { out |= RIGHT_SHOULDER; }
    if buttons & 16384 != 0 { out |= LEFT_THUMB; }
    if buttons & 32768 != 0 { out |= RIGHT_THUMB; }
    out
}
