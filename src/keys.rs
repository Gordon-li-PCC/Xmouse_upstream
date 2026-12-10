//! Windows 原生修饰键状态：区分左右 Shift / Ctrl / Alt / Win。
//!
//! egui 的键盘事件只有一个 Shift/Ctrl/Alt，分不出左右；
//! 这里直接读取左右键的物理状态，避免键盘钩子失效后沿用错误状态。

pub const LSHIFT: u32 = 1 << 0;
pub const RSHIFT: u32 = 1 << 1;
pub const LCTRL: u32 = 1 << 2;
pub const RCTRL: u32 = 1 << 3;
pub const LALT: u32 = 1 << 4;
pub const RALT: u32 = 1 << 5;
pub const LWIN: u32 = 1 << 6;
pub const RWIN: u32 = 1 << 7;

/// 8 个修饰键位 -> 输入码
pub const MODS: [(u32, &str); 8] = [
    (LSHIFT, "LShift"),
    (RSHIFT, "RShift"),
    (LCTRL, "LCtrl"),
    (RCTRL, "RCtrl"),
    (LALT, "LAlt"),
    (RALT, "RAlt"),
    (LWIN, "LWin"),
    (RWIN, "RWin"),
];

/// Windows exposes each physical modifier side independently.
pub const fn has_sided_modifiers() -> bool { cfg!(windows) }

/// 当前按下的修饰键位图。
pub fn mask() -> u32 {
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        let mut mask = 0;
        for ((bit, _), vk) in MODS.into_iter().zip([0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0x5B, 0x5C]) {
            if unsafe { GetAsyncKeyState(vk) } < 0 { mask |= bit; }
        }
        return mask;
    }
    #[cfg(not(windows))]
    { 0 }
}

