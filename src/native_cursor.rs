//! Cursor visibility for an explicitly captured foreground window, including other apps.
//! Uses the Windows magnification cursor API; never replaces the user's system cursors.
use windows_sys::{core::w, Win32::{Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{LoadLibraryExW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32}}};

type MagCall = unsafe extern "system" fn() -> i32;
type MagShow = unsafe extern "system" fn(i32) -> i32;

pub(crate) struct CursorVisibility {
    module: HMODULE,
    show: MagShow,
    uninitialize: MagCall,
    hidden: bool,
}

impl CursorVisibility {
    pub(crate) fn new() -> Result<Self, String> { unsafe {
        let module = LoadLibraryExW(w!("Magnification.dll"), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() { return Err("Windows 鼠标隐藏组件不可用。".into()); }
        let init = GetProcAddress(module, b"MagInitialize\0".as_ptr());
        let show = GetProcAddress(module, b"MagShowSystemCursor\0".as_ptr());
        let uninitialize = GetProcAddress(module, b"MagUninitialize\0".as_ptr());
        let (Some(init), Some(show), Some(uninitialize)) = (init, show, uninitialize) else {
            FreeLibrary(module);
            return Err("Windows 鼠标隐藏接口不可用。".into());
        };
        let init: MagCall = std::mem::transmute(init);
        if init() == 0 { FreeLibrary(module); return Err("Windows 鼠标隐藏组件初始化失败。".into()); }
        Ok(Self { module, show: std::mem::transmute(show), uninitialize: std::mem::transmute(uninitialize), hidden: false })
    } }

    pub(crate) fn set_hidden(&mut self, hidden: bool) -> bool {
        if self.hidden == hidden { return true; }
        if unsafe { (self.show)(i32::from(!hidden)) } == 0 { return false; }
        self.hidden = hidden;
        true
    }
}

impl Drop for CursorVisibility {
    fn drop(&mut self) { unsafe {
        if self.hidden { (self.show)(1); }
        (self.uninitialize)();
        FreeLibrary(self.module);
    } }
}
