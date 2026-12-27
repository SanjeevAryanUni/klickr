use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use std::os::unix::io::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use evdev::{Device, EventType, InputEventKind, Key};

use klickr::config::AppConfig;
use klickr::keygroup::{vk, KeyEventDecision, KeyGroup, KeyPhase, KeyStateTracker};
use klickr::velocity::{VelocityClassifier, VelocityResult, VelocityTier};

use crate::evdev_map::evdev_to_vk;
use crate::hotkey::MuteHotkeyTracker;
use crate::service::set_fd_nonblocking;
use crate::{AppState, AppStatus};

const DEV_INPUT_DIR: &str = "/dev/input";
const SCAN_INTERVAL: Duration = Duration::from_secs(2);
/// How long a permission-denied or non-keyboard node is skipped before being
/// re-opened. Opening every mouse/denied node every scan is pure waste;
/// 15 s still notices a replugged keyboard or fixed permissions promptly.
const NODE_RECHECK_INTERVAL: Duration = Duration::from_secs(15);
/// Fallback poll cadence only when `pipe2` creation fails (otherwise `libc::poll`
/// blocks with 0 Hz idle wakeups and instant shutdown via the pipe).
const FALLBACK_POLL_INTERVAL: Duration = Duration::from_millis(2);
const SYN_DROPPED: u16 = 3;

/// Reader thread handles with a joinable flag (false = detached fallback).
type ReaderHandles = Arc<Mutex<Vec<(JoinHandle<()>, bool)>>>;

const MOD_LCTRL: u8 = 1 << 0;
const MOD_RCTRL: u8 = 1 << 1;
const MOD_LSHIFT: u8 = 1 << 2;
const MOD_RSHIFT: u8 = 1 << 3;

fn vk_mod_bit(vk_code: u16) -> u8 {
    match vk_code {
        vk::LCONTROL => MOD_LCTRL,
        vk::RCONTROL => MOD_RCTRL,
        vk::LSHIFT => MOD_LSHIFT,
        vk::RSHIFT => MOD_RSHIFT,
        _ => 0,
    }
}

pub struct TrackerState {
    keys: KeyStateTracker,
    velocity: VelocityClassifier,
    hotkey: MuteHotkeyTracker,
    active_velocities: HashMap<u16, VelocityResult>,
    device_keys: HashMap<u64, HashSet<u16>>,
    device_mods: HashMap<u64, u8>,
}

impl TrackerState {
    fn new() -> Self {
        Self {
            keys: KeyStateTracker::new(),
            velocity: VelocityClassifier::default(),
            hotkey: MuteHotkeyTracker::new(),
            active_velocities: HashMap::new(),
            device_keys: HashMap::new(),
            device_mods: HashMap::new(),
        }
    }

    fn reset_typing_state(&mut self) {
        self.keys.reset();
        self.velocity.reset();
        self.active_velocities.clear();
        self.device_keys.clear();
    }

    fn sync_hotkey_from_devices(&mut self) {
        let mut combined = 0u8;
        for bits in self.device_mods.values() {
            combined |= *bits;
        }
        self.hotkey.set_modifiers(
            (combined & MOD_LCTRL) != 0,
            (combined & MOD_RCTRL) != 0,
            (combined & MOD_LSHIFT) != 0,
            (combined & MOD_RSHIFT) != 0,
        );
    }

    fn disconnect_device(&mut self, device_id: u64, no_devices_left: bool) {
        if let Some(released) = self.device_keys.remove(&device_id) {
            for vk_code in released {
                let held_elsewhere = self.device_keys.values().any(|ks| ks.contains(&vk_code));
                if !held_elsewhere {
                    let _ = self.keys.handle_key_up(vk_code, false, false);
                    self.active_velocities.remove(&vk_code);
                }
            }
        }
        self.device_mods.remove(&device_id);
        self.sync_hotkey_from_devices();
        if no_devices_left {
            self.reset_typing_state();
        }
    }

    fn resync_device(&mut self, device_id: u64, held_vks: HashSet<u16>, track_typing: bool) {
        let prev_keys = self.device_keys.remove(&device_id).unwrap_or_default();
        for vk_code in prev_keys {
            if track_typing && held_vks.contains(&vk_code) {
                continue;
            }
            let held_elsewhere = self.device_keys.values().any(|ks| ks.contains(&vk_code));
            if !held_elsewhere {
                let _ = self.keys.handle_key_up(vk_code, false, false);
                self.active_velocities.remove(&vk_code);
            }
        }

        let mut mod_bits = 0u8;
        for &vk_code in &held_vks {
            mod_bits |= vk_mod_bit(vk_code);
            if track_typing && !self.keys.is_pressed(vk_code) {
                // Seed newly held keys silently without firing audio or mutating cadence EWMA.
                let _ = self.keys.handle_key_down(vk_code, false, false);
            }
        }

        if track_typing && !held_vks.is_empty() {
            self.device_keys.insert(device_id, held_vks);
        }
        if mod_bits == 0 {
            self.device_mods.remove(&device_id);
        } else {
            self.device_mods.insert(device_id, mod_bits);
        }
        self.sync_hotkey_from_devices();
    }
}

struct StopPipe {
    read_fd: OwnedFd,
    write_fd: OwnedFd,
    signaled: AtomicBool,
}

impl StopPipe {
    fn new() -> std::io::Result<Self> {
        let mut fds: [libc::c_int; 2] = [0; 2];
        // SAFETY: `fds` is a valid 2-element writable array; pipe2 sets O_CLOEXEC | O_NONBLOCK atomically.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: pipe2 returned two newly owned FDs: [0]=read, [1]=write.
        let (read_fd, write_fd) =
            unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        Ok(Self {
            read_fd,
            write_fd,
            signaled: AtomicBool::new(false),
        })
    }

    fn read_raw_fd(&self) -> RawFd {
        self.read_fd.as_raw_fd()
    }

    fn signal(&self) {
        if self.signaled.swap(true, Ordering::AcqRel) {
            return;
        }
        let byte: u8 = 1;
        let fd = self.write_fd.as_raw_fd();
        loop {
            // SAFETY: `fd` lives for `&self`; buffer is a valid 1-byte stack local.
            let n = unsafe { libc::write(fd, (&byte as *const u8).cast::<libc::c_void>(), 1) };
            if n >= 0 {
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.kind() == ErrorKind::Interrupted {
                continue;
            }
            // EAGAIN/EWOULDBLOCK means bytes are already buffered, so readers are woken.
            break;
        }
    }
}

#[derive(Clone)]
struct StopSignal {
    flag: Arc<AtomicBool>,
    pipe: Option<Arc<StopPipe>>,
}

impl StopSignal {
    fn new() -> Self {
        let pipe = match StopPipe::new() {
            Ok(p) => Some(Arc::new(p)),
            Err(err) => {
                eprintln!(
                    "[klickr] Warning: failed to create evdev shutdown pipe ({err}); falling back to timed polling"
                );
                None
            }
        };
        Self {
            flag: Arc::new(AtomicBool::new(false)),
            pipe,
        }
    }

    fn is_stopped(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    fn read_raw_fd(&self) -> Option<RawFd> {
        self.pipe.as_ref().map(|p| p.read_raw_fd())
    }

    fn has_pipe(&self) -> bool {
        self.pipe.is_some()
    }

    fn signal(&self) {
        // Set flag before writing to pipe so readers never miss a wakeup.
        self.flag.store(true, Ordering::Release);
        if let Some(ref p) = self.pipe {
            p.signal();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PollOutcome {
    Ready,
    Stop,
    Disconnected,
}

fn poll_device_or_stop(device_fd: RawFd, stop_fd: RawFd) -> PollOutcome {
    loop {
        let mut fds = [
            libc::pollfd {
                fd: device_fd,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: stop_fd,
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        // SAFETY: `fds` is a valid 2-element array living for the duration of the call.
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, -1) };
        if rc < 0 {
            if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return PollOutcome::Disconnected;
        }
        if rc == 0 {
            continue;
        }
        if (fds[1].revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
            return PollOutcome::Stop;
        }
        if (fds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL)) != 0 {
            return PollOutcome::Disconnected;
        }
        if (fds[0].revents & libc::POLLIN) != 0 {
            return PollOutcome::Ready;
        }
    }
}

pub type SharedTracker = Arc<Mutex<TrackerState>>;

/// Strictly read-only Linux `evdev` keyboard listener with USB hot-plug polling.
///
/// Opens `/dev/input/event*` devices via `Device::open` and NEVER calls `grab()`,
/// so keystrokes always pass untouched to Wayland/X11 compositors. Never logs
/// characters, key names, or typing contents.
pub struct EvdevMonitor {
    stop_signal: StopSignal,
    wake_signal: Arc<(Mutex<bool>, Condvar)>,
    tracker: SharedTracker,
    scanner_handle: Option<JoinHandle<()>>,
    /// Per-device reader handles with a joinable flag: readers whose device
    /// could not be set non-blocking may block in `read()` indefinitely and
    /// must be detached rather than joined (joining would hang shutdown).
    reader_handles: ReaderHandles,
}

impl EvdevMonitor {
    pub fn start(state: Arc<AppState>) -> Self {
        let stop_signal = StopSignal::new();
        let wake_signal = Arc::new((Mutex::new(false), Condvar::new()));
        let tracker = Arc::new(Mutex::new(TrackerState::new()));
        let active_paths: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
        let reader_handles: ReaderHandles = Arc::new(Mutex::new(Vec::new()));
        let thread_readers = Arc::clone(&reader_handles);

        let thread_stop = stop_signal.clone();
        let thread_wake = Arc::clone(&wake_signal);
        let thread_tracker = Arc::clone(&tracker);

        let scanner_handle = thread::Builder::new()
            .name("klickr-evdev-scan".to_string())
            .spawn(move || {
                scanner_loop(
                    state,
                    thread_stop,
                    thread_wake,
                    thread_tracker,
                    active_paths,
                    thread_readers,
                );
            })
            .ok();

        Self {
            stop_signal,
            wake_signal,
            tracker,
            scanner_handle,
            reader_handles,
        }
    }

    pub fn tracker(&self) -> SharedTracker {
        Arc::clone(&self.tracker)
    }

    pub fn stop(&mut self) {
        self.stop_signal.signal();
        let (lock, cvar) = &*self.wake_signal;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.scanner_handle.take() {
            let _ = handle.join();
        }
        // Readers wait in `libc::poll()` on `[device_fd, stop_pipe_rd]` and use
        // non-blocking reads, so they wake immediately on shutdown and can be
        // joined cleanly. A reader whose device refused O_NONBLOCK stays detached
        // so it can never hang shutdown.
        let handles = self
            .reader_handles
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default();
        for (handle, joinable) in handles {
            if joinable {
                let _ = handle.join();
            }
        }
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
        .is_some_and(|name| {
            name.starts_with("event")
                && name.len() > 5
                && name[5..].bytes().all(|b| b.is_ascii_digit())
        })
}

fn is_keyboard_device(device: &Device) -> bool {
    device
        .supported_keys()
        .is_some_and(|keys| keys.contains(Key::KEY_A) && keys.contains(Key::KEY_ENTER))
}

fn scanner_loop(
    state: Arc<AppState>,
    stop_signal: StopSignal,
    wake_signal: Arc<(Mutex<bool>, Condvar)>,
    tracker: SharedTracker,
    active_paths: Arc<Mutex<HashSet<PathBuf>>>,
    reader_handles: ReaderHandles,
) {
    let mut warned_permission = false;
    // Nodes that were denied or are not keyboards, with last-check time, so
    // the 2 s hot-plug scan does not re-open every mouse/denied node forever.
    let mut skipped_nodes: HashMap<PathBuf, Instant> = HashMap::new();

    while !stop_signal.is_stopped() {
        let mut denied_count = 0usize;

        if let Ok(entries) = fs::read_dir(DEV_INPUT_DIR) {
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| is_event_node(p))
                .collect();
            paths.sort();

            // Prune finished reader handles so the vec cannot grow unboundedly
            // across hot-plug cycles.
            if let Ok(mut handles) = reader_handles.lock() {
                handles.retain(|(handle, _)| !handle.is_finished());
            }
            skipped_nodes.retain(|_, checked| checked.elapsed() < NODE_RECHECK_INTERVAL);

            for path in paths {
                if stop_signal.is_stopped() {
                    return;
                }
                let already_active = active_paths
                    .lock()
                    .map(|set| set.contains(&path))
                    .unwrap_or(false);
                if already_active {
                    continue;
                }
                if skipped_nodes.contains_key(&path) {
                    // Denied/non-keyboard node checked recently; recheck after
                    // NODE_RECHECK_INTERVAL (retain() above expires entries).
                    continue;
                }

                match Device::open(&path) {
                    Ok(device) => {
                        if !is_keyboard_device(&device) {
                            skipped_nodes.insert(path, Instant::now());
                            continue;
                        }
                        // Non-blocking reads let stop() join reader threads
                        // instead of leaking them blocked in kernel read().
                        let joinable = match set_fd_nonblocking(device.as_raw_fd()) {
                            Ok(()) => true,
                            Err(err) => {
                                eprintln!(
                                    "[klickr] Warning: could not set {} non-blocking ({err}); \
                                     reader will be detached on shutdown",
                                    path.display()
                                );
                                false
                            }
                        };
                        if let Ok(mut set) = active_paths.lock() {
                            if !set.insert(path.clone()) {
                                continue;
                            }
                        } else {
                            continue;
                        }

                        eprintln!("[klickr] Listening on {} (read-only)", path.display());
                        warned_permission = false;

                        let next_device_id = {
                            use std::sync::atomic::AtomicU64;
                            static NEXT_ID: AtomicU64 = AtomicU64::new(1);
                            NEXT_ID.fetch_add(1, Ordering::Relaxed)
                        };
                        let r_state = Arc::clone(&state);
                        let r_stop = stop_signal.clone();
                        let r_tracker = Arc::clone(&tracker);
                        let r_active = Arc::clone(&active_paths);
                        let path_for_cleanup = path.clone();
                        let r_path = path;

                        let spawn_res = thread::Builder::new()
                            .name("klickr-evdev-read".to_string())
                            .spawn(move || {
                                reader_loop(
                                    next_device_id,
                                    device,
                                    r_path,
                                    r_state,
                                    r_stop,
                                    r_tracker,
                                    r_active,
                                );
                            });
                        match spawn_res {
                            Ok(handle) => {
                                if let Ok(mut handles) = reader_handles.lock() {
                                    handles.push((handle, joinable));
                                }
                            }
                            Err(err) => {
                                if let Ok(mut set) = active_paths.lock() {
                                    set.remove(&path_for_cleanup);
                                }
                                eprintln!("[klickr] Failed to spawn evdev reader thread: {err}");
                            }
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::PermissionDenied => {
                        denied_count += 1;
                        skipped_nodes.insert(path, Instant::now());
                    }
                    Err(_) => {
                        skipped_nodes.insert(path, Instant::now());
                    }
                }
            }
        }

        let active_count = active_paths.lock().map(|s| s.len()).unwrap_or(0);
        if active_count == 0 && denied_count > 0 && !warned_permission {
            eprintln!(
                "[klickr] Permission denied reading /dev/input/event* devices.\n\
                 Add your user to the `input` group and log out/in (or reboot):\n\
                 \n  sudo usermod -aG input \"$USER\"\n\
                 \nRetrying automatically (denied nodes are rechecked every 15 seconds)..."
            );
            warned_permission = true;
        } else if active_count > 0 {
            warned_permission = false;
        }

        let (lock, cvar) = &*wake_signal;
        if let Ok(guard) = lock.lock() {
            if !*guard && !stop_signal.is_stopped() {
                let _ = cvar.wait_timeout(guard, SCAN_INTERVAL);
            }
        }
    }
}

fn reader_loop(
    device_id: u64,
    mut device: Device,
    path: PathBuf,
    state: Arc<AppState>,
    stop_signal: StopSignal,
    tracker: SharedTracker,
    active_paths: Arc<Mutex<HashSet<PathBuf>>>,
) {
    loop {
        if stop_signal.is_stopped() {
            break;
        }
        if let Some(stop_fd) = stop_signal.read_raw_fd() {
            match poll_device_or_stop(device.as_raw_fd(), stop_fd) {
                PollOutcome::Ready => {}
                PollOutcome::Stop | PollOutcome::Disconnected => break,
            }
        }

        let mut saw_syn_dropped = false;
        match device.fetch_events() {
            Ok(events) => {
                if stop_signal.is_stopped() {
                    break;
                }
                for ev in events {
                    if ev.event_type() == EventType::SYNCHRONIZATION && ev.code() == SYN_DROPPED {
                        saw_syn_dropped = true;
                        break;
                    }
                    if let InputEventKind::Key(_) = ev.kind() {
                        let (is_down, is_repeat) = match ev.value() {
                            0 => (false, false),
                            1 => (true, false),
                            2 => (true, true),
                            _ => continue,
                        };
                        handle_key_event(
                            device_id,
                            &state,
                            &tracker,
                            ev.code(),
                            is_down,
                            is_repeat,
                        );
                    }
                }
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                if stop_signal.has_pipe() {
                    continue;
                }
                thread::sleep(FALLBACK_POLL_INTERVAL);
            }
            Err(_) => {
                // Device disconnected (e.g. ENODEV on USB unplug).
                break;
            }
        }

        // Handle kernel queue overrun after `events` releases its `&mut device` borrow.
        if saw_syn_dropped && !stop_signal.is_stopped() {
            let held_vks: HashSet<u16> = match device.get_key_state() {
                Ok(keys) => keys.iter().filter_map(|k| evdev_to_vk(k.0)).collect(),
                Err(_) => HashSet::new(),
            };
            let cfg = state.config_snapshot_arc();
            let track_typing = cfg.is_enabled && !(cfg.auto_mute_on_mic && state.is_mic_active());
            if let Ok(mut guard) = tracker.lock() {
                guard.resync_device(device_id, held_vks, track_typing);
            }
        }
    }

    let no_devices_left = active_paths
        .lock()
        .map(|mut set| {
            set.remove(&path);
            set.is_empty()
        })
        .unwrap_or(false);
    if let Ok(mut guard) = tracker.lock() {
        guard.disconnect_device(device_id, no_devices_left);
    }
    if !stop_signal.is_stopped() {
        eprintln!("[klickr] Input device disconnected: {}", path.display());
    }
}

fn handle_key_event(
    device_id: u64,
    state: &Arc<AppState>,
    tracker: &SharedTracker,
    evdev_code: u16,
    is_down: bool,
    is_repeat: bool,
) {
    let Some(vk_code) = evdev_to_vk(evdev_code) else {
        return;
    };

    // Arc snapshot: no AppConfig clone per keystroke.
    let cfg = state.config_snapshot_arc();
    let Ok(mut guard) = tracker.lock() else {
        return;
    };

    // Track per-device held keys and modifiers so unplugging a secondary node
    // never drops keys or hotkey modifiers still held on another keyboard.
    if !is_repeat {
        if is_down {
            guard
                .device_keys
                .entry(device_id)
                .or_default()
                .insert(vk_code);
        } else if let Some(ks) = guard.device_keys.get_mut(&device_id) {
            ks.remove(&vk_code);
        }
        let mod_bit = vk_mod_bit(vk_code);
        if mod_bit != 0 {
            let entry = guard.device_mods.entry(device_id).or_insert(0);
            if is_down {
                *entry |= mod_bit;
            } else {
                *entry &= !mod_bit;
            }
            guard.sync_hotkey_from_devices();
        }
    }

    // Check Ctrl+Shift+M using aggregated multi-device modifier state.
    let hotkey_triggered = if vk_code == vk::M {
        guard.hotkey.process(vk_code, is_down, is_repeat)
    } else {
        false
    };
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
    // Real monotonic timestamp (was trigger_key's hard-coded 0.0, which made
    // Linux telemetry timestamps meaningless).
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
                guard
                    .velocity
                    .classify(now_sec, decision.group, cfg.velocity_mode, cfg.sensitivity)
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
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn resync_device_preserves_other_devices_and_seeds_held_keys_silently() {
        let mut guard = TrackerState::new();
        let cfg = AppConfig::default();

        // Device 1 holds A and LCTRL; Device 2 holds S and LSHIFT.
        let (_, _) = classify_key_decision(&mut guard, vk::A, true, false, 1.0, &cfg).unwrap();
        guard.device_keys.entry(1).or_default().insert(vk::A);
        guard.device_mods.insert(1, MOD_LCTRL);
        let (_, _) = classify_key_decision(&mut guard, vk::S, true, false, 1.1, &cfg).unwrap();
        guard.device_keys.entry(2).or_default().insert(vk::S);
        guard.device_mods.insert(2, MOD_LSHIFT);
        guard.sync_hotkey_from_devices();
        let ewma_before = guard.velocity.ewma_interval();

        // Resync Device 1: A dropped, D newly held, LCTRL dropped.
        let mut held = HashSet::new();
        held.insert(vk::D);
        guard.resync_device(1, held, true);

        assert!(!guard.keys.is_pressed(vk::A));
        assert!(guard.keys.is_pressed(vk::D));
        assert!(guard.keys.is_pressed(vk::S));
        assert!((guard.velocity.ewma_interval() - ewma_before).abs() < 1e-12);
        // Device 2's LSHIFT must remain active; Device 1's LCTRL must be cleared.
        assert!(!guard.hotkey.process(vk::M, true, false));
    }

    #[test]
    fn stop_pipe_wakes_poll_immediately() {
        let stop = StopSignal::new();
        let stop_fd = stop.read_raw_fd().expect("pipe2 should succeed on Linux");
        let idle = StopPipe::new().expect("idle pipe");
        stop.signal();
        assert_eq!(
            poll_device_or_stop(idle.read_raw_fd(), stop_fd),
            PollOutcome::Stop
        );
    }

    #[test]
    fn key_up_reuses_press_velocity_and_does_not_mutate_ewma() {
        let mut guard = TrackerState::new();
        let mut cfg = AppConfig::default();
        cfg.release_enabled = true;

        let (_, press_a) =
            classify_key_decision(&mut guard, vk::A, true, false, 1.00, &cfg).expect("press A");
        let (_, press_s) =
            classify_key_decision(&mut guard, vk::S, true, false, 1.08, &cfg).expect("press S");
        let ewma_after_presses = guard.velocity.ewma_interval();

        let (rel_a_dec, rel_a_vel) =
            classify_key_decision(&mut guard, vk::A, false, false, 1.90, &cfg).expect("release A");
        let (rel_s_dec, rel_s_vel) =
            classify_key_decision(&mut guard, vk::S, false, false, 2.50, &cfg).expect("release S");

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

        let (_, press_a) =
            classify_key_decision(&mut guard, vk::A, true, false, 1.00, &cfg).expect("press A");
        let (_, _) =
            classify_key_decision(&mut guard, vk::S, true, false, 1.12, &cfg).expect("press S");
        let ewma_before = guard.velocity.ewma_interval();

        let (rep_dec, rep_vel) = classify_key_decision(&mut guard, vk::A, true, true, 1.60, &cfg)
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
