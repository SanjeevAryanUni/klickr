use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, HANDLE, WAIT_FAILED, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY,
    HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET, REG_NOTIFY_CHANGE_NAME,
    RRF_RT_REG_QWORD,
};
use windows_sys::Win32::System::Threading::{CreateEventW, SetEvent, WaitForMultipleObjects};

use crate::state::AppState;

const MIC_ROOT: &str =
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";
const MIC_NON_PACKAGED: &str =
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged";
const FALLBACK_POLL_MS: u32 = 2000;

/// Read-only Windows microphone activity monitor using `RegNotifyChangeKeyValue` on
/// `ConsentStore\microphone` + `\NonPackaged` (`LastUsedTimeStart > 0 && LastUsedTimeStop == 0`).
/// Never requests microphone permission and never records audio.
pub struct MicMonitor {
    stop_flag: Arc<AtomicBool>,
    stop_event: usize,
    handle: Option<JoinHandle<()>>,
}

impl MicMonitor {
    pub fn start(
        state: Arc<AppState>,
        on_change: Arc<dyn Fn(bool, Option<String>) + Send + Sync>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_event_handle = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        let stop_event_raw = stop_event_handle as usize;

        let thread_stop = Arc::clone(&stop_flag);
        let handle = thread::Builder::new()
            .name("klickr-mic-monitor".to_string())
            .spawn(move || monitor_loop(state, on_change, thread_stop, stop_event_raw))
            .ok();

        Self {
            stop_flag,
            stop_event: stop_event_raw,
            handle,
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if self.stop_event != 0 {
            unsafe {
                SetEvent(self.stop_event as HANDLE);
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        if self.stop_event != 0 {
            unsafe {
                CloseHandle(self.stop_event as HANDLE);
            }
            self.stop_event = 0;
        }
    }
}

impl Drop for MicMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn monitor_loop(
    state: Arc<AppState>,
    on_change: Arc<dyn Fn(bool, Option<String>) + Send + Sync>,
    stop_flag: Arc<AtomicBool>,
    stop_event_raw: usize,
) {
    let reg_event = unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) };
    let wide_root = to_wide_null(MIC_ROOT);

    let mut prev_active = false;
    let mut prev_app: Option<String> = None;
    let mut watch_key: HKEY = ptr::null_mut();
    let mut need_rearm = true;

    while !stop_flag.load(Ordering::Acquire) {
        // Arm registry notification BEFORE scanning so changes during the scan are never missed.
        let armed = if !reg_event.is_null() {
            if watch_key.is_null() {
                let open_status = unsafe {
                    RegOpenKeyExW(
                        HKEY_CURRENT_USER,
                        wide_root.as_ptr(),
                        0,
                        KEY_NOTIFY,
                        &mut watch_key,
                    )
                };
                if open_status != ERROR_SUCCESS {
                    watch_key = ptr::null_mut();
                } else {
                    need_rearm = true;
                }
            }
            if !watch_key.is_null() {
                if need_rearm {
                    let notify_status = unsafe {
                        RegNotifyChangeKeyValue(
                            watch_key,
                            1,
                            REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET,
                            reg_event,
                            1,
                        )
                    };
                    if notify_status == ERROR_SUCCESS {
                        need_rearm = false;
                        true
                    } else {
                        unsafe {
                            RegCloseKey(watch_key);
                        }
                        watch_key = ptr::null_mut();
                        need_rearm = true;
                        false
                    }
                } else {
                    true
                }
            } else {
                false
            }
        } else {
            false
        };

        let active_app = active_microphone_app();
        let active = active_app.is_some();
        if active != prev_active || active_app != prev_app {
            prev_active = active;
            prev_app = active_app.clone();
            state.set_mic_state(active, active_app.clone());
            on_change(active, active_app);
        }

        if stop_flag.load(Ordering::Acquire) {
            break;
        }

        let stop_handle = stop_event_raw as HANDLE;
        if !stop_handle.is_null() {
            if armed {
                let handles = [stop_handle, reg_event];
                let res =
                    unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, FALLBACK_POLL_MS) };
                if res == WAIT_OBJECT_0 {
                    break;
                } else if res == WAIT_OBJECT_0 + 1 {
                    need_rearm = true;
                } else if res == WAIT_FAILED {
                    // Never busy-spin if the wait handle becomes invalid.
                    if !watch_key.is_null() {
                        unsafe {
                            RegCloseKey(watch_key);
                        }
                        watch_key = ptr::null_mut();
                    }
                    need_rearm = true;
                    thread::sleep(std::time::Duration::from_millis(FALLBACK_POLL_MS as u64));
                }
            } else {
                let handles = [stop_handle];
                let res =
                    unsafe { WaitForMultipleObjects(1, handles.as_ptr(), 0, FALLBACK_POLL_MS) };
                if res == WAIT_OBJECT_0 {
                    break;
                } else if res == WAIT_FAILED {
                    thread::sleep(std::time::Duration::from_millis(FALLBACK_POLL_MS as u64));
                }
            }
        } else {
            thread::sleep(std::time::Duration::from_millis(FALLBACK_POLL_MS as u64));
        }
    }

    if !watch_key.is_null() {
        unsafe {
            RegCloseKey(watch_key);
        }
    }

    if !reg_event.is_null() {
        unsafe {
            CloseHandle(reg_event);
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn active_microphone_app() -> Option<String> {
    find_active_in_consent_key(MIC_NON_PACKAGED, false)
        .or_else(|| find_active_in_consent_key(MIC_ROOT, true))
}

fn find_active_in_consent_key(subkey_path: &str, packaged_root: bool) -> Option<String> {
    let wide_root = to_wide_null(subkey_path);
    let mut root_key: HKEY = ptr::null_mut();

    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            wide_root.as_ptr(),
            0,
            KEY_READ,
            &mut root_key,
        )
    };
    if status != ERROR_SUCCESS || root_key.is_null() {
        return None;
    }

    let start_name = to_wide_null("LastUsedTimeStart");
    let stop_name = to_wide_null("LastUsedTimeStop");
    let mut name_buf = vec![0u16; 512];
    let mut index: u32 = 0;
    let mut found: Option<String> = None;

    loop {
        let mut name_len = name_buf.len() as u32;
        let enum_status = unsafe {
            RegEnumKeyExW(
                root_key,
                index,
                name_buf.as_mut_ptr(),
                &mut name_len,
                ptr::null(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if enum_status == ERROR_NO_MORE_ITEMS {
            break;
        }
        index = index.wrapping_add(1);
        if enum_status != ERROR_SUCCESS {
            continue;
        }

        let sub_slice = &name_buf[..(name_len as usize).min(name_buf.len())];
        let sub_name = String::from_utf16_lossy(sub_slice);
        if packaged_root && sub_name.eq_ignore_ascii_case("NonPackaged") {
            continue;
        }

        let mut sub_z = Vec::with_capacity(sub_slice.len() + 1);
        sub_z.extend_from_slice(sub_slice);
        sub_z.push(0);

        let start = read_qword(root_key, sub_z.as_ptr(), start_name.as_ptr());
        let stop = read_qword(root_key, sub_z.as_ptr(), stop_name.as_ptr());
        if start.unwrap_or(0) > 0 && stop == Some(0) {
            found = if packaged_root {
                decode_packaged_app(&sub_name)
            } else {
                decode_non_packaged_app(&sub_name)
            };
            break;
        }
    }

    unsafe {
        RegCloseKey(root_key);
    }
    found
}

fn read_qword(parent: HKEY, subkey: *const u16, value_name: *const u16) -> Option<u64> {
    let mut value: u64 = 0;
    let mut size: u32 = std::mem::size_of::<u64>() as u32;
    let status = unsafe {
        RegGetValueW(
            parent,
            subkey,
            value_name,
            RRF_RT_REG_QWORD,
            ptr::null_mut(),
            (&mut value as *mut u64).cast(),
            &mut size,
        )
    };
    if status == ERROR_SUCCESS && size == std::mem::size_of::<u64>() as u32 {
        Some(value)
    } else {
        None
    }
}

/// Decodes a `#`-separated Windows ConsentStore\microphone\NonPackaged subkey name
/// (e.g., `C:#Users#alex#AppData#Roaming#Zoom#bin#Zoom.exe`) into `"Zoom.exe"`.
fn decode_non_packaged_app(subkey: &str) -> Option<String> {
    let last = subkey
        .rsplit(['#', '\\', '/'])
        .find(|seg| !seg.trim().is_empty())?
        .trim();
    if last.is_empty() {
        None
    } else {
        Some(last.to_string())
    }
}

/// Extracts a concise readable app name from a packaged AppUserModelID/PFN subkey.
fn decode_packaged_app(subkey: &str) -> Option<String> {
    let trimmed = subkey.trim();
    if trimmed.is_empty() {
        return None;
    }
    let before_hash = trimmed
        .rsplit_once('_')
        .map(|(head, _)| head)
        .unwrap_or(trimmed)
        .trim();
    if before_hash.is_empty() {
        None
    } else {
        Some(before_hash.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_non_packaged_hash_separated_paths_to_basename() {
        assert_eq!(
            decode_non_packaged_app("C:#Users#alex#AppData#Roaming#Zoom#bin#Zoom.exe").as_deref(),
            Some("Zoom.exe")
        );
        assert_eq!(
            decode_non_packaged_app("D:#Apps#Discord#Discord.exe").as_deref(),
            Some("Discord.exe")
        );
        assert_eq!(decode_non_packaged_app("###"), None);
    }

    #[test]
    fn decodes_packaged_app_family_names_cleanly() {
        assert_eq!(
            decode_packaged_app("MSTeams_8wekyb3d8bbwe").as_deref(),
            Some("MSTeams")
        );
        assert_eq!(
            decode_packaged_app("Microsoft.WindowsCamera_8wekyb3d8bbwe").as_deref(),
            Some("Microsoft.WindowsCamera")
        );
        assert_eq!(
            decode_packaged_app("My_Custom_App_8wekyb3d8bbwe").as_deref(),
            Some("My_Custom_App")
        );
        assert_eq!(decode_packaged_app(""), None);
    }
}
