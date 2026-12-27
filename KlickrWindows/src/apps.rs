use std::collections::HashSet;

use windows_sys::Win32::Foundation::{CloseHandle, BOOL, HWND, LPARAM};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningApp {
    pub exe_name: String,
    pub title: String,
}

struct EnumContext {
    self_pid: u32,
    seen_exes: HashSet<String>,
    apps: Vec<RunningApp>,
}

/// Enumerates visible top-level desktop applications deduped case-insensitively by `.exe` name.
pub fn running_apps() -> Vec<RunningApp> {
    let mut ctx = EnumContext {
        self_pid: unsafe { GetCurrentProcessId() },
        seen_exes: HashSet::new(),
        apps: Vec::new(),
    };

    unsafe {
        // SAFETY: `enum_window_proc` reads `ctx` synchronously on this thread for the duration of `EnumWindows`.
        EnumWindows(
            Some(enum_window_proc),
            &mut ctx as *mut EnumContext as LPARAM,
        );
    }

    ctx.apps.sort_by(|a, b| {
        a.exe_name
            .to_ascii_lowercase()
            .cmp(&b.exe_name.to_ascii_lowercase())
    });
    ctx.apps
}

unsafe extern "system" fn enum_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    if hwnd.is_null() || lparam == 0 {
        return 1;
    }
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let mut cloaked: u32 = 0;
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        (&mut cloaked as *mut u32).cast(),
        std::mem::size_of::<u32>() as u32,
    );
    if hr == 0 && cloaked != 0 {
        return 1;
    }

    let title_len = GetWindowTextLengthW(hwnd);
    if title_len <= 0 {
        return 1;
    }

    let mut title_buf = vec![0u16; (title_len as usize).saturating_add(1)];
    let copied = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
    if copied <= 0 {
        return 1;
    }
    let title = String::from_utf16_lossy(&title_buf[..(copied as usize).min(title_buf.len())])
        .trim()
        .to_string();
    if title.is_empty() {
        return 1;
    }

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    // SAFETY: `lparam` points to the live `EnumContext` stack local in `running_apps`.
    let ctx = &mut *(lparam as *mut EnumContext);
    if pid == 0 || pid == ctx.self_pid {
        return 1;
    }

    let Some(exe_name) = query_process_basename(pid) else {
        return 1;
    };
    if exe_name.is_empty() || exe_name.eq_ignore_ascii_case("klickr.exe") {
        return 1;
    }

    let key = exe_name.to_ascii_lowercase();
    if ctx.seen_exes.insert(key) {
        ctx.apps.push(RunningApp { exe_name, title });
    }

    1
}

/// Queries the executable basename (e.g. `"discord.exe"`) for `pid` without requiring full access.
pub(crate) fn query_process_basename(pid: u32) -> Option<String> {
    // SAFETY: `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION` returns null or an owned process handle.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }

    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `handle` is valid and `buf` has capacity `len` UTF-16 code units; `CloseHandle` frees `handle`.
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 || len == 0 {
        return None;
    }

    let full = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
    let base = full.rsplit(['\\', '/']).next().unwrap_or(&full).trim();
    if base.is_empty() {
        None
    } else {
        Some(base.to_string())
    }
}
