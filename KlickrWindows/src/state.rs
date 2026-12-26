use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use eframe::egui;

use klickr::config::AppConfig;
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
struct SaveDebounce {
    last_save: Option<Instant>,
    pending: Option<AppConfig>,
}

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
    hook_error: RwLock<Option<String>>,
    hotkey_error: RwLock<Option<String>>,
    save_error: Arc<RwLock<Option<String>>>,
    save_debounce: Arc<Mutex<SaveDebounce>>,
    load_generation: AtomicU64,
    preview_generation: AtomicU64,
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
            hook_error: RwLock::new(None),
            hotkey_error: RwLock::new(None),
            save_error: Arc::new(RwLock::new(None)),
            save_debounce: Arc::new(Mutex::new(SaveDebounce::default())),
            load_generation: AtomicU64::new(0),
            preview_generation: AtomicU64::new(0),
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
            || prev.has_shown_welcome != clean.has_shown_welcome;
        self.mixer.set_tone_balance(clean.tone_balance);
        self.mixer.set_reverb_mix(clean.reverb_mix);
        if let Ok(mut guard) = self.config.write() {
            *guard = Arc::new(clean.clone());
        }
        self.persist_config(clean, important);
        self.recompute_status();
        tray::notify_status_changed(self);
    }

    fn persist_config(&self, clean: AppConfig, important: bool) {
        enum Action {
            SaveNow,
            Coalesced { spawn_flush: bool },
        }
        let action = {
            let Ok(mut debounce) = self.save_debounce.lock() else {
                // Poisoned lock: fall back to saving right now.
                Self::save_config_now(&self.config_path, &clean, &self.save_error);
                return;
            };
            let due = important
                || debounce
                    .last_save
                    .map(|t| t.elapsed() >= SAVE_DEBOUNCE)
                    .unwrap_or(true);
            if due {
                debounce.pending = None;
                debounce.last_save = Some(Instant::now());
                Action::SaveNow
            } else {
                let first_pending = debounce.pending.is_none();
                debounce.pending = Some(clean.clone());
                Action::Coalesced {
                    spawn_flush: first_pending,
                }
            }
        };
        match action {
            Action::SaveNow => {
                Self::save_config_now(&self.config_path, &clean, &self.save_error);
            }
            Action::Coalesced { spawn_flush: true } => {
                let debounce = Arc::clone(&self.save_debounce);
                let path = self.config_path.clone();
                let save_error = Arc::clone(&self.save_error);
                std::thread::spawn(move || {
                    std::thread::sleep(SAVE_DEBOUNCE + Duration::from_millis(50));
                    let pending = debounce.lock().ok().and_then(|mut d| {
                        let pending = d.pending.take();
                        if pending.is_some() {
                            d.last_save = Some(Instant::now());
                        }
                        pending
                    });
                    if let Some(cfg) = pending {
                        Self::save_config_now(&path, &cfg, &save_error);
                    }
                });
            }
            // A flush thread from the first coalesced update is already
            // sleeping and will pick up this latest pending value.
            Action::Coalesced { spawn_flush: false } => {}
        }
    }

    fn save_config_now(
        path: &std::path::Path,
        cfg: &AppConfig,
        save_error: &Arc<RwLock<Option<String>>>,
    ) {
        let result = cfg.save_to_path(path);
        if let Ok(mut guard) = save_error.write() {
            *guard = result.err().map(|e| e.to_string());
        }
    }

    /// Synchronously writes any debounced config still waiting (quit/drop).
    pub fn flush_config_save(&self) {
        let pending = self
            .save_debounce
            .lock()
            .ok()
            .and_then(|mut d| d.pending.take());
        if let Some(cfg) = pending {
            Self::save_config_now(&self.config_path, &cfg, &self.save_error);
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
        let packs = self.packs_snapshot();
        let found = packs
            .iter()
            .find(|p| p.id == pack_id)
            .or_else(|| packs.iter().find(|p| p.id.eq_ignore_ascii_case(pack_id)))
            .cloned();

        let resolved_id = found
            .as_ref()
            .map(|p| p.id.clone())
            .unwrap_or_else(|| pack_id.to_string());

        let mut cfg = self.config_snapshot();
        cfg.selected_pack_id = resolved_id;
        self.update_config(cfg);

        if let Some(pack) = found {
            self.load_pack_async(pack.clone());
            self.preview_pack(&pack);
        }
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

    pub fn set_status_detail(&self, detail: String) {
        let mut changed = false;
        if let Ok(mut guard) = self.status_detail.write() {
            if *guard != detail {
                *guard = detail;
                changed = true;
            }
        }
        if changed {
            tray::notify_status_changed(self);
            self.request_repaint_if_visible();
        }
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
        if let Ok(mut guard) = self.ui_commands.lock() {
            guard.push(cmd);
        }
        self.request_repaint();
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
            if let Some(loaded) = LoadedPack::from_pack(&pack) {
                if state.load_generation.load(Ordering::Acquire) == generation {
                    state.mixer.set_pack(Arc::new(loaded));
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

        self.set_status_detail(next_detail);
        self.apply_status(next_status);
    }

    fn apply_status(&self, next: AppStatus) {
        let prev = self.status.swap(next as u8, Ordering::AcqRel);
        if prev != next as u8 {
            tray::notify_status_changed(self);
            self.request_repaint_if_visible();
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        // Never lose the final slider position to the save debounce.
        self.flush_config_save();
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
        state.set_fg_exe_name("notepad.exe".to_string());
        assert_eq!(state.current_status(), AppStatus::Active);
        assert_eq!(state.status_detail(), "");

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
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

        // First update saves immediately (no prior save timestamp).
        let mut cfg = state.config_snapshot();
        cfg.volume = 0.30;
        state.update_config(cfg);
        assert!((AppConfig::load_from_path(&path).volume - 0.30).abs() < 1e-9);

        // A rapid follow-up (slider tick) is coalesced, not yet on disk...
        let mut cfg = state.config_snapshot();
        cfg.volume = 0.31;
        state.update_config(cfg);
        assert!((AppConfig::load_from_path(&path).volume - 0.30).abs() < 1e-9);

        // ...until flushed.
        state.flush_config_save();
        assert!((AppConfig::load_from_path(&path).volume - 0.31).abs() < 1e-9);

        // Important changes (mute) bypass the debounce window.
        let mut cfg = state.config_snapshot();
        cfg.volume = 0.32;
        state.update_config(cfg);
        let mut cfg = state.config_snapshot();
        cfg.is_enabled = false;
        state.update_config(cfg);
        let on_disk = AppConfig::load_from_path(&path);
        assert!(!on_disk.is_enabled);
        assert!((on_disk.volume - 0.32).abs() < 1e-9);

        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
