use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{CloseHandle, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use klickr::keygroup::KeyStateTracker;
use klickr::velocity::VelocityClassifier;

use crate::{AppState, AppStatus};

static HOOK_STATE: OnceLock<Arc<AppState>> = OnceLock::new();
static LAST_FG_PID: OnceLock<std::sync::Mutex<(u32, String)>> = OnceLock::new();
static TRACKER_STATE: OnceLock<std::sync::Mutex<(KeyStateTracker, VelocityClassifier)>> =
    OnceLock::new();

/// Strictly listen-only global low-level keyboard hook (`WH_KEYBOARD_LL`).
/// Always calls `CallNextHookEx`, never modifies events, and never logs characters.
pub struct KeyboardHook {
    thread_id: Arc<AtomicU32>,
    handle: Option<JoinHandle<()>>,
}

impl KeyboardHook {
    pub fn start(state: Arc<AppState>) -> Self {
        let _ = HOOK_STATE.set(state);
        let _ = LAST_FG_PID.set(std::sync::Mutex::new((0, String::new())));
        let _ = TRACKER_STATE.set(std::sync::Mutex::new((
            KeyStateTracker::new(),
            VelocityClassifier::default(),
        )));

        let thread_id = Arc::new(AtomicU32::new(0));
        let thread_id_clone = Arc::clone(&thread_id);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<()>(1);

        let handle = thread::Builder::new()
            .name("klickr-keyboard-hook".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                thread_id_clone.store(tid, Ordering::Release);

                // Force creation of the thread message queue before signaling ready.
                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);
                let _ = ready_tx.send(());

                let hmod = GetModuleHandleW(ptr::null());
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0);
                if hook.is_null() {
                    return;
                }

                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                UnhookWindowsHookEx(hook);
            })
            .ok();

        let _ = ready_rx.recv();

        Self { thread_id, handle }
    }

    pub fn stop(&mut self) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                PostThreadMessageW(tid, WM_QUIT, 0, 0);
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Resets held-key tracker and cadence EWMA (used when muting or pausing).
pub fn reset_tracker() {
    if let Some(lock) = TRACKER_STATE.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.0.reset();
            guard.1.reset();
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        let info = &*(lparam as *const KBDLLHOOKSTRUCT);
        // Ignore software-injected events to prevent auto-type password exposure and feedback loops.
        if (info.flags & LLKHF_INJECTED) == 0 {
            let msg = wparam as u32;
            let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;
            if is_down || is_up {
                handle_key_event(info.vkCode as u16, is_down);
            }
        }
    }
    CallNextHookEx(ptr::null_mut(), code, wparam, lparam)
}

fn handle_key_event(vk_code: u16, is_down: bool) {
    let Some(state) = HOOK_STATE.get() else {
        return;
    };

    let cfg = state.config_snapshot();
    if !cfg.is_enabled {
        reset_tracker();
        state.set_status(AppStatus::Muted);
        return;
    }

    if cfg.auto_mute_on_mic && state.is_mic_active() {
        reset_tracker();
        state.set_status(AppStatus::MicActive);
        return;
    }

    if !cfg.excluded_exes.is_empty() {
        let fg_exe = foreground_exe_name();
        if cfg.is_excluded_exe(&fg_exe) {
            reset_tracker();
            state.set_status(AppStatus::ExcludedApp);
            return;
        }
    }

    state.set_status(AppStatus::Active);

    let Some(lock) = TRACKER_STATE.get() else {
        return;
    };
    let Ok(mut guard) = lock.lock() else {
        return;
    };

    let (tracker, classifier) = &mut *guard;
    let decision = if is_down {
        tracker.handle_key_down(vk_code, cfg.play_modifier_keys, cfg.play_key_repeat)
    } else {
        tracker.handle_key_up(vk_code, cfg.play_modifier_keys, cfg.release_enabled)
    };

    let Some(decision) = decision else {
        return;
    };
    if !decision.should_play {
        return;
    }

    let now_sec = state.uptime_seconds();
    let vel = classifier.classify(now_sec, decision.group, cfg.velocity_mode, cfg.sensitivity);
    drop(guard);

    state.mixer.trigger_key(
        decision.group,
        decision.phase,
        vel.tier,
        vk_code,
        vel.volume_multiplier,
        &cfg,
        false,
    );
}

fn foreground_exe_name() -> String {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return String::new();
    }

    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        return String::new();
    }

    if let Some(cache) = LAST_FG_PID.get() {
        if let Ok(guard) = cache.lock() {
            if guard.0 == pid {
                return guard.1.clone();
            }
        }
    }

    let exe_name = query_process_basename(pid).unwrap_or_default();

    if let Some(cache) = LAST_FG_PID.get() {
        if let Ok(mut guard) = cache.lock() {
            guard.0 = pid;
            guard.1 = exe_name.clone();
        }
    }

    exe_name
}

fn query_process_basename(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }

    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    unsafe {
        CloseHandle(handle);
    }
    if ok == 0 || len == 0 {
        return None;
    }

    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let base = full.rsplit(['\\', '/']).next().unwrap_or(&full);
    Some(base.to_ascii_lowercase())
}
