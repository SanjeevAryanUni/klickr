use std::collections::HashMap;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};

use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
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

use crate::apps::query_process_basename;
use crate::state::{AppState, AppStatus};

/// Replaceable (not `OnceLock`) so restarting the hook with a new `AppState`
/// actually takes effect instead of silently keeping the first instance
/// forever. Callbacks clone the `Arc` under a brief read lock, then work
/// lock-free on the snapshot.
static HOOK_STATE: RwLock<Option<Arc<AppState>>> = RwLock::new(None);
static TRACKER_STATE: RwLock<Option<Arc<Mutex<HookTrackerState>>>> = RwLock::new(None);
static TRACKER_NONEMPTY: AtomicBool = AtomicBool::new(false);

fn hook_state() -> Option<Arc<AppState>> {
    HOOK_STATE.read().ok().and_then(|g| g.clone())
}

fn tracker_state() -> Option<Arc<Mutex<HookTrackerState>>> {
    TRACKER_STATE.read().ok().and_then(|g| g.clone())
}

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
    state: Arc<AppState>,
    tracker: Arc<Mutex<HookTrackerState>>,
    hook_thread_id: Arc<AtomicU32>,
    fg_thread_id: Arc<AtomicU32>,
    hook_handle: Option<JoinHandle<()>>,
    fg_handle: Option<JoinHandle<()>>,
}

impl KeyboardHook {
    pub fn start(state: Arc<AppState>) -> Self {
        // A fresh tracker per start: held keys/EWMA from a previous hook
        // instance must never leak into the new one.
        let tracker = Arc::new(Mutex::new(HookTrackerState::new()));
        if let Ok(mut guard) = HOOK_STATE.write() {
            *guard = Some(Arc::clone(&state));
        }
        if let Ok(mut guard) = TRACKER_STATE.write() {
            *guard = Some(Arc::clone(&tracker));
        }

        let fg_thread_id = Arc::new(AtomicU32::new(0));
        let fg_tid_clone = Arc::clone(&fg_thread_id);
        let (fg_ready_tx, fg_ready_rx) = mpsc::sync_channel::<()>(1);

        let fg_handle = thread::Builder::new()
            .name("klickr-fg-watcher".to_string())
            .spawn(move || unsafe {
                // SAFETY: Runs WinEvent hook message pump strictly on this dedicated thread and unhooks before exit.
                let tid = GetCurrentThreadId();
                fg_tid_clone.store(tid, Ordering::Release);

                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);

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
                let _ = fg_ready_tx.send(());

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
                // SAFETY: Installs listen-only `WH_KEYBOARD_LL` on this thread's message loop and unhooks before exit.
                let tid = GetCurrentThreadId();
                hook_tid_clone.store(tid, Ordering::Release);

                // Force creation of the thread message queue before installing the hook.
                let mut msg: MSG = std::mem::zeroed();
                PeekMessageW(&mut msg, ptr::null_mut(), 0, 0, PM_NOREMOVE);

                let hmod = GetModuleHandleW(ptr::null());
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), hmod, 0);
                if hook.is_null() {
                    let err = GetLastError();
                    if let Some(st) = hook_state() {
                        st.set_hook_error(Some(format!(
                            "Global keyboard hook failed (Win32 error {})",
                            err
                        )));
                    }
                    let _ = hook_ready_tx.send(());
                    return;
                }
                if let Some(st) = hook_state() {
                    st.set_hook_error(None);
                }
                let _ = hook_ready_tx.send(());

                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }

                UnhookWindowsHookEx(hook);
            })
            .ok();

        let _ = hook_ready_rx.recv();

        Self {
            state,
            tracker,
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
        // Clear the globals only if they still point at *this* instance, so
        // stopping an old hook never unregisters a newer one.
        if let Ok(mut guard) = HOOK_STATE.write() {
            if guard
                .as_ref()
                .map(|current| Arc::ptr_eq(current, &self.state))
                .unwrap_or(false)
            {
                *guard = None;
            }
        }
        if let Ok(mut guard) = TRACKER_STATE.write() {
            if guard
                .as_ref()
                .map(|current| Arc::ptr_eq(current, &self.tracker))
                .unwrap_or(false)
            {
                *guard = None;
            }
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
    if !TRACKER_NONEMPTY.swap(false, Ordering::AcqRel) {
        return;
    }
    if let Some(lock) = tracker_state() {
        if let Ok(mut guard) = lock.lock() {
            guard.reset();
        }
    }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        // SAFETY: Windows guarantees `lparam` points to a valid `KBDLLHOOKSTRUCT` when `code >= 0`.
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
    let Some(state) = hook_state() else {
        return;
    };

    // Fast path: check cached AtomicBools first so muted/mic-paused/excluded keystrokes
    // perform zero AppConfig/Vec<String> clones and zero RwLock reads.
    if state.is_hook_paused() || state.is_fg_excluded_cached() {
        reset_tracker();
        return;
    }

    // Arc snapshot: no AppConfig/String/Vec clone on the hook callback.
    let cfg = state.config_snapshot_arc();
    if !cfg.is_enabled {
        reset_tracker();
        return;
    }

    let current = state.current_status();
    if current != AppStatus::Active && current != AppStatus::Error {
        state.recompute_status();
    }

    let Some(lock) = tracker_state() else {
        return;
    };
    let now_sec = state.uptime_seconds();
    let result = {
        let Ok(mut guard) = lock.lock() else {
            return;
        };
        let res = classify_key_decision(&mut guard, vk_code, is_down, now_sec, &cfg);
        TRACKER_NONEMPTY.store(
            !guard.active_velocities.is_empty() || guard.tracker.has_pressed_keys(),
            Ordering::Release,
        );
        res
    };

    let Some((decision, vel)) = result else {
        return;
    };

    state.mixer.trigger_key_with_time(
        decision.group,
        decision.phase,
        vel.tier,
        vk_code,
        vel.volume_multiplier,
        &cfg,
        false,
        now_sec,
    );
    state.request_repaint_if_visible();
}

/// Classifies velocity strictly on non-repeat, non-modifier `KeyPhase::Press`
/// events (matching the Linux `classify_key_decision` semantics) and reuses the
/// remembered velocity for repeats and `KeyPhase::Release`, so key-up, modifier,
/// and auto-repeat timing never distorts cadence EWMA.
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
            let vel = if decision.is_repeat {
                state
                    .active_velocities
                    .get(&vk_code)
                    .copied()
                    .unwrap_or(VelocityResult {
                        tier: VelocityTier::Medium,
                        volume_multiplier: 0.72,
                    })
            } else if decision.group == KeyGroup::Modifier {
                // Fresh classifier seeded by timestamp: modifier presses get a neutral
                // velocity without feeding the typing-cadence EWMA or repeating identical jitter.
                let seed = (now_sec * 1000.0) as u64 ^ (vk_code as u64).wrapping_mul(0x9E37_79B9);
                VelocityClassifier::new(seed).classify(
                    now_sec,
                    decision.group,
                    cfg.velocity_mode,
                    cfg.sensitivity,
                )
            } else {
                state.classifier.classify(
                    now_sec,
                    decision.group,
                    cfg.velocity_mode,
                    cfg.sensitivity,
                )
            };
            if !decision.is_repeat && vk_code != klickr::keygroup::vk::CAPITAL {
                state.active_velocities.insert(vk_code, vel);
            }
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

fn is_secure_or_lock_exe(exe_name: &str) -> bool {
    let trimmed = exe_name.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("lockapp.exe")
        || trimmed.eq_ignore_ascii_case("winlogon.exe")
        || trimmed.eq_ignore_ascii_case("consent.exe")
}

fn handle_foreground_exe_update(
    exe_name: &str,
    tracker_lock: Option<&Mutex<HookTrackerState>>,
) -> bool {
    if is_secure_or_lock_exe(exe_name) {
        TRACKER_NONEMPTY.store(false, Ordering::Release);
        if let Some(lock) = tracker_lock {
            if let Ok(mut guard) = lock.lock() {
                guard.reset();
            }
        }
        return true;
    }
    false
}

fn update_foreground_exe_from_hwnd(hwnd: HWND) {
    let Some(state) = hook_state() else {
        return;
    };
    if hwnd.is_null() {
        reset_tracker();
        state.set_fg_exe_name(String::new());
        return;
    }

    let mut pid: u32 = 0;
    // SAFETY: `hwnd` is non-null and `pid` is a valid stack out-pointer.
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 {
        reset_tracker();
        state.set_fg_exe_name(String::new());
        return;
    }
    // Ignore Klickr's own window so opening the popover never flips excluded-app state.
    if pid == unsafe { GetCurrentProcessId() } {
        return;
    }

    let Some(exe_name) = query_process_basename(pid) else {
        // Elevated/protected apps (UAC, Admin windows) deny OpenProcess; reset held keys
        // so transitions across Secure Desktop never leave stale presses, while keeping
        // the prior `fg_exe_name` intact.
        reset_tracker();
        return;
    };
    // Clear held keys on Win+L / Ctrl+Alt+Del / UAC Secure Desktop transitions.
    let tracker = tracker_state();
    handle_foreground_exe_update(&exe_name, tracker.as_deref());
    state.set_fg_exe_name(exe_name);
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
        let (rel1, rel_vel1) = classify_key_decision(&mut tracker_state, vk::A, false, 1.045, &cfg)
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

    #[test]
    fn modifier_and_repeat_presses_do_not_mutate_cadence_ewma() {
        let mut tracker_state = HookTrackerState::new();
        let cfg = AppConfig {
            play_modifier_keys: true,
            play_key_repeat: true,
            ..AppConfig::default()
        };

        let (_, press_a) =
            classify_key_decision(&mut tracker_state, vk::A, true, 1.0, &cfg).expect("press A");
        let _ =
            classify_key_decision(&mut tracker_state, vk::S, true, 1.12, &cfg).expect("press S");
        let ewma_before = tracker_state.classifier.ewma_interval();

        // Auto-repeat of a held key reuses its press velocity, EWMA untouched.
        let (repeat, repeat_vel) =
            classify_key_decision(&mut tracker_state, vk::A, true, 1.60, &cfg)
                .expect("repeat A when enabled");
        assert!(repeat.is_repeat);
        assert_eq!(repeat_vel, press_a);
        assert!((tracker_state.classifier.ewma_interval() - ewma_before).abs() < 1e-12);

        // Modifier press/release likewise never feeds the cadence EWMA.
        let (mod_press, mod_vel) =
            classify_key_decision(&mut tracker_state, vk::LSHIFT, true, 2.0, &cfg)
                .expect("modifier press");
        assert_eq!(mod_press.group, KeyGroup::Modifier);
        assert!((tracker_state.classifier.ewma_interval() - ewma_before).abs() < 1e-12);
        let (_, mod_rel_vel) =
            classify_key_decision(&mut tracker_state, vk::LSHIFT, false, 2.25, &cfg)
                .expect("modifier release");
        assert_eq!(mod_rel_vel, mod_vel);
        assert!((tracker_state.classifier.ewma_interval() - ewma_before).abs() < 1e-12);
    }

    #[test]
    fn lockapp_foreground_transition_resets_held_keys_for_clean_unlock() {
        assert!(is_secure_or_lock_exe("lockapp.exe"));
        assert!(is_secure_or_lock_exe("LockApp.exe"));
        assert!(is_secure_or_lock_exe("  LOCKAPP.EXE  "));
        assert!(is_secure_or_lock_exe("winlogon.exe"));
        assert!(is_secure_or_lock_exe("consent.exe"));
        assert!(is_secure_or_lock_exe(""));
        assert!(!is_secure_or_lock_exe("notepad.exe"));

        let cfg = AppConfig::default();
        let lock = Mutex::new(HookTrackerState::new());
        {
            let mut guard = lock.lock().unwrap();
            assert!(classify_key_decision(&mut guard, vk::LWIN, true, 1.0, &cfg).is_some());
            assert!(classify_key_decision(&mut guard, vk::L, true, 1.02, &cfg).is_some());
            assert!(guard.tracker.is_pressed(vk::LWIN));
            assert!(guard.tracker.is_pressed(vk::L));
            assert_eq!(guard.active_velocities.len(), 2);
        }

        // Switching to a normal app must NOT reset held keys.
        assert!(!handle_foreground_exe_update("notepad.exe", Some(&lock)));
        assert!(lock.lock().unwrap().tracker.is_pressed(vk::LWIN));

        // Transitioning to LockApp.exe (Win+L) resets held keys & active velocities.
        assert!(handle_foreground_exe_update("LockApp.exe", Some(&lock)));
        {
            let mut guard = lock.lock().unwrap();
            assert!(!guard.tracker.is_pressed(vk::LWIN));
            assert!(!guard.tracker.is_pressed(vk::L));
            assert!(guard.active_velocities.is_empty());
            assert!(classify_key_decision(&mut guard, vk::L, false, 2.0, &cfg).is_none());
        }
    }
}
