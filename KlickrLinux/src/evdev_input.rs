use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use evdev::{Device, InputEventKind, Key};

use klickr::config::AppConfig;
use klickr::keygroup::{KeyEventDecision, KeyGroup, KeyPhase, KeyStateTracker};
use klickr::velocity::{VelocityClassifier, VelocityResult, VelocityTier};

use crate::evdev_map::evdev_to_vk;
use crate::hotkey::MuteHotkeyTracker;
use crate::{AppState, AppStatus};

const DEV_INPUT_DIR: &str = "/dev/input";
const SCAN_INTERVAL: Duration = Duration::from_secs(2);

pub struct TrackerState {
    keys: KeyStateTracker,
    velocity: VelocityClassifier,
    hotkey: MuteHotkeyTracker,
    active_velocities: HashMap<u16, VelocityResult>,
}

impl TrackerState {
    fn new() -> Self {
        Self {
            keys: KeyStateTracker::new(),
            velocity: VelocityClassifier::default(),
            hotkey: MuteHotkeyTracker::new(),
            active_velocities: HashMap::new(),
        }
    }

    fn reset_typing_state(&mut self) {
        self.keys.reset();
        self.velocity.reset();
        self.active_velocities.clear();
    }
}

pub type SharedTracker = Arc<Mutex<TrackerState>>;

/// Strictly read-only Linux `evdev` keyboard listener with USB hot-plug polling.
///
/// Opens `/dev/input/event*` devices via `Device::open` and NEVER calls `grab()`,
/// so keystrokes always pass untouched to Wayland/X11 compositors. Never logs
/// characters, key names, or typing contents.
pub struct EvdevMonitor {
    stop_flag: Arc<AtomicBool>,
    wake_signal: Arc<(Mutex<bool>, Condvar)>,
    tracker: SharedTracker,
    scanner_handle: Option<JoinHandle<()>>,
}

impl EvdevMonitor {
    pub fn start(state: Arc<AppState>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let wake_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let tracker = Arc::new(Mutex::new(TrackerState::new()));
        let active_paths: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));

        let thread_stop = Arc::clone(&stop_flag);
        let thread_wake = Arc::clone(&wake_signal);
        let thread_tracker = Arc::clone(&tracker);

        let scanner_handle = thread::Builder::new()
            .name("klickr-evdev-scan".to_string())
            .spawn(move || {
                scanner_loop(state, thread_stop, thread_wake, thread_tracker, active_paths);
            })
            .ok();

        Self {
            stop_flag,
            wake_signal,
            tracker,
            scanner_handle,
        }
    }

    pub fn tracker(&self) -> SharedTracker {
        Arc::clone(&self.tracker)
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, cvar) = &*self.wake_signal;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.scanner_handle.take() {
            let _ = handle.join();
        }
        // Per-device reader threads block in kernel read() for 0.0% idle CPU and
        // exit on the next event or immediately when the process terminates.
    }
}

impl Drop for EvdevMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Resets held-key tracking, remembered velocities, and cadence EWMA without clearing hotkey modifiers.
pub fn reset_keys(tracker: &SharedTracker) {
    if let Ok(mut guard) = tracker.lock() {
        guard.reset_typing_state();
    }
}

fn is_event_node(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .map_or(false, |name| {
            name.starts_with("event")
                && name.len() > 5
                && name[5..].bytes().all(|b| b.is_ascii_digit())
        })
}

fn is_keyboard_device(device: &Device) -> bool {
    device.supported_keys().map_or(false, |keys| {
        keys.contains(Key::KEY_A) && keys.contains(Key::KEY_ENTER)
    })
}

fn scanner_loop(
    state: Arc<AppState>,
    stop_flag: Arc<AtomicBool>,
    wake_signal: Arc<(Mutex<bool>, Condvar)>,
    tracker: SharedTracker,
    active_paths: Arc<Mutex<HashSet<PathBuf>>>,
) {
    let mut warned_permission = false;

    while !stop_flag.load(Ordering::Acquire) {
        let mut denied_count = 0usize;

        if let Ok(entries) = fs::read_dir(DEV_INPUT_DIR) {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| is_event_node(p))
                .collect();
            paths.sort();

            for path in paths {
                if stop_flag.load(Ordering::Acquire) {
                    return;
                }
                let already_active = active_paths
                    .lock()
                    .map(|set| set.contains(&path))
                    .unwrap_or(false);
                if already_active {
                    continue;
                }

                match Device::open(&path) {
                    Ok(device) => {
                        if !is_keyboard_device(&device) {
                            continue;
                        }
                        if let Ok(mut set) = active_paths.lock() {
                            if !set.insert(path.clone()) {
                                continue;
                            }
                        } else {
                            continue;
                        }

                        eprintln!("[klickr] Listening on {} (read-only)", path.display());
                        warned_permission = false;

                        let r_state = Arc::clone(&state);
                        let r_stop = Arc::clone(&stop_flag);
                        let r_tracker = Arc::clone(&tracker);
                        let r_active = Arc::clone(&active_paths);
                        let path_for_cleanup = path.clone();
                        let r_path = path;

                        let spawn_res = thread::Builder::new()
                            .name("klickr-evdev-read".to_string())
                            .spawn(move || {
                                reader_loop(device, r_path, r_state, r_stop, r_tracker, r_active);
                            });
                        if let Err(err) = spawn_res {
                            if let Ok(mut set) = active_paths.lock() {
                                set.remove(&path_for_cleanup);
                            }
                            eprintln!("[klickr] Failed to spawn evdev reader thread: {err}");
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                        denied_count += 1;
                    }
                    Err(_) => {}
                }
            }
        }

        let active_count = active_paths.lock().map(|s| s.len()).unwrap_or(0);
        if active_count == 0 && denied_count > 0 && !warned_permission {
            eprintln!(
                "[klickr] Permission denied reading /dev/input/event* devices.\n\
                 Add your user to the `input` group and log out/in (or reboot):\n\
                 \n  sudo usermod -aG input \"$USER\"\n\
                 \nRetrying automatically every 2 seconds..."
            );
            warned_permission = true;
        } else if active_count > 0 {
            warned_permission = false;
        }

        let (lock, cvar) = &*wake_signal;
        if let Ok(guard) = lock.lock() {
            if !*guard && !stop_flag.load(Ordering::Acquire) {
                let _ = cvar.wait_timeout(guard, SCAN_INTERVAL);
            }
        }
    }
}

fn reader_loop(
    mut device: Device,
    path: PathBuf,
    state: Arc<AppState>,
    stop_flag: Arc<AtomicBool>,
    tracker: SharedTracker,
    active_paths: Arc<Mutex<HashSet<PathBuf>>>,
) {
    loop {
        if stop_flag.load(Ordering::Acquire) {
            break;
        }
        match device.fetch_events() {
            Ok(events) => {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                for ev in events {
                    if let InputEventKind::Key(_) = ev.kind() {
                        let (is_down, is_repeat) = match ev.value() {
                            0 => (false, false),
                            1 => (true, false),
                            2 => (true, true),
                            _ => continue,
                        };
                        handle_key_event(&state, &tracker, ev.code(), is_down, is_repeat);
                    }
                }
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
            }
            Err(_) => {
                // Device disconnected (e.g. ENODEV on USB unplug).
                break;
            }
        }
    }

    if let Ok(mut set) = active_paths.lock() {
        set.remove(&path);
    }
    if !stop_flag.load(Ordering::Acquire) {
        eprintln!("[klickr] Input device disconnected: {}", path.display());
    }
}

fn handle_key_event(
    state: &Arc<AppState>,
    tracker: &SharedTracker,
    evdev_code: u16,
    is_down: bool,
    is_repeat: bool,
) {
    let Some(vk_code) = evdev_to_vk(evdev_code) else {
        return;
    };

    let cfg = state.config_snapshot();
    let Ok(mut guard) = tracker.lock() else {
        return;
    };

    // Always track Ctrl+Shift+M modifier state so the hotkey can both mute and unmute.
    let hotkey_triggered = guard.hotkey.process(vk_code, is_down, is_repeat);
    if cfg.hotkey_enabled && hotkey_triggered {
        let target_enabled = !cfg.is_enabled;
        if !target_enabled {
            guard.reset_typing_state();
        }
        drop(guard);

        let next_cfg = state.toggle_enabled_from_disk(target_enabled);
        if !next_cfg.is_enabled {
            state.set_status(AppStatus::Muted);
            eprintln!("[klickr] Muted");
        } else if next_cfg.auto_mute_on_mic && state.is_mic_active() {
            state.set_status(AppStatus::MicActive);
            eprintln!("[klickr] Active (paused while mic is active)");
        } else {
            state.set_status(AppStatus::Active);
            eprintln!("[klickr] Active");
        }
        return;
    }

    if !cfg.is_enabled {
        guard.reset_typing_state();
        drop(guard);
        state.set_status(AppStatus::Muted);
        return;
    }

    if cfg.auto_mute_on_mic && state.is_mic_active() {
        guard.reset_typing_state();
        drop(guard);
        state.set_status(AppStatus::MicActive);
        return;
    }

    let now_sec = state.uptime_seconds();
    let Some((decision, vel)) =
        classify_key_decision(&mut guard, vk_code, is_down, is_repeat, now_sec, &cfg)
    else {
        return;
    };
    drop(guard);

    state.set_status(AppStatus::Active);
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

/// Classifies velocity strictly on non-repeat, non-modifier `KeyPhase::Press` events and reuses
/// the remembered velocity for `KeyPhase::Release` so key-up, modifier, and repeat events never
/// distort cadence EWMA.
fn classify_key_decision(
    guard: &mut TrackerState,
    vk_code: u16,
    is_down: bool,
    is_repeat: bool,
    now_sec: f64,
    cfg: &AppConfig,
) -> Option<(KeyEventDecision, VelocityResult)> {
    if is_repeat && !cfg.play_key_repeat {
        return None;
    }

    let decision = if is_down {
        guard
            .keys
            .handle_key_down(vk_code, cfg.play_modifier_keys, cfg.play_key_repeat)?
    } else {
        guard
            .keys
            .handle_key_up(vk_code, cfg.play_modifier_keys, cfg.release_enabled)?
    };

    match decision.phase {
        KeyPhase::Press => {
            if !decision.should_play {
                return None;
            }
            let vel = if is_repeat || decision.is_repeat {
                guard
                    .active_velocities
                    .get(&vk_code)
                    .copied()
                    .unwrap_or(VelocityResult {
                        tier: VelocityTier::Medium,
                        volume_multiplier: 0.72,
                    })
            } else if decision.group == KeyGroup::Modifier {
                VelocityClassifier::default().classify(
                    now_sec,
                    decision.group,
                    cfg.velocity_mode,
                    cfg.sensitivity,
                )
            } else {
                guard.velocity.classify(
                    now_sec,
                    decision.group,
                    cfg.velocity_mode,
                    cfg.sensitivity,
                )
            };
            if !is_repeat && !decision.is_repeat {
                guard.active_velocities.insert(vk_code, vel);
            }
            Some((decision, vel))
        }
        KeyPhase::Release => {
            let remembered = guard.active_velocities.remove(&vk_code);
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

/// Summary of `/dev/input/event*` readability and group membership for `--doctor`.
pub struct InputDoctorReport {
    pub total_nodes: usize,
    pub readable_nodes: usize,
    pub denied_nodes: usize,
    pub keyboard_devices: usize,
    pub in_input_group: bool,
}

pub fn doctor_report() -> InputDoctorReport {
    let mut total_nodes = 0usize;
    let mut readable_nodes = 0usize;
    let mut denied_nodes = 0usize;
    let mut keyboard_devices = 0usize;

    if let Ok(entries) = fs::read_dir(DEV_INPUT_DIR) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_event_node(&path) {
                continue;
            }
            total_nodes += 1;
            match Device::open(&path) {
                Ok(device) => {
                    readable_nodes += 1;
                    if is_keyboard_device(&device) {
                        keyboard_devices += 1;
                    }
                }
                Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                    denied_nodes += 1;
                }
                Err(_) => {}
            }
        }
    }

    InputDoctorReport {
        total_nodes,
        readable_nodes,
        denied_nodes,
        keyboard_devices,
        in_input_group: current_user_in_input_group(),
    }
}

fn current_user_in_input_group() -> bool {
    let Ok(output) = Command::new("id").arg("-nG").output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .any(|g| g == "input")
}

#[cfg(test)]
mod tests {
    use super::*;
    use klickr::keygroup::vk;

    #[test]
    fn key_up_reuses_press_velocity_and_does_not_mutate_ewma() {
        let mut guard = TrackerState::new();
        let mut cfg = AppConfig::default();
        cfg.release_enabled = true;

        let (_, press_a) = classify_key_decision(&mut guard, vk::A, true, false, 1.00, &cfg)
            .expect("press A");
        let (_, press_s) = classify_key_decision(&mut guard, vk::S, true, false, 1.08, &cfg)
            .expect("press S");
        let ewma_after_presses = guard.velocity.ewma_interval();

        let (rel_a_dec, rel_a_vel) =
            classify_key_decision(&mut guard, vk::A, false, false, 1.90, &cfg)
                .expect("release A");
        let (rel_s_dec, rel_s_vel) =
            classify_key_decision(&mut guard, vk::S, false, false, 2.50, &cfg)
                .expect("release S");

        assert_eq!(rel_a_dec.phase, KeyPhase::Release);
        assert_eq!(rel_s_dec.phase, KeyPhase::Release);
        assert_eq!(rel_a_vel, press_a);
        assert_eq!(rel_s_vel, press_s);
        assert!(
            (guard.velocity.ewma_interval() - ewma_after_presses).abs() < 1e-12,
            "key-up must not distort cadence EWMA"
        );
    }

    #[test]
    fn modifier_and_repeat_do_not_mutate_ewma() {
        let mut guard = TrackerState::new();
        let mut cfg = AppConfig::default();
        cfg.play_modifier_keys = true;
        cfg.play_key_repeat = true;
        cfg.release_enabled = true;

        let (_, press_a) = classify_key_decision(&mut guard, vk::A, true, false, 1.00, &cfg)
            .expect("press A");
        let (_, _) = classify_key_decision(&mut guard, vk::S, true, false, 1.12, &cfg)
            .expect("press S");
        let ewma_before = guard.velocity.ewma_interval();

        let (rep_dec, rep_vel) =
            classify_key_decision(&mut guard, vk::A, true, true, 1.60, &cfg)
                .expect("repeat A when enabled");
        assert!(rep_dec.is_repeat);
        assert_eq!(rep_vel, press_a);
        assert!((guard.velocity.ewma_interval() - ewma_before).abs() < 1e-12);

        let (mod_press, mod_vel) =
            classify_key_decision(&mut guard, vk::LSHIFT, true, false, 2.00, &cfg)
                .expect("modifier press");
        assert_eq!(mod_press.group, KeyGroup::Modifier);
        assert!((guard.velocity.ewma_interval() - ewma_before).abs() < 1e-12);

        let (mod_rel, mod_rel_vel) =
            classify_key_decision(&mut guard, vk::LSHIFT, false, false, 2.25, &cfg)
                .expect("modifier release");
        assert_eq!(mod_rel.phase, KeyPhase::Release);
        assert_eq!(mod_rel_vel, mod_vel);
        assert!((guard.velocity.ewma_interval() - ewma_before).abs() < 1e-12);

        cfg.play_key_repeat = false;
        assert!(classify_key_decision(&mut guard, vk::A, true, true, 2.30, &cfg).is_none());
        assert!((guard.velocity.ewma_interval() - ewma_before).abs() < 1e-12);
    }
}
