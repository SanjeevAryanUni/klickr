use windows_sys::Win32::Foundation::{GetLastError, ERROR_HOTKEY_ALREADY_REGISTERED, HWND};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};

use klickr::keygroup::vk;

pub const HOTKEY_MUTE_ID: i32 = 1;

/// Registers global `Ctrl+Shift+M` mute toggle delivered as `WM_HOTKEY` to `hwnd`.
pub fn register_mute_hotkey(hwnd: HWND) -> Result<(), String> {
    if hwnd.is_null() {
        return Err("Tray window unavailable for global hotkey registration".to_string());
    }
    let modifiers = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
    let ok = unsafe { RegisterHotKey(hwnd, HOTKEY_MUTE_ID, modifiers, vk::M as u32) };
    if ok != 0 {
        Ok(())
    } else {
        let code = unsafe { GetLastError() };
        if code == ERROR_HOTKEY_ALREADY_REGISTERED {
            Err("Ctrl+Shift+M is already registered by another application".to_string())
        } else {
            Err(format!(
                "Failed to register Ctrl+Shift+M (Win32 error {})",
                code
            ))
        }
    }
}

pub fn unregister_mute_hotkey(hwnd: HWND) {
    if !hwnd.is_null() {
        unsafe {
            UnregisterHotKey(hwnd, HOTKEY_MUTE_ID);
        }
    }
}
