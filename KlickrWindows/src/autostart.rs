use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    RRF_RT_REG_BINARY, RRF_RT_REG_SZ,
};

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_APPROVED_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const VALUE_NAME: &str = "Klickr";
const STARTUP_APPROVED_ENABLED: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Checks `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (confirming it points
/// to the current executable) AND `Explorer\StartupApproved\Run` so entries disabled
/// in Task Manager or moved away report `false`.
pub fn is_enabled() -> bool {
    let subkey = to_wide_null(RUN_SUBKEY);
    let value_name = to_wide_null(VALUE_NAME);
    let mut buf = vec![0u16; 1024];
    let mut size: u32 = (buf.len() * std::mem::size_of::<u16>()) as u32;

    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS || size < 4 {
        return false;
    }

    let unit_len = (size as usize / std::mem::size_of::<u16>()).min(buf.len());
    let stored_raw = String::from_utf16_lossy(&buf[..unit_len]);
    let stored_trimmed = stored_raw.trim_end_matches('\0').trim().trim_matches('"');
    if let Ok(exe_path) = std::env::current_exe() {
        let exe_norm = normalize_win_path(&exe_path.to_string_lossy());
        let stored_norm = normalize_win_path(stored_trimmed);
        if exe_norm != stored_norm {
            return false;
        }
    }

    let approved_subkey = to_wide_null(STARTUP_APPROVED_SUBKEY);
    let mut approved_buf = [0u8; 32];
    let mut approved_size: u32 = approved_buf.len() as u32;
    let approved_status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            approved_subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_BINARY,
            ptr::null_mut(),
            approved_buf.as_mut_ptr().cast(),
            &mut approved_size,
        )
    };
    if approved_status == ERROR_SUCCESS && approved_size >= 1 {
        return is_startup_approved_byte_enabled(approved_buf[0]);
    }

    true
}

/// Registers or removes Klickr from `HKCU\...\Run` and synchronizes `StartupApproved\Run`.
pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let subkey = to_wide_null(RUN_SUBKEY);
    let value_name = to_wide_null(VALUE_NAME);
    let mut hkey: HKEY = ptr::null_mut();

    let open_status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            ptr::null(),
            &mut hkey,
            ptr::null_mut(),
        )
    };
    if open_status != ERROR_SUCCESS || hkey.is_null() {
        return Err(format!(
            "Failed to open startup registry key (Win32 error {})",
            open_status
        ));
    }

    let run_result = if enabled {
        match std::env::current_exe() {
            Ok(exe_path) => {
                let quoted = format!("\"{}\"", exe_path.to_string_lossy());
                let wide = to_wide_null(&quoted);
                let byte_len = (wide.len() * std::mem::size_of::<u16>()) as u32;
                let status = unsafe {
                    RegSetValueExW(
                        hkey,
                        value_name.as_ptr(),
                        0,
                        REG_SZ,
                        wide.as_ptr() as *const u8,
                        byte_len,
                    )
                };
                if status == ERROR_SUCCESS {
                    Ok(())
                } else {
                    Err(format!(
                        "Failed to write Run registry value (Win32 error {})",
                        status
                    ))
                }
            }
            Err(e) => Err(format!("Could not resolve executable path: {}", e)),
        }
    } else {
        let status = unsafe { RegDeleteValueW(hkey, value_name.as_ptr()) };
        if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!(
                "Failed to remove Run registry value (Win32 error {})",
                status
            ))
        }
    };

    unsafe {
        RegCloseKey(hkey);
    }
    run_result?;

    let approved_res = sync_startup_approved(enabled, &value_name);
    if enabled && approved_res.is_err() {
        // Roll back Run entry so the two keys stay consistent on failure.
        let mut rollback_key: HKEY = ptr::null_mut();
        let open_rb = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut rollback_key,
            )
        };
        if open_rb == ERROR_SUCCESS && !rollback_key.is_null() {
            unsafe {
                RegDeleteValueW(rollback_key, value_name.as_ptr());
                RegCloseKey(rollback_key);
            }
        }
    }
    approved_res
}

fn normalize_win_path(raw: &str) -> String {
    Path::new(raw.trim().trim_matches('"'))
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

fn sync_startup_approved(enabled: bool, value_name: &[u16]) -> Result<(), String> {
    let approved_subkey = to_wide_null(STARTUP_APPROVED_SUBKEY);
    let mut approved_key: HKEY = ptr::null_mut();

    if enabled {
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                approved_subkey.as_ptr(),
                0,
                ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                ptr::null(),
                &mut approved_key,
                ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS || approved_key.is_null() {
            return Err(format!(
                "Failed to open StartupApproved registry key (Win32 error {})",
                status
            ));
        }

        let write_status = unsafe {
            RegSetValueExW(
                approved_key,
                value_name.as_ptr(),
                0,
                REG_BINARY,
                STARTUP_APPROVED_ENABLED.as_ptr(),
                STARTUP_APPROVED_ENABLED.len() as u32,
            )
        };
        unsafe {
            RegCloseKey(approved_key);
        }
        if write_status != ERROR_SUCCESS {
            return Err(format!(
                "Failed to update StartupApproved state (Win32 error {})",
                write_status
            ));
        }
    } else {
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                approved_subkey.as_ptr(),
                0,
                KEY_SET_VALUE,
                &mut approved_key,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if status != ERROR_SUCCESS || approved_key.is_null() {
            return Err(format!(
                "Failed to open StartupApproved registry key (Win32 error {})",
                status
            ));
        }
        let del_status = unsafe { RegDeleteValueW(approved_key, value_name.as_ptr()) };
        unsafe {
            RegCloseKey(approved_key);
        }
        if del_status != ERROR_SUCCESS && del_status != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "Failed to clear StartupApproved entry (Win32 error {})",
                del_status
            ));
        }
    }

    Ok(())
}

fn is_startup_approved_byte_enabled(first_byte: u8) -> bool {
    match first_byte {
        0x02 | 0x06 => true,
        0x03 | 0x07 | 0x01 => false,
        other => (other & 0x01) == 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_approved_byte_flags_match_task_manager_semantics() {
        assert!(is_startup_approved_byte_enabled(0x02));
        assert!(is_startup_approved_byte_enabled(0x06));
        assert!(!is_startup_approved_byte_enabled(0x03));
        assert!(!is_startup_approved_byte_enabled(0x07));
        assert!(!is_startup_approved_byte_enabled(0x01));
    }
}
