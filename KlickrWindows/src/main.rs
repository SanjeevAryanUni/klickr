#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod apps;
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
mod state;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod win_window;

#[cfg(windows)]
use std::ffi::OsStr;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
#[cfg(windows)]
use std::ptr;
#[cfg(windows)]
use std::sync::Arc;

#[cfg(windows)]
use eframe::egui;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::CreateMutexW;

#[cfg(windows)]
use klickr::config::{config_file_path, AppConfig};
#[cfg(windows)]
use klickr::dsp::LoadedPack;
#[cfg(windows)]
use klickr::pack::load_all_packs;

#[cfg(windows)]
use crate::state::AppState;

#[cfg(windows)]
const BRAND_ICON_64_RGBA: &[u8] = include_bytes!("../assets/icon_64.rgba");

#[cfg(windows)]
fn main() {
    // Enforce a single running instance per user session.
    // When launched a second time, surface the existing instance's popover instead of exiting silently.
    let mutex_name: Vec<u16> = OsStr::new("Local\\KlickrWindowsMutex")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mutex = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
    if !mutex.is_null() && unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        tray::signal_existing_instance();
        unsafe {
            CloseHandle(mutex);
        }
        return;
    }

    let cfg_path = config_file_path();
    let (initial_cfg, load_err) = match AppConfig::load_from_path_checked(&cfg_path) {
        Ok(cfg) => (cfg, None),
        Err(err) => (AppConfig::default(), Some(err)),
    };
    let packs = load_all_packs();

    // Fall back to the first available pack if the configured pack was removed.
    let selected_pack = packs
        .iter()
        .find(|p| p.id == initial_cfg.selected_pack_id)
        .or_else(|| packs.first())
        .cloned();

    let state = Arc::new(AppState::new(initial_cfg, packs, cfg_path));
    if let Some(err) = load_err {
        state.set_save_error(Some(err));
    }
    if let Some(pack) = selected_pack {
        if let Some(loaded) = LoadedPack::from_pack(&pack) {
            state.mixer.set_pack(Arc::new(loaded));
            state.set_pack_error(None);
        } else {
            state.set_pack_error(Some(format!(
                "Failed to load sound pack \"{}\" — verify WAV files inside SoundPacks",
                pack.name
            )));
        }
    } else {
        state.set_pack_error(Some(
            "No sound packs found — place the SoundPacks folder next to klickr.exe".to_string(),
        ));
    }

    let mut audio_out = audio::AudioOutput::start(Arc::clone(&state));
    state.set_audio_rebuild_signal(audio_out.rebuild_handle());
    let mic_state = Arc::clone(&state);
    let mut mic_mon = mic_monitor::MicMonitor::start(
        Arc::clone(&state),
        Arc::new(move |active, _app_name| {
            let cfg = mic_state.config_snapshot();
            if active && cfg.is_enabled && cfg.auto_mute_on_mic {
                hook::reset_tracker();
            }
        }),
    );
    let mut kb_hook = hook::KeyboardHook::start(Arc::clone(&state));
    let mut tray_handle = tray::run_tray_thread(Arc::clone(&state));

    let icon_data = egui::IconData {
        rgba: BRAND_ICON_64_RGBA.to_vec(),
        width: 64,
        height: 64,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([ui::POPOVER_WIDTH, ui::POPOVER_HEIGHT])
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_title("Klickr")
            .with_icon(Arc::new(icon_data)),
        ..Default::default()
    };

    let ui_state = Arc::clone(&state);
    let _ = eframe::run_native(
        "Klickr",
        options,
        Box::new(move |cc| Ok(Box::new(ui::KlickrApp::new(cc, Arc::clone(&ui_state))))),
    );

    // Graceful teardown in reverse startup order (removes tray icon cleanly).
    tray_handle.stop();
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
    eprintln!(
        "klickr-windows targets Windows (build on Windows with `cargo build --release`). Run `cargo test` to execute cross-platform unit tests."
    );
}
