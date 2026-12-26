use std::collections::HashMap;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetMessageW, GetWindowThreadProcessId,
    PeekMessageW, PostThreadMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    EVENT_SYSTEM_FOREGROUND, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG, PM_NOREMOVE, WH_KEYBOARD_LL,
    WINEVENT_OUTOFCONTEXT, WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use klickr::config::AppConfig;
use klickr::keygroup::{KeyEventDecision, KeyGroup, KeyPhase, KeyStateTracker};
use klickr::velocity::{VelocityClassifier, VelocityResult, VelocityTier};

use crate::state::{AppState, AppStatus};

static HOOK_STATE: OnceLock<Arc<AppState>> = OnceLock::new();
static TRACKER_STATE: OnceLock<Mutex<HookTrackerState>> = OnceLock::new();

struct HookTrackerState {
    tracker: KeyStateTracker,
    classifier: VelocityClassifier,
    active_velocities: HashMap<u16, VelocityResult>,
}

impl HookTrackerState {
    fn new() -> Self {
        Self {
            tracker: KeyStateTracker::new(),
            classifier: VelocityClassifier::default(),
            active_velocities: HashMap::new(),
        }
    }

    fn reset(&mut self) {
        self.tracker.reset();
        self.classifier.reset();
        self.active_velocities.clear();
    }
}

/// Strictly listen-only global low-level keyboard hook (`WH_KEYBOARD_LL`) paired with an
/// asynchronous `EVENT_SYSTEM_FOREGROUND` watcher thread so `WH_KEYBOARD_LL` never blocks on
/// `OpenProcess`/`QueryFullProcessImageNameW`. Always calls `CallNextHookEx` and never logs text.
pub struct KeyboardHook {
    hook_thread_id: Arc<AtomicU32>,
    fg_thread_id: Arc<AtomicU32>,
    hook_handle: Option<JoinHandle<()>>,
    fg_handle: Option<JoinHandle<()>>,
}

impl KeyboardHook {
    pub fn start(state: Arc<AppState>) -> Self {
        let _ = HOOK_STATE.set(Arc::clone(&state));
        let _ = TRACKER_STATE.set(Mutex::new(HookTrackerState::new()));

        let fg_thread_id = Arc::new(AtomicU32::new(0));
        let fg_tid_clone = Arc::clone(&fg_thread_id);
        let (fg_ready_tx, fg_ready_rx) = mpsc::sync_channel::<()>(1);

        let fg_handle = thread::Builder::new()
            .name("klickr-fg-watcher".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                fg_tid_clone.store(tid, Ordering::Release);

                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);
                let _ = fg_ready_tx.send(());

                // Seed the initial foreground process immediately.
                update_foreground_exe_from_hwnd(GetForegroundWindow());

                let win_hook: HWINEVENTHOOK = SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    ptr::null_mut(),
                    Some(win_event_proc),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );

                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                if !win_hook.is_null() {
                    UnhookWinEvent(win_hook);
                }
            })
            .ok();

        let _ = fg_ready_rx.recv();

        let hook_thread_id = Arc::new(AtomicU32::new(0));
        let hook_tid_clone = Arc::clone(&hook_thread_id);
        let (hook_ready_tx, hook_ready_rx) = mpsc::sync_channel::<()>(1);

        let hook_handle = thread::Builder::new()
            .name("klickr-keyboard-hook".to_string())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                hook_tid_clone.store(tid, Ordering::Release);

                // Force creation of the thread message queue before signaling ready.
                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);
                let _ = hook_ready_tx.send(());

                let hmod = GetModuleHandleW(ptr::null());
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0);
                if hook.is_null() {
                    let err = GetLastError();
                    if let Some(st) = HOOK_STATE.get() {
                        st.set_hook_error(Some(format!(
                            "Global keyboard hook failed (Win32 error {})",
                            err
                        )));
                    }
                    return;
                }
                if let Some(st) = HOOK_STATE.get() {
                    st.set_hook_error(None);
                }

                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                UnhookWindowsHookEx(hook);
            })
            .ok();

        let _ = hook_ready_rx.recv();

        Self {
            hook_thread_id,
            fg_thread_id,
            hook_handle,
            fg_handle,
        }
    }

    pub fn stop(&mut self) {
        let hook_tid = self.hook_thread_id.load(Ordering::Acquire);
        if hook_tid != 0 {
            unsafe {
                PostThreadMessageW(hook_tid, WM_QUIT, 0, 0);
            }
        }
        let fg_tid = self.fg_thread_id.load(Ordering::Acquire);
        if fg_tid != 0 {
            unsafe {
                PostThreadMessageW(fg_tid, WM_QUIT, 0, 0);
            }
        }
        if let Some(handle) = self.hook_handle.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.fg_handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for KeyboardHook {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Resets held-key tracker, active velocity map, and cadence EWMA.
pub fn reset_tracker() {
    if let Some(lock) = TRACKER_STATE.get() {
        if let Ok(mut guard) = lock.lock() {
            guard.reset();
        }
    }
}

/// Triggers an isolated synthetic press event for in-popover keyboard testing without `NSBeep`.
pub fn handle_synthetic_popover_key(vk_code: u16) {
    let Some(state) = HOOK_STATE.get() else {
        return;
    };
    let cfg = state.config_snapshot();
    if !cfg.is_enabled {
        return;
    }

    let group = KeyGroup::from_vk(vk_code);
    let now_sec = state.uptime_seconds();
    let vel = if let Some(lock) = TRACKER_STATE.get() {
        if let Ok(mut guard) = lock.lock() {
            guard
                .classifier
                .classify(now_sec, group, cfg.velocity_mode, cfg.sensitivity)
        } else {
            VelocityResult {
                tier: VelocityTier::Medium,
                volume_multiplier: 0.72,
            }
        }
    } else {
        VelocityResult {
            tier: VelocityTier::Medium,
            volume_multiplier: 0.72,
        }
    };

    state.mixer.trigger_key(
        group,
        KeyPhase::Press,
        vel.tier,
        vk_code,
        vel.volume_multiplier,
        &cfg,
        false,
    );
    state.mixer.record_telemetry(
        group,
        KeyPhase::Press,
        vel.tier,
        vel.volume_multiplier,
        now_sec,
    );
    state.request_repaint_if_visible();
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

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _id_thread: u32,
    _event_time: u32,
) {
    if event == EVENT_SYSTEM_FOREGROUND && id_object == 0 {
        update_foreground_exe_from_hwnd(hwnd);
    }
}

fn handle_key_event(vk_code: u16, is_down: bool) {
    let Some(state) = HOOK_STATE.get() else {
        return;
    };

    let cfg = state.config_snapshot();
    if !cfg.is_enabled {
        reset_tracker();
        return;
    }

    if cfg.auto_mute_on_mic && state.is_mic_active() {
        reset_tracker();
        return;
    }

    if state.is_foreground_excluded(&cfg) {
        reset_tracker();
        return;
    }

    let current = state.current_status();
    if current != AppStatus::Active && current != AppStatus::Error {
        state.recompute_status();
    }

    let Some(lock) = TRACKER_STATE.get() else {
        return;
    };
    let now_sec = state.uptime_seconds();
    let result = {
        let Ok(mut guard) = lock.lock() else {
            return;
        };
        classify_key_decision(&mut guard, vk_code, is_down, now_sec, &cfg)
    };

    let Some((decision, vel)) = result else {
        return;
    };

    state.mixer.trigger_key(
        decision.group,
        decision.phase,
        vel.tier,
        vk_code,
        vel.volume_multiplier,
        &cfg,
        false,
    );
    state.mixer.record_telemetry(
        decision.group,
        decision.phase,
        vel.tier,
        vel.volume_multiplier,
        now_sec,
    );
    state.request_repaint_if_visible();
}

/// Classifies velocity strictly on `KeyPhase::Press` and reuses the remembered velocity
/// for `KeyPhase::Release` so key-up timing never distorts cadence EWMA.
fn classify_key_decision(
    state: &mut HookTrackerState,
    vk_code: u16,
    is_down: bool,
    now_sec: f64,
    cfg: &AppConfig,
) -> Option<(KeyEventDecision, VelocityResult)> {
    let decision = if is_down {
        state
            .tracker
            .handle_key_down(vk_code, cfg.play_modifier_keys, cfg.play_key_repeat)?
    } else {
        state
            .tracker
            .handle_key_up(vk_code, cfg.play_modifier_keys, cfg.release_enabled)?
    };

    match decision.phase {
        KeyPhase::Press => {
            if !decision.should_play {
                return None;
            }
            let vel = state.classifier.classify(
                now_sec,
                decision.group,
                cfg.velocity_mode,
                cfg.sensitivity,
            );
            state.active_velocities.insert(vk_code, vel);
            Some((decision, vel))
        }
        KeyPhase::Release => {
            let remembered = state.active_velocities.remove(&vk_code);
            if !decision.should_play {
                return None;
            }
            let vel = remembered.unwrap_or(VelocityResult {
                tier: VelocityTier::Medium,
                volume_multiplier: 0.72,
            });
            Some((decision, vel))
        }
    }
}

fn update_foreground_exe_from_hwnd(hwnd: HWND) {
    let Some(state) = HOOK_STATE.get() else {
        return;
    };
    if hwnd.is_null() {
        state.set_fg_exe_name(String::new());
        return;
    }

    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        state.set_fg_exe_name(String::new());
        return;
    }

    let exe_name = query_process_basename(pid).unwrap_or_default();
    state.set_fg_exe_name(exe_name);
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

    let full = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
    let base = full.rsplit(['\\', '/']).next().unwrap_or(&full).trim();
    if base.is_empty() {
        None
    } else {
        Some(base.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use klickr::keygroup::vk;

    #[test]
    fn release_reuses_press_velocity_without_updating_cadence_ewma() {
        let mut tracker_state = HookTrackerState::new();
        let cfg = AppConfig::default();

        // Prime first press at t=1.0s (baseline EWMA 0.18).
        let (press1, vel1) = classify_key_decision(&mut tracker_state, vk::A, true, 1.0, &cfg)
            .expect("first press should play");
        assert_eq!(press1.phase, KeyPhase::Press);
        let ewma_after_press1 = tracker_state.classifier.ewma_interval();

        // Release 45ms later must NOT change EWMA and must reuse press1 velocity.
        let (rel1, rel_vel1) =
            classify_key_decision(&mut tracker_state, vk::A, false, 1.045, &cfg)
                .expect("release should play");
        assert_eq!(rel1.phase, KeyPhase::Release);
        assert_eq!(rel_vel1, vel1);
        assert!(
            (tracker_state.classifier.ewma_interval() - ewma_after_press1).abs() < 1e-12,
            "key-up must not mutate cadence EWMA"
        );
        assert!(!tracker_state.active_velocities.contains_key(&vk::A));

        // Second press at t=1.30s computes delta from press1 (0.30s), NOT from release (0.255s).
        let _ = classify_key_decision(&mut tracker_state, vk::S, true, 1.30, &cfg)
            .expect("second press should play");
        let expected_ewma = 0.70 * 0.18 + 0.30 * 0.30;
        assert!(
            (tracker_state.classifier.ewma_interval() - expected_ewma).abs() < 1e-9,
            "expected EWMA {expected_ewma}, got {}",
            tracker_state.classifier.ewma_interval()
        );
    }

    #[test]
    fn disabled_release_still_evicts_remembered_press_velocity() {
        let mut tracker_state = HookTrackerState::new();
        let cfg = AppConfig {
            release_enabled: false,
            ..AppConfig::default()
        };

        assert!(classify_key_decision(&mut tracker_state, vk::D, true, 2.0, &cfg).is_some());
        assert!(tracker_state.active_velocities.contains_key(&vk::D));
        assert!(classify_key_decision(&mut tracker_state, vk::D, false, 2.08, &cfg).is_none());
        assert!(!tracker_state.active_velocities.contains_key(&vk::D));
    }
}
