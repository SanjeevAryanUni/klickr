use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

use eframe::egui;

use klickr::config::AppConfig;
use klickr::demo::{self, DemoEvent};
use klickr::dsp::{LoadedPack, Mixer, PcmBuffer};
use klickr::keygroup::{vk, KeyGroup, KeyPhase};
use klickr::pack::{load_all_packs, SoundPack};
use klickr::velocity::VelocityTier;

use crate::{autostart, hook, tray, win_window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AppStatus {
    Active = 0,
    Muted = 1,
    MicActive = 2,
    ExcludedApp = 3,
    Error = 4,
}

impl AppStatus {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => AppStatus::Active,
            1 => AppStatus::Muted,
            2 => AppStatus::MicActive,
            3 => AppStatus::ExcludedApp,
            4 => AppStatus::Error,
            _ => AppStatus::Muted,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AppStatus::Active => "Active",
            AppStatus::Muted => "Muted",
            AppStatus::MicActive => "Paused (Mic Active)",
            AppStatus::ExcludedApp => "Paused (Excluded App)",
            AppStatus::Error => "Error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    ShowPopover,
    HidePopover,
    Quit,
}

/// Coalesces rapid config saves (UI slider ticks) so dragging a slider does
/// not fsync `config.json` on every frame. Important changes (mute, pack,
/// exclusions, hotkey) always save immediately; the rest save at most once
/// per `SAVE_DEBOUNCE`, with a deferred flush guaranteeing the final value
/// reaches disk even if no further update arrives.
const SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

#[derive(Default)]
struct WriterState {
    pending: Option<AppConfig>,
    latest_seq: u64,
    completed_seq: u64,
    flush_after: Option<Instant>,
    urgent: bool,
    shutdown: bool,
    exited: bool,
    last_save: Option<Instant>,
}

struct WriterExitGuard(Arc<(Mutex<WriterState>, Condvar)>);

impl Drop for WriterExitGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        if let Ok(mut guard) = lock.lock() {
            guard.exited = true;
            cvar.notify_all();
        }
    }
}

fn config_writer_loop(
    path: PathBuf,
    save_error: Arc<RwLock<Option<String>>>,
    signal: Arc<(Mutex<WriterState>, Condvar)>,
) {
    let _exit_guard = WriterExitGuard(Arc::clone(&signal));
    let (lock, cvar) = &*signal;
    loop {
        let taken = {
            let Ok(mut guard) = lock.lock() else {
                break;
            };
            loop {
                if guard.pending.is_none() {
                    if guard.shutdown {
                        return;
                    }
                    match cvar.wait(guard) {
                        Ok(next) => guard = next,
                        Err(_) => return,
                    }
                    continue;
                }
                if guard.shutdown || guard.urgent {
                    break;
                }
                let deadline = guard.flush_after.unwrap_or_else(Instant::now);
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                match cvar.wait_timeout(guard, deadline - now) {
                    Ok((next, _)) => guard = next,
                    Err(_) => return,
                }
            }
            let Some(cfg) = guard.pending.take() else {
                continue;
            };
            let seq = guard.latest_seq;
            guard.urgent = false;
            guard.flush_after = None;
            (cfg, seq)
        };

        let (cfg, seq) = taken;
        let result = cfg.save_to_path(&path);
        if let Ok(mut err_guard) = save_error.write() {
            *err_guard = result.err().map(|e| e.to_string());
        }
        if let Ok(mut guard) = lock.lock() {
            guard.completed_seq = guard.completed_seq.max(seq);
            guard.last_save = Some(Instant::now());
            cvar.notify_all();
        }
    }
}

#[derive(Default)]
struct DemoWakeState {
    stop: bool,
    skip_delta: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoMode {
    SinglePack,
    TourAll,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DemoSnapshot {
    pub active: bool,
    pub mode: DemoMode,
    pub pack_id: String,
    pub pack_name: String,
    pub pack_type: String,
    pub pack_index: usize,
    pub pack_total: usize,
    pub char_index: Option<usize>,
    pub phrase: String,
    pub paused_between_packs: bool,
}

pub type AudioRebuildSignal = Arc<(Mutex<bool>, Condvar)>;

pub struct AppState {
    pub mixer: Arc<Mixer>,
    /// Published as an `Arc` snapshot so the keyboard-hook callback clones a
    /// pointer instead of the whole config (String + Vec) per keystroke.
    config: RwLock<Arc<AppConfig>>,
    config_path: PathBuf,
    packs: RwLock<Vec<SoundPack>>,
    status: AtomicU8,
    status_detail: RwLock<String>,
    mic_active: Arc<AtomicBool>,
    mic_app_name: RwLock<String>,
    fg_exe_name: RwLock<String>,
    hook_paused: AtomicBool,
    fg_excluded: AtomicBool,
    audio_device_name: RwLock<Option<String>>,
    audio_error: RwLock<Option<String>>,
    audio_rebuild_signal: RwLock<Option<AudioRebuildSignal>>,
    hook_error: RwLock<Option<String>>,
    pack_error: RwLock<Option<String>>,
    hotkey_error: RwLock<Option<String>>,
    save_error: Arc<RwLock<Option<String>>>,
    save_writer: Arc<(Mutex<WriterState>, Condvar)>,
    save_writer_thread: Option<std::thread::JoinHandle<()>>,
    load_generation: AtomicU64,
    preview_generation: AtomicU64,
    demo_generation: AtomicU64,
    demo_commit_lock: Mutex<()>,
    demo_wake: Arc<(Mutex<DemoWakeState>, Condvar)>,
    demo_snapshot: RwLock<Option<DemoSnapshot>>,
    demo_notice: RwLock<Option<String>>,
    tray_hwnd: AtomicUsize,
    popover_hwnd: AtomicIsize,
    in_modal_dialog: AtomicBool,
    egui_ctx: Mutex<Option<egui::Context>>,
    ui_commands: Mutex<Vec<UiCommand>>,
    start_instant: Instant,
}

impl AppState {
    pub fn new(cfg: AppConfig, packs: Vec<SoundPack>, config_path: PathBuf) -> Self {
        let clean = cfg.sanitized();
        let mixer = Arc::new(Mixer::new());
        mixer.set_tone_balance(clean.tone_balance);
        mixer.set_reverb_mix(clean.reverb_mix);
        let initial_paused = !clean.is_enabled;
        let initial_status = if clean.is_enabled {
            AppStatus::Active
        } else {
            AppStatus::Muted
        };

        let save_error = Arc::new(RwLock::new(None));
        let save_writer = Arc::new((Mutex::new(WriterState::default()), Condvar::new()));
        let writer_thread = {
            let path = config_path.clone();
            let err = Arc::clone(&save_error);
            let sig = Arc::clone(&save_writer);
            match std::thread::Builder::new()
                .name("klickr-config-writer".to_string())
                .spawn(move || config_writer_loop(path, err, sig))
            {
                Ok(handle) => Some(handle),
                Err(_) => {
                    if let Ok(mut guard) = save_writer.0.lock() {
                        guard.exited = true;
                    }
                    None
                }
            }
        };

        Self {
            mixer,
            config: RwLock::new(Arc::new(clean)),
            config_path,
            packs: RwLock::new(packs),
            status: AtomicU8::new(initial_status as u8),
            status_detail: RwLock::new(String::new()),
            mic_active: Arc::new(AtomicBool::new(false)),
            mic_app_name: RwLock::new(String::new()),
            fg_exe_name: RwLock::new(String::new()),
            hook_paused: AtomicBool::new(initial_paused),
            fg_excluded: AtomicBool::new(false),
            audio_device_name: RwLock::new(None),
            audio_error: RwLock::new(None),
            audio_rebuild_signal: RwLock::new(None),
            hook_error: RwLock::new(None),
            pack_error: RwLock::new(None),
            hotkey_error: RwLock::new(None),
            save_error,
            save_writer,
            save_writer_thread: writer_thread,
            load_generation: AtomicU64::new(0),
            preview_generation: AtomicU64::new(0),
            demo_generation: AtomicU64::new(0),
            demo_commit_lock: Mutex::new(()),
            demo_wake: Arc::new((Mutex::new(DemoWakeState::default()), Condvar::new())),
            demo_snapshot: RwLock::new(None),
            demo_notice: RwLock::new(None),
            tray_hwnd: AtomicUsize::new(0),
            popover_hwnd: AtomicIsize::new(0),
            in_modal_dialog: AtomicBool::new(false),
            egui_ctx: Mutex::new(None),
            ui_commands: Mutex::new(Vec::new()),
            start_instant: Instant::now(),
        }
    }

    pub fn uptime_seconds(&self) -> f64 {
        self.start_instant.elapsed().as_secs_f64()
    }

    pub fn config_snapshot(&self) -> AppConfig {
        (*self.config_snapshot_arc()).clone()
    }

    /// Cheap `Arc` clone of the current config for hot paths (hook callback).
    pub fn config_snapshot_arc(&self) -> Arc<AppConfig> {
        self.config
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(AppConfig::default()))
    }

    pub fn update_config(&self, next: AppConfig) {
        let clean = next.sanitized();
        let prev = self.config_snapshot_arc();
        // Changes a user would notice losing in a crash save immediately;
        // continuous controls (volume/tone/sensitivity sliders) coalesce.
        let important = prev.is_enabled != clean.is_enabled
            || prev.selected_pack_id != clean.selected_pack_id
            || prev.excluded_exes != clean.excluded_exes
            || prev.hotkey_enabled != clean.hotkey_enabled
            || prev.has_shown_welcome != clean.has_shown_welcome
            || prev.always_on_top != clean.always_on_top;
        let becoming_paused = (prev.is_enabled && !clean.is_enabled)
            || (!prev.auto_mute_on_mic && clean.auto_mute_on_mic && self.is_mic_active());
        self.mixer.set_tone_balance(clean.tone_balance);
        self.mixer.set_reverb_mix(clean.reverb_mix);
        if let Ok(mut guard) = self.config.write() {
            *guard = Arc::new(clean.clone());
        }
        if becoming_paused {
            hook::reset_tracker();
        }
        // Refresh cached atomic hook flags BEFORE synchronous disk flush/fsync.
        self.recompute_status();
        self.persist_config(clean, important);
    }

    fn persist_config(&self, clean: AppConfig, important: bool) {
        let (lock, cvar) = &*self.save_writer;
        let Ok(mut guard) = lock.lock() else {
            Self::write_config_now(&self.config_path, &clean, &self.save_error);
            return;
        };
        if guard.exited {
            drop(guard);
            Self::write_config_now(&self.config_path, &clean, &self.save_error);
            return;
        }
        guard.latest_seq = guard.latest_seq.wrapping_add(1);
        guard.pending = Some(clean);
        let now = Instant::now();
        if important {
            guard.urgent = true;
            guard.flush_after = Some(now);
        } else if guard
            .last_save
            .map(|t| t.elapsed() >= SAVE_DEBOUNCE)
            .unwrap_or(true)
        {
            guard.flush_after = Some(now);
        } else if guard.flush_after.is_none() {
            if let Some(last) = guard.last_save {
                guard.flush_after = Some(last + SAVE_DEBOUNCE);
            } else {
                guard.flush_after = Some(now);
            }
        }
        cvar.notify_all();
    }

    fn write_config_now(
        path: &std::path::Path,
        cfg: &AppConfig,
        save_error: &Arc<RwLock<Option<String>>>,
    ) {
        let result = cfg.save_to_path(path);
        if let Ok(mut guard) = save_error.write() {
            *guard = result.err().map(|e| e.to_string());
        }
    }

    /// Synchronously waits for any queued config save to finish writing (quit/drop).
    pub fn flush_config_save(&self) {
        let (lock, cvar) = &*self.save_writer;
        let Ok(mut guard) = lock.lock() else {
            return;
        };
        if guard.exited {
            let pending = guard.pending.take();
            drop(guard);
            if let Some(cfg) = pending {
                Self::write_config_now(&self.config_path, &cfg, &self.save_error);
            }
            return;
        }
        let target_seq = guard.latest_seq;
        if guard.completed_seq >= target_seq && guard.pending.is_none() {
            return;
        }
        if guard.pending.is_some() {
            guard.urgent = true;
            guard.flush_after = Some(Instant::now());
            cvar.notify_all();
        }
        while guard.completed_seq < target_seq && !guard.exited {
            match cvar.wait(guard) {
                Ok(next) => guard = next,
                Err(_) => return,
            }
        }
        if guard.exited {
            let pending = guard.pending.take();
            drop(guard);
            if let Some(cfg) = pending {
                Self::write_config_now(&self.config_path, &cfg, &self.save_error);
            }
        }
    }

    pub fn packs_snapshot(&self) -> Vec<SoundPack> {
        self.packs.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn replace_packs(&self, next: Vec<SoundPack>) {
        if let Ok(mut guard) = self.packs.write() {
            *guard = next;
        }
    }

    pub fn reload_packs(&self) -> Vec<SoundPack> {
        let next = load_all_packs();
        self.replace_packs(next.clone());
        next
    }

    pub fn select_pack(self: &Arc<Self>, pack_id: &str) {
        self.select_pack_inner(pack_id, true);
    }

    /// Selects a pack without firing a separate preview click (used by Demo Tour "Use Pack").
    pub fn select_pack_quiet(self: &Arc<Self>, pack_id: &str) {
        self.select_pack_inner(pack_id, false);
    }

    pub fn cancel_pending_pack_load(&self) {
        self.load_generation.fetch_add(1, Ordering::AcqRel);
    }

    fn select_pack_inner(self: &Arc<Self>, pack_id: &str, preview: bool) {
        let packs = self.packs_snapshot();
        let Some(pack) = packs
            .iter()
            .find(|p| p.id == pack_id)
            .or_else(|| packs.iter().find(|p| p.id.eq_ignore_ascii_case(pack_id)))
            .cloned()
        else {
            self.cancel_pending_pack_load();
            self.set_pack_error(Some(format!(
                "Sound pack \"{pack_id}\" is no longer installed."
            )));
            return;
        };

        let mut cfg = self.config_snapshot();
        let already_loaded = cfg.selected_pack_id == pack.id
            && self.mixer.active_pack_id().as_deref() == Some(pack.id.as_str());
        cfg.selected_pack_id = pack.id.clone();
        self.update_config(cfg);

        if !already_loaded {
            self.load_pack_async(pack.clone());
        }
        if preview {
            self.preview_pack(&pack);
        }
    }

    pub fn demo_snapshot(&self) -> Option<DemoSnapshot> {
        self.demo_snapshot.read().ok().and_then(|g| g.clone())
    }

    pub fn demo_notice(&self) -> Option<String> {
        self.demo_notice.read().ok().and_then(|g| g.clone())
    }

    pub fn clear_demo_notice(&self) {
        if let Ok(mut guard) = self.demo_notice.write() {
            *guard = None;
        }
    }

    fn set_demo_notice(&self, next: Option<String>) {
        if let Ok(mut guard) = self.demo_notice.write() {
            *guard = next;
        }
        self.request_repaint_if_visible();
    }

    fn set_demo_snapshot(&self, next: Option<DemoSnapshot>) {
        if let Ok(mut guard) = self.demo_snapshot.write() {
            *guard = next;
        }
        self.request_repaint_if_visible();
    }

    pub fn start_demo_single(self: &Arc<Self>, pack_id: &str, raw_phrase: &str) {
        let packs = self.packs_snapshot();
        let found = packs
            .iter()
            .find(|p| p.id == pack_id)
            .or_else(|| packs.iter().find(|p| p.id.eq_ignore_ascii_case(pack_id)))
            .or_else(|| packs.first())
            .cloned();
        if let Some(pack) = found {
            self.start_demo_session(DemoMode::SinglePack, vec![pack], raw_phrase);
        }
    }

    pub fn start_demo_all(self: &Arc<Self>, packs: Vec<SoundPack>, raw_phrase: &str) {
        if packs.is_empty() {
            return;
        }
        self.start_demo_session(DemoMode::TourAll, packs, raw_phrase);
    }

    pub fn demo_next(&self) {
        self.send_demo_skip(1);
        self.mixer.fade_out_demo_voices();
    }

    pub fn demo_prev(&self) {
        self.send_demo_skip(-1);
        self.mixer.fade_out_demo_voices();
    }

    pub fn stop_demo(&self) {
        let _commit = self.demo_commit_lock.lock();
        self.demo_generation.fetch_add(1, Ordering::AcqRel);
        let (lock, cvar) = &*self.demo_wake;
        if let Ok(mut guard) = lock.lock() {
            guard.stop = true;
            guard.skip_delta = 0;
            cvar.notify_all();
        }
        self.mixer.fade_out_demo_voices();
        self.mixer.clear_demo_pack();
        self.set_demo_snapshot(None);
    }

    fn send_demo_skip(&self, delta: i32) {
        let (lock, cvar) = &*self.demo_wake;
        if let Ok(mut guard) = lock.lock() {
            guard.skip_delta = guard.skip_delta.saturating_add(delta);
            cvar.notify_all();
        }
    }

    fn start_demo_session(
        self: &Arc<Self>,
        mode: DemoMode,
        packs: Vec<SoundPack>,
        raw_phrase: &str,
    ) {
        let phrase = demo::normalize_phrase(raw_phrase);
        if phrase.trim().is_empty() {
            self.set_demo_notice(Some(
                "Type a phrase (e.g. \"hello\") to play a demo.".to_string(),
            ));
            return;
        }
        let my_gen = {
            let _commit = self.demo_commit_lock.lock();
            self.set_demo_notice(None);
            let g = self.demo_generation.fetch_add(1, Ordering::AcqRel) + 1;
            let (lock, cvar) = &*self.demo_wake;
            if let Ok(mut guard) = lock.lock() {
                guard.stop = false;
                guard.skip_delta = 0;
                cvar.notify_all();
            }
            self.mixer.fade_out_demo_voices();
            g
        };

        let state = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("klickr-demo".to_string())
            .spawn(move || run_demo_worker(state, my_gen, mode, packs, phrase));
    }

    pub fn preview_pack(self: &Arc<Self>, pack: &SoundPack) {
        let vol = self.config_snapshot().volume;
        if !vol.is_finite() || vol <= 0.001 {
            return;
        }
        let Some(preview_path) = pack.preview_path() else {
            return;
        };

        let gen = self.preview_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let state = Arc::clone(self);
        std::thread::spawn(move || {
            if let Some(pcm) = PcmBuffer::load_wav(&preview_path) {
                if state.preview_generation.load(Ordering::Acquire) == gen {
                    state.mixer.trigger_preview(Arc::new(pcm), vol);
                }
            }
        });
    }

    pub fn trigger_test_sound(self: &Arc<Self>) {
        let cfg = self.config_snapshot();
        let press_ts = self.uptime_seconds();
        self.mixer.trigger_key_with_time(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Hard,
            vk::G,
            1.0,
            &cfg,
            true,
            press_ts,
        );
        self.request_repaint_if_visible();

        let state = Arc::clone(self);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(90));
            let cfg = state.config_snapshot();
            if !cfg.release_enabled {
                return;
            }
            let release_ts = state.uptime_seconds();
            state.mixer.trigger_key_with_time(
                KeyGroup::Alpha,
                KeyPhase::Release,
                VelocityTier::Medium,
                vk::G,
                0.85,
                &cfg,
                true,
                release_ts,
            );
            state.request_repaint_if_visible();
        });
    }

    pub fn current_status(&self) -> AppStatus {
        AppStatus::from_u8(self.status.load(Ordering::Acquire))
    }

    pub fn status_detail(&self) -> String {
        self.status_detail
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn audio_device_name(&self) -> Option<String> {
        self.audio_device_name
            .read()
            .map(|g| g.clone())
            .unwrap_or(None)
    }

    pub fn set_audio_device_name(&self, name: Option<String>) {
        let mut changed = false;
        if let Ok(mut guard) = self.audio_device_name.write() {
            if *guard != name {
                *guard = name;
                changed = true;
            }
        }
        if changed {
            self.request_repaint_if_visible();
        }
    }

    pub fn audio_error(&self) -> Option<String> {
        self.audio_error.read().map(|g| g.clone()).unwrap_or(None)
    }

    pub fn set_audio_error(&self, err: Option<String>) {
        let mut changed = false;
        if let Ok(mut guard) = self.audio_error.write() {
            if *guard != err {
                *guard = err;
                changed = true;
            }
        }
        if changed {
            self.recompute_status();
            self.request_repaint_if_visible();
        }
    }

    pub fn set_audio_rebuild_signal(&self, signal: AudioRebuildSignal) {
        if let Ok(mut guard) = self.audio_rebuild_signal.write() {
            *guard = Some(signal);
        }
    }

    pub fn trigger_audio_rebuild(&self) {
        let signal = self
            .audio_rebuild_signal
            .read()
            .ok()
            .and_then(|g| g.clone());
        if let Some(sig) = signal {
            let (lock, cvar) = &*sig;
            if let Ok(mut guard) = lock.lock() {
                *guard = true;
                cvar.notify_all();
            }
        }
    }

    pub fn hook_error(&self) -> Option<String> {
        self.hook_error.read().map(|g| g.clone()).unwrap_or(None)
    }

    pub fn set_hook_error(&self, err: Option<String>) {
        let mut changed = false;
        if let Ok(mut guard) = self.hook_error.write() {
            if *guard != err {
                *guard = err;
                changed = true;
            }
        }
        if changed {
            self.recompute_status();
            self.request_repaint_if_visible();
        }
    }

    pub fn pack_error(&self) -> Option<String> {
        self.pack_error.read().map(|g| g.clone()).unwrap_or(None)
    }

    pub fn set_pack_error(&self, err: Option<String>) {
        let mut changed = false;
        if let Ok(mut guard) = self.pack_error.write() {
            if *guard != err {
                *guard = err;
                changed = true;
            }
        }
        if changed {
            self.recompute_status();
            self.request_repaint_if_visible();
        }
    }

    pub fn hotkey_error(&self) -> Option<String> {
        self.hotkey_error.read().map(|g| g.clone()).unwrap_or(None)
    }

    pub fn set_hotkey_error(&self, err: Option<String>) {
        let mut changed = false;
        if let Ok(mut guard) = self.hotkey_error.write() {
            if *guard != err {
                *guard = err;
                changed = true;
            }
        }
        if changed {
            self.request_repaint_if_visible();
        }
    }

    pub fn set_save_error(&self, err: Option<String>) {
        if let Ok(mut guard) = self.save_error.write() {
            *guard = err;
        }
    }

    pub fn save_error(&self) -> Option<String> {
        self.save_error.read().map(|g| g.clone()).unwrap_or(None)
    }

    pub fn is_mic_active(&self) -> bool {
        self.mic_active.load(Ordering::Acquire)
    }

    pub fn set_mic_state(&self, active: bool, app_name: Option<String>) {
        self.mic_active.store(active, Ordering::Release);
        if let Ok(mut guard) = self.mic_app_name.write() {
            *guard = if active {
                app_name.unwrap_or_default()
            } else {
                String::new()
            };
        }
        self.recompute_status();
    }

    pub fn fg_exe_name(&self) -> String {
        self.fg_exe_name
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn set_fg_exe_name(&self, exe: String) {
        let mut changed = false;
        if let Ok(mut guard) = self.fg_exe_name.write() {
            if *guard != exe {
                *guard = exe;
                changed = true;
            }
        }
        if changed {
            self.recompute_status();
            if self.current_status() == AppStatus::ExcludedApp {
                hook::reset_tracker();
            }
        }
    }

    pub fn is_foreground_excluded(&self, cfg: &AppConfig) -> bool {
        if cfg.excluded_exes.is_empty() {
            return false;
        }
        self.fg_exe_name
            .read()
            .map(|g| cfg.is_excluded_exe(&g))
            .unwrap_or(false)
    }

    /// Lock-free cached mute/mic-pause flag for the `WH_KEYBOARD_LL` fast path.
    pub fn is_hook_paused(&self) -> bool {
        self.hook_paused.load(Ordering::Acquire)
    }

    /// Lock-free cached foreground-exclusion flag for the `WH_KEYBOARD_LL` fast path.
    pub fn is_fg_excluded_cached(&self) -> bool {
        self.fg_excluded.load(Ordering::Acquire)
    }

    fn refresh_hook_cache_flags(&self) {
        let cfg = self.config_snapshot_arc();
        let paused = !cfg.is_enabled || (cfg.auto_mute_on_mic && self.is_mic_active());
        let excluded = self.is_foreground_excluded(&cfg);
        self.hook_paused.store(paused, Ordering::Release);
        self.fg_excluded.store(excluded, Ordering::Release);
    }

    pub fn is_autostart_enabled(&self) -> bool {
        autostart::is_enabled()
    }

    pub fn set_autostart_enabled(&self, on: bool) -> Result<(), String> {
        autostart::set_enabled(on)
    }

    pub fn notify_hotkey_setting_changed(&self) {
        tray::notify_hotkey_setting_changed(self);
    }

    pub fn set_popover_hwnd(&self, hwnd: isize) {
        self.popover_hwnd.store(hwnd, Ordering::Release);
    }

    pub fn popover_hwnd(&self) -> isize {
        self.popover_hwnd.load(Ordering::Acquire)
    }

    pub fn set_in_modal_dialog(&self, in_modal: bool) {
        self.in_modal_dialog.store(in_modal, Ordering::Release);
    }

    pub fn is_in_modal_dialog(&self) -> bool {
        self.in_modal_dialog.load(Ordering::Acquire)
    }

    pub fn set_egui_ctx(&self, ctx: egui::Context) {
        if let Ok(mut guard) = self.egui_ctx.lock() {
            *guard = Some(ctx);
        }
    }

    pub fn request_repaint(&self) {
        if let Ok(guard) = self.egui_ctx.lock() {
            if let Some(ctx) = guard.as_ref() {
                ctx.request_repaint();
            }
        }
    }

    pub fn request_repaint_if_visible(&self) {
        let pop = self.popover_hwnd();
        if pop != 0 && win_window::is_window_visible(pop) {
            self.request_repaint();
        }
    }

    pub fn send_ui_command(&self, cmd: UiCommand) {
        let needs_repaint = should_repaint_for_ui_command(&cmd, self.popover_hwnd());
        if let Ok(mut guard) = self.ui_commands.lock() {
            guard.push(cmd);
        }
        if needs_repaint {
            self.request_repaint();
        }
    }

    pub fn drain_ui_commands(&self) -> Vec<UiCommand> {
        self.ui_commands
            .lock()
            .map(|mut g| std::mem::take(&mut *g))
            .unwrap_or_default()
    }

    pub fn load_pack_async(self: &Arc<Self>, pack: SoundPack) {
        let generation = self.load_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let state = Arc::clone(self);
        std::thread::spawn(move || {
            let is_stale = || state.load_generation.load(Ordering::Acquire) != generation;
            let loaded = LoadedPack::from_pack_with_cancel(&pack, is_stale);
            if !is_stale() {
                if let Some(loaded_pack) = loaded {
                    state.mixer.set_pack(Arc::new(loaded_pack));
                    state.set_pack_error(None);
                } else {
                    state.set_pack_error(Some(format!(
                        "Failed to load sound pack \"{}\" — verify WAV files inside SoundPacks",
                        pack.name
                    )));
                }
            }
        });
    }

    pub fn set_tray_hwnd(&self, hwnd: usize) {
        self.tray_hwnd.store(hwnd, Ordering::Release);
    }

    pub fn tray_hwnd(&self) -> usize {
        self.tray_hwnd.load(Ordering::Acquire)
    }

    pub fn recompute_status(&self) {
        self.refresh_hook_cache_flags();
        let (next_status, next_detail) = if let Some(err) = self.hook_error() {
            (AppStatus::Error, err)
        } else if let Some(err) = self.audio_error() {
            (AppStatus::Error, err)
        } else if let Some(err) = self.pack_error() {
            (AppStatus::Error, err)
        } else {
            let cfg = self.config_snapshot();
            if !cfg.is_enabled {
                (AppStatus::Muted, String::new())
            } else if cfg.auto_mute_on_mic && self.is_mic_active() {
                let mic_app = self
                    .mic_app_name
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                (AppStatus::MicActive, mic_app)
            } else if !cfg.excluded_exes.is_empty() {
                let fg = self.fg_exe_name();
                if cfg.is_excluded_exe(&fg) {
                    (AppStatus::ExcludedApp, fg)
                } else {
                    (AppStatus::Active, String::new())
                }
            } else {
                (AppStatus::Active, String::new())
            }
        };

        let detail_changed = self
            .status_detail
            .write()
            .map(|mut guard| {
                if *guard != next_detail {
                    *guard = next_detail;
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
        let status_changed =
            self.status.swap(next_status as u8, Ordering::AcqRel) != next_status as u8;
        if status_changed || detail_changed {
            tray::notify_status_changed(self);
            self.request_repaint_if_visible();
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        // Stop any active demo worker cleanly without blocking on disk decode.
        self.stop_demo();
        // Never lose the final slider position: wake writer, drop lock, then join cleanly.
        if let Some(handle) = self.save_writer_thread.take() {
            let (lock, cvar) = &*self.save_writer;
            if let Ok(mut guard) = lock.lock() {
                guard.shutdown = true;
                if guard.pending.is_some() {
                    guard.urgent = true;
                    guard.flush_after = Some(Instant::now());
                }
                cvar.notify_all();
            }
            let _ = handle.join();
        } else {
            self.flush_config_save();
        }
    }
}

enum DemoWaitEvent {
    Stop,
    Skip(i32),
}

fn demo_wait_or_cmd(state: &AppState, my_gen: u64, deadline: Instant) -> Option<DemoWaitEvent> {
    let (lock, cvar) = &*state.demo_wake;
    let Ok(mut guard) = lock.lock() else {
        return Some(DemoWaitEvent::Stop);
    };
    loop {
        if state.demo_generation.load(Ordering::Acquire) != my_gen || guard.stop {
            return Some(DemoWaitEvent::Stop);
        }
        if guard.skip_delta != 0 {
            let delta = std::mem::take(&mut guard.skip_delta);
            return Some(DemoWaitEvent::Skip(delta));
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        let wait_dur = (deadline - now).min(Duration::from_millis(80));
        if let Ok((next_guard, _)) = cvar.wait_timeout(guard, wait_dur) {
            guard = next_guard;
        } else {
            return Some(DemoWaitEvent::Stop);
        }
    }
}

fn apply_skip(idx: usize, delta: i32, total: usize) -> usize {
    if total == 0 {
        return 0;
    }
    let span = total as i128;
    ((idx as i128 + delta as i128).rem_euclid(span)) as usize
}

fn commit_demo_pack_and_snapshot(
    state: &AppState,
    my_gen: u64,
    pack: Option<Arc<LoadedPack>>,
    snap: Option<DemoSnapshot>,
) -> bool {
    let Ok(_commit) = state.demo_commit_lock.lock() else {
        return false;
    };
    if state.demo_generation.load(Ordering::Acquire) != my_gen {
        return false;
    }
    if let Some(p) = pack {
        state.mixer.set_demo_pack(p);
    }
    state.set_demo_snapshot(snap);
    true
}

fn run_demo_worker(
    state: Arc<AppState>,
    my_gen: u64,
    mode: DemoMode,
    packs: Vec<SoundPack>,
    phrase: String,
) {
    let is_stale = || state.demo_generation.load(Ordering::Acquire) != my_gen;
    let total = packs.len();
    if total == 0 {
        return;
    }

    let mut idx: usize = 0;
    let mut skipped_count: usize = 0;
    let mut consecutive_failed: usize = 0;
    let mut last_skip_dir: i32 = 1;
    let mut seed_counter: u64 = 1;
    let has_pending_skip = || {
        state
            .demo_wake
            .0
            .lock()
            .map(|g| g.skip_delta != 0)
            .unwrap_or(false)
    };
    let should_cancel_decode = || is_stale() || has_pending_skip();

    'tour: while idx < total && !is_stale() {
        let pack = &packs[idx];
        let snap_cfg = state.config_snapshot();
        let events: Vec<DemoEvent> = demo::schedule_phrase(
            &phrase,
            snap_cfg.velocity_mode,
            snap_cfg.sensitivity,
            my_gen.wrapping_mul(31).wrapping_add(seed_counter),
        );
        seed_counter = seed_counter.wrapping_add(1);

        // Reuse the already-decoded active pack when it matches, otherwise decode 1 pack at a time.
        let loaded = state
            .mixer
            .active_pack()
            .filter(|p| p.id == pack.id)
            .or_else(|| {
                LoadedPack::from_pack_with_cancel(pack, should_cancel_decode).map(Arc::new)
            });

        if is_stale() {
            break;
        }
        if has_pending_skip() {
            if let Ok(mut guard) = state.demo_wake.0.lock() {
                let delta = std::mem::take(&mut guard.skip_delta);
                if delta != 0 {
                    last_skip_dir = if delta < 0 { -1 } else { 1 };
                    idx = apply_skip(idx, delta, total);
                    continue 'tour;
                }
            }
        }

        let Some(loaded_pack) = loaded else {
            skipped_count = skipped_count.saturating_add(1);
            consecutive_failed = consecutive_failed.saturating_add(1);
            if consecutive_failed >= total {
                break 'tour;
            }
            idx = apply_skip(idx, last_skip_dir, total);
            continue;
        };
        consecutive_failed = 0;

        let base_instant = Instant::now();
        let mut last_char: Option<usize> = None;

        if !commit_demo_pack_and_snapshot(
            &state,
            my_gen,
            Some(loaded_pack),
            Some(DemoSnapshot {
                active: true,
                mode,
                pack_id: pack.id.clone(),
                pack_name: pack.name.clone(),
                pack_type: pack.pack_type.clone(),
                pack_index: idx,
                pack_total: total,
                char_index: None,
                phrase: phrase.clone(),
                paused_between_packs: false,
            }),
        ) {
            break 'tour;
        }

        for ev in &events {
            let target = base_instant + Duration::from_millis(ev.offset_ms);
            if let Some(cmd) = demo_wait_or_cmd(&state, my_gen, target) {
                match cmd {
                    DemoWaitEvent::Stop => break 'tour,
                    DemoWaitEvent::Skip(delta) => {
                        state.mixer.fade_out_demo_voices();
                        last_skip_dir = if delta < 0 { -1 } else { 1 };
                        idx = apply_skip(idx, delta, total);
                        continue 'tour;
                    }
                }
            }
            if is_stale() {
                break 'tour;
            }
            let live_cfg = state.config_snapshot();
            state.mixer.trigger_demo_key(
                ev.group,
                ev.phase,
                ev.tier,
                ev.vk_code,
                ev.velocity_multiplier,
                &live_cfg,
            );
            if ev.phase == KeyPhase::Press && last_char != Some(ev.char_index) {
                last_char = Some(ev.char_index);
                if !commit_demo_pack_and_snapshot(
                    &state,
                    my_gen,
                    None,
                    Some(DemoSnapshot {
                        active: true,
                        mode,
                        pack_id: pack.id.clone(),
                        pack_name: pack.name.clone(),
                        pack_type: pack.pack_type.clone(),
                        pack_index: idx,
                        pack_total: total,
                        char_index: Some(ev.char_index),
                        phrase: phrase.clone(),
                        paused_between_packs: false,
                    }),
                ) {
                    break 'tour;
                }
            }
        }

        // Let the final release/reverb tail breathe cleanly before moving on or finishing.
        let tail_ms = if idx + 1 < total { 550 } else { 320 };
        if idx + 1 < total
            && !commit_demo_pack_and_snapshot(
                &state,
                my_gen,
                None,
                Some(DemoSnapshot {
                    active: true,
                    mode,
                    pack_id: pack.id.clone(),
                    pack_name: pack.name.clone(),
                    pack_type: pack.pack_type.clone(),
                    pack_index: idx,
                    pack_total: total,
                    char_index: last_char,
                    phrase: phrase.clone(),
                    paused_between_packs: true,
                }),
            )
        {
            break 'tour;
        }
        if let Some(cmd) = demo_wait_or_cmd(
            &state,
            my_gen,
            Instant::now() + Duration::from_millis(tail_ms),
        ) {
            match cmd {
                DemoWaitEvent::Stop => break 'tour,
                DemoWaitEvent::Skip(delta) => {
                    state.mixer.fade_out_demo_voices();
                    last_skip_dir = if delta < 0 { -1 } else { 1 };
                    idx = apply_skip(idx, delta, total);
                    continue 'tour;
                }
            }
        }
        last_skip_dir = 1;
        idx += 1;
    }

    if let Ok(_commit) = state.demo_commit_lock.lock() {
        if state.demo_generation.load(Ordering::Acquire) == my_gen {
            state.mixer.clear_demo_pack();
            state.set_demo_snapshot(None);
            if skipped_count > 0 {
                let msg = if skipped_count >= total {
                    "Could not decode WAV files for any selected sound pack.".to_string()
                } else {
                    format!(
                        "Skipped {skipped_count} pack(s) with unreadable WAV files during demo."
                    )
                };
                state.set_demo_notice(Some(msg));
            }
        }
    }
}

/// Avoids requesting a repaint when hiding an already-hidden window: on Windows,
/// requesting a redraw on a `SW_HIDE` HWND prevents `WM_PAINT` from firing and
/// leaves `eframe`/`winit` spinning in `ControlFlow::Poll`.
fn should_repaint_for_ui_command(cmd: &UiCommand, popover_hwnd: isize) -> bool {
    match cmd {
        UiCommand::ShowPopover | UiCommand::Quit => true,
        UiCommand::HidePopover => popover_hwnd != 0 && win_window::is_window_visible(popover_hwnd),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_cfg_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir()
            .join(format!("klickr_state_test_{}_{}", label, nanos))
            .join("config.json")
    }

    #[test]
    fn status_recomputes_priority_across_error_mute_mic_excluded() {
        let path = temp_cfg_path("priority");
        let cfg = AppConfig {
            excluded_exes: vec!["discord.exe".to_string()],
            ..AppConfig::default()
        };
        let state = AppState::new(cfg.clone(), Vec::new(), path.clone());
        assert_eq!(state.current_status(), AppStatus::Active);

        state.set_fg_exe_name("discord.exe".to_string());
        assert_eq!(state.current_status(), AppStatus::ExcludedApp);
        assert_eq!(state.status_detail(), "discord.exe");

        state.set_mic_state(true, Some("Zoom.exe".to_string()));
        assert_eq!(state.current_status(), AppStatus::MicActive);
        assert_eq!(state.status_detail(), "Zoom.exe");

        state.set_mic_state(false, None);
        assert_eq!(state.current_status(), AppStatus::ExcludedApp);
        assert_eq!(state.status_detail(), "discord.exe");

        state.set_audio_error(Some("No output device".to_string()));
        assert_eq!(state.current_status(), AppStatus::Error);
        assert_eq!(state.status_detail(), "No output device");

        state.set_audio_error(None);
        state.set_pack_error(Some("No sound packs found".to_string()));
        assert_eq!(state.current_status(), AppStatus::Error);
        assert_eq!(state.status_detail(), "No sound packs found");

        state.set_pack_error(None);
        state.set_fg_exe_name("notepad.exe".to_string());
        assert_eq!(state.current_status(), AppStatus::Active);
        assert_eq!(state.status_detail(), "");

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn hide_popover_command_skips_repaint_when_already_hidden() {
        assert!(should_repaint_for_ui_command(&UiCommand::ShowPopover, 0));
        assert!(should_repaint_for_ui_command(&UiCommand::Quit, 0));
        assert!(!should_repaint_for_ui_command(&UiCommand::HidePopover, 0));
    }

    #[test]
    fn ui_commands_queue_and_drain_in_fifo_order() {
        let path = temp_cfg_path("cmds");
        let state = AppState::new(AppConfig::default(), Vec::new(), path.clone());
        state.send_ui_command(UiCommand::ShowPopover);
        state.send_ui_command(UiCommand::HidePopover);
        state.send_ui_command(UiCommand::Quit);

        let drained = state.drain_ui_commands();
        assert_eq!(
            drained,
            vec![
                UiCommand::ShowPopover,
                UiCommand::HidePopover,
                UiCommand::Quit,
            ]
        );
        assert!(state.drain_ui_commands().is_empty());

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn hook_cache_flags_track_mute_mic_and_excluded_app_state() {
        let path = temp_cfg_path("hook_cache");
        let cfg = AppConfig {
            excluded_exes: vec!["discord.exe".to_string()],
            ..AppConfig::default()
        };
        let state = AppState::new(cfg.clone(), Vec::new(), path.clone());
        assert!(!state.is_hook_paused());
        assert!(!state.is_fg_excluded_cached());

        state.set_fg_exe_name("Discord.exe".to_string());
        assert!(state.is_fg_excluded_cached());
        assert!(!state.is_hook_paused());

        state.set_mic_state(true, Some("Zoom.exe".to_string()));
        assert!(state.is_hook_paused());

        state.set_mic_state(false, None);
        assert!(!state.is_hook_paused());

        let muted = AppConfig {
            is_enabled: false,
            ..cfg
        };
        state.update_config(muted);
        assert!(state.is_hook_paused());
        assert!(state.is_fg_excluded_cached());

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn slider_saves_debounce_but_important_changes_and_flush_persist() {
        let path = temp_cfg_path("debounce");
        let state = AppState::new(AppConfig::default(), Vec::new(), path.clone());

        // First update writes asynchronously on the dedicated writer thread.
        let mut cfg = state.config_snapshot();
        cfg.volume = 0.30;
        state.update_config(cfg);
        state.flush_config_save();
        assert!((AppConfig::load_from_path(&path).volume - 0.30).abs() < 1e-9);

        // Rapid burst of slider ticks coalesces cleanly to latest value.
        for i in 1..=20 {
            let mut cfg = state.config_snapshot();
            cfg.volume = 0.30 + (i as f64) * 0.005;
            state.update_config(cfg);
        }
        assert!((AppConfig::load_from_path(&path).volume - 0.30).abs() < 1e-9);
        state.flush_config_save();
        assert!((AppConfig::load_from_path(&path).volume - 0.40).abs() < 1e-9);

        // Important changes (mute) wake the writer immediately without waiting for debounce.
        let mut cfg = state.config_snapshot();
        cfg.volume = 0.32;
        state.update_config(cfg);
        let mut cfg = state.config_snapshot();
        cfg.is_enabled = false;
        state.update_config(cfg);
        let deadline = Instant::now() + Duration::from_millis(250);
        let mut persisted = false;
        while Instant::now() < deadline {
            let on_disk = AppConfig::load_from_path(&path);
            if !on_disk.is_enabled && (on_disk.volume - 0.32).abs() < 1e-9 {
                persisted = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            persisted,
            "urgent save should persist well before SAVE_DEBOUNCE"
        );

        // Drop flushes any pending debounced update automatically.
        let mut cfg = state.config_snapshot();
        cfg.volume = 0.55;
        state.update_config(cfg);
        drop(state);
        assert!((AppConfig::load_from_path(&path).volume - 0.55).abs() < 1e-9);

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn flush_config_save_falls_back_sync_when_writer_exited() {
        let path = temp_cfg_path("writer_exited");
        let state = AppState::new(AppConfig::default(), Vec::new(), path.clone());
        if let Some(handle) = state.save_writer_thread.as_ref() {
            let _ = handle;
        }
        {
            let (lock, cvar) = &*state.save_writer;
            let mut guard = lock.lock().unwrap();
            guard.shutdown = true;
            cvar.notify_all();
        }
        let deadline = Instant::now() + Duration::from_millis(250);
        while Instant::now() < deadline {
            if state.save_writer.0.lock().unwrap().exited {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut cfg = state.config_snapshot();
        cfg.volume = 0.42;
        state.update_config(cfg);
        state.flush_config_save();
        assert!((AppConfig::load_from_path(&path).volume - 0.42).abs() < 1e-9);

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn demo_stop_advances_generation_and_clears_snapshot() {
        let path = temp_cfg_path("demo_stop");
        let state = Arc::new(AppState::new(
            AppConfig::default(),
            Vec::new(),
            path.clone(),
        ));
        state.set_demo_snapshot(Some(DemoSnapshot {
            active: true,
            mode: DemoMode::TourAll,
            pack_id: "holy-panda".to_string(),
            pack_name: "Holy Panda".to_string(),
            pack_type: "tactile".to_string(),
            pack_index: 0,
            pack_total: 14,
            char_index: Some(1),
            phrase: "hello".to_string(),
            paused_between_packs: false,
        }));
        let gen_before = state.demo_generation.load(Ordering::Acquire);
        state.stop_demo();
        assert!(state.demo_generation.load(Ordering::Acquire) > gen_before);
        assert!(state.demo_snapshot().is_none());

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn apply_skip_wraps_forward_and_backward_including_multi_skips() {
        assert_eq!(apply_skip(0, 1, 14), 1);
        assert_eq!(apply_skip(0, 2, 14), 2);
        assert_eq!(apply_skip(13, 2, 14), 1);
        assert_eq!(apply_skip(0, -1, 14), 13);
        assert_eq!(apply_skip(1, -3, 14), 12);
        assert_eq!(apply_skip(0, -28, 14), 0);
        assert_eq!(apply_skip(0, 5, 0), 0);
    }

    #[test]
    fn select_pack_missing_id_preserves_existing_selection() {
        let path = temp_cfg_path("missing_pack");
        let cfg = AppConfig {
            selected_pack_id: "holy-panda".to_string(),
            ..AppConfig::default()
        };
        let state = Arc::new(AppState::new(cfg, Vec::new(), path.clone()));
        state.select_pack("does-not-exist");
        assert_eq!(state.config_snapshot().selected_pack_id, "holy-panda");
        assert!(state.pack_error().is_some());

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn demo_commit_guard_rejects_stale_generation_writes() {
        let path = temp_cfg_path("demo_stale");
        let state = Arc::new(AppState::new(
            AppConfig::default(),
            Vec::new(),
            path.clone(),
        ));
        let stale_gen = state.demo_generation.load(Ordering::Acquire);
        state.stop_demo();
        let ok = commit_demo_pack_and_snapshot(
            &state,
            stale_gen,
            None,
            Some(DemoSnapshot {
                active: true,
                mode: DemoMode::SinglePack,
                pack_id: "holy-panda".to_string(),
                pack_name: "Holy Panda".to_string(),
                pack_type: "Tactile".to_string(),
                pack_index: 0,
                pack_total: 1,
                char_index: Some(0),
                phrase: "hello".to_string(),
                paused_between_packs: false,
            }),
        );
        assert!(!ok);
        assert!(state.demo_snapshot().is_none());

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
