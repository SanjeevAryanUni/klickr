use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    RRF_RT_REG_QWORD,
};

const MIC_ROOT: &str =
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";
const MIC_NON_PACKAGED: &str =
    "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone\\NonPackaged";
const POLL_INTERVAL: Duration = Duration::from_millis(1500);

/// Read-only Windows microphone activity monitor.
/// Checks `ConsentStore\microphone` and `\NonPackaged` registry entries for
/// `LastUsedTimeStart > 0 && LastUsedTimeStop == 0`. Never requests mic permission
/// and never records audio.
pub struct MicMonitor {
    stop_flag: Arc<AtomicBool>,
    wake: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl MicMonitor {
    pub fn start(
        is_mic_active: Arc<AtomicBool>,
        on_change: Arc<dyn Fn(bool) + Send + Sync>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let wake = Arc::new((Mutex::new(false), Condvar::new()));

        let thread_stop = Arc::clone(&stop_flag);
        let thread_wake = Arc::clone(&wake);

        let handle = thread::Builder::new()
            .name("klickr-mic-monitor".to_string())
            .spawn(move || {
                let mut previous = false;
                while !thread_stop.load(Ordering::Acquire) {
                    let active = is_any_microphone_in_use();
                    if active != previous {
                        previous = active;
                        is_mic_active.store(active, Ordering::Release);
                        on_change(active);
                    }
                    let (lock, cvar) = &*thread_wake;
                    if let Ok(guard) = lock.lock() {
                        if !thread_stop.load(Ordering::Acquire) {
                            let _ = cvar.wait_timeout(guard, POLL_INTERVAL);
                        }
                    }
                }
            })
            .ok();

        Self {
            stop_flag,
            wake,
            handle,
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, cvar) = &*self.wake;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MicMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn is_any_microphone_in_use() -> bool {
    check_consent_key(MIC_ROOT, true) || check_consent_key(MIC_NON_PACKAGED, false)
}

fn check_consent_key(subkey_path: &str, skip_non_packaged: bool) -> bool {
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
        return false;
    }

    let start_name = to_wide_null("LastUsedTimeStart");
    let stop_name = to_wide_null("LastUsedTimeStop");
    let mut name_buf = vec![0u16; 512];
    let mut index: u32 = 0;
    let mut in_use = false;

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

        let sub_slice = &name_buf[..name_len as usize];
        if skip_non_packaged && String::from_utf16_lossy(sub_slice).eq_ignore_ascii_case("NonPackaged") {
            continue;
        }

        let mut sub_z = Vec::with_capacity(sub_slice.len() + 1);
        sub_z.extend_from_slice(sub_slice);
        sub_z.push(0);

        let start = read_qword(root_key, sub_z.as_ptr(), start_name.as_ptr());
        let stop = read_qword(root_key, sub_z.as_ptr(), stop_name.as_ptr());
        if start.unwrap_or(0) > 0 && stop == Some(0) {
            in_use = true;
            break;
        }
    }

    unsafe {
        RegCloseKey(root_key);
    }
    in_use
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
