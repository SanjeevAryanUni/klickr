#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod hook;
#[cfg(windows)]
mod hotkey;
#[cfg(windows)]
mod mic_monitor;
#[cfg(windows)]
mod tray;

#[cfg(windows)]
use std::ffi::OsStr;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::ptr;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
#[cfg(windows)]
use std::sync::{Arc, RwLock};
#[cfg(windows)]
use std::time::Instant;

#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CreateMutexW;

#[cfg(windows)]
use klickr::config::{config_file_path, AppConfig};
#[cfg(windows)]
use klickr::dsp::{LoadedPack, Mixer};
#[cfg(windows)]
use klickr::pack::{load_all_packs, SoundPack};

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AppStatus {
    Active = 0,
    Muted = 1,
    MicActive = 2,
    ExcludedApp = 3,
}

#[cfg(windows)]
impl AppStatus {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => AppStatus::Active,
            1 => AppStatus::Muted,
            2 => AppStatus::MicActive,
            3 => AppStatus::ExcludedApp,
            _ => AppStatus::Muted,
        }
    }
}

#[cfg(windows)]
pub struct AppState {
    pub mixer: Arc<Mixer>,
    config: RwLock<AppConfig>,
    packs: RwLock<Vec<SoundPack>>,
    status: AtomicU8,
    mic_active: Arc<AtomicBool>,
    load_generation: AtomicU64,
    preview_generation: AtomicU64,
    tray_hwnd: AtomicUsize,
    start_instant: Instant,
}

#[cfg(windows)]
impl AppState {
    pub fn new(initial_config: AppConfig, packs: Vec<SoundPack>) -> Self {
        let mixer = Arc::new(Mixer::new());
        mixer.set_tone_balance(initial_config.tone_balance);
        let initial_status = if initial_config.is_enabled {
            AppStatus::Active
        } else {
            AppStatus::Muted
        };
        Self {
            mixer,
            config: RwLock::new(initial_config),
            packs: RwLock::new(packs),
            status: AtomicU8::new(initial_status as u8),
            mic_active: Arc::new(AtomicBool::new(false)),
            load_generation: AtomicU64::new(0),
            preview_generation: AtomicU64::new(0),
            tray_hwnd: AtomicUsize::new(0),
            start_instant: Instant::now(),
        }
    }

    pub fn uptime_seconds(&self) -> f64 {
        self.start_instant.elapsed().as_secs_f64()
    }

    pub fn config_snapshot(&self) -> AppConfig {
        self.config
            .read()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn update_config(&self, next: AppConfig) {
        let clean = next.sanitized();
        self.mixer.set_tone_balance(clean.tone_balance);
        if let Ok(mut guard) = self.config.write() {
            *guard = clean.clone();
        }
        let _ = clean.save_to_path(&config_file_path());
    }

    pub fn packs_snapshot(&self) -> Vec<SoundPack> {
        self.packs.read().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn replace_packs(&self, next: Vec<SoundPack>) {
        if let Ok(mut guard) = self.packs.write() {
            *guard = next;
        }
    }

    pub fn current_status(&self) -> AppStatus {
        AppStatus::from_u8(self.status.load(Ordering::Acquire))
    }

    pub fn set_status(&self, next: AppStatus) {
        let prev = self.status.swap(next as u8, Ordering::AcqRel);
        if prev != next as u8 {
            tray::notify_status_changed(self);
        }
    }

    pub fn is_mic_active(&self) -> bool {
        self.mic_active.load(Ordering::Acquire)
    }

    pub fn set_tray_hwnd(&self, hwnd: usize) {
        self.tray_hwnd.store(hwnd, Ordering::Release);
    }

    pub fn next_preview_generation(&self) -> u64 {
        self.preview_generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn current_preview_generation(&self) -> u64 {
        self.preview_generation.load(Ordering::Acquire)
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
}

#[cfg(windows)]
fn main() {
    // Enforce a single running instance per user session.
    let mutex_name: Vec<u16> = OsStr::new("Local\\KlickrWindowsMutex")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mutex = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
    if !mutex.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            CloseHandle(mutex);
        }
        return;
    }

    let cfg_path = config_file_path();
    let initial_cfg = AppConfig::load_from_path(&cfg_path);
    let packs = load_all_packs();

    // Fall back to the first available pack if the configured pack was removed.
    let selected_pack = packs
        .iter()
        .find(|p| p.id == initial_cfg.selected_pack_id)
        .or_else(|| packs.first())
        .cloned();

    let state = Arc::new(AppState::new(initial_cfg, packs));
    if let Some(pack) = selected_pack {
        if let Some(loaded) = LoadedPack::from_pack(&pack) {
            state.mixer.set_pack(Arc::new(loaded));
        }
    }

    let mut audio_out = audio::AudioOutput::start(Arc::clone(&state.mixer));
    let mic_flag = Arc::clone(&state.mic_active);
    let mic_state = Arc::clone(&state);
    let mut mic_mon = mic_monitor::MicMonitor::start(
        mic_flag,
        Arc::new(move |active| {
            let cfg = mic_state.config_snapshot();
            if cfg.is_enabled && cfg.auto_mute_on_mic {
                if active {
                    hook::reset_tracker();
                    mic_state.set_status(AppStatus::MicActive);
                } else if mic_state.current_status() == AppStatus::MicActive {
                    mic_state.set_status(AppStatus::Active);
                }
            }
        }),
    );
    let mut kb_hook = hook::KeyboardHook::start(Arc::clone(&state));

    // Blocks on the Win32 tray message loop until Quit.
    tray::run_tray_loop(Arc::clone(&state));

    // Graceful teardown in reverse startup order.
    kb_hook.stop();
    mic_mon.stop();
    audio_out.stop();

    if !mutex.is_null() {
        unsafe {
            CloseHandle(mutex);
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("klickr-windows targets Windows (build on Windows with `cargo build --release`). Run `cargo test` to execute cross-platform unit tests.");
}
