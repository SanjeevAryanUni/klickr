use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};

use klickr::keygroup::vk;

pub const HOTKEY_MUTE_ID: i32 = 1;

/// Registers global `Ctrl+Shift+M` mute toggle delivered as `WM_HOTKEY` to `hwnd`.
pub fn register_mute_hotkey(hwnd: HWND) -> bool {
    let modifiers = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    unsafe { RegisterHotKey(hwnd, HOTKEY_MUTE_ID, modifiers, vk::M as u32) != 0 }
}

pub fn unregister_mute_hotkey(hwnd: HWND) {
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_MUTE_ID);
    }
}
