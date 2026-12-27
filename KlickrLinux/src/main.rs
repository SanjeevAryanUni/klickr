#[cfg(target_os = "linux")]
mod audio;
#[cfg(target_os = "linux")]
mod evdev_input;
mod evdev_map;
mod hotkey;
#[cfg(target_os = "linux")]
mod mic_monitor;
mod mic_parse;
mod pack_lookup;
mod service;

use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::process::ExitCode;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
#[cfg(target_os = "linux")]
use std::sync::{Arc, Mutex, RwLock};
#[cfg(target_os = "linux")]
use std::thread;
use std::time::SystemTime;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use klickr::config::{config_file_path, AppConfig};
#[cfg(target_os = "linux")]
use klickr::dsp::{LoadedPack, Mixer};
use klickr::velocity::VelocityMode;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const TONE_THOCK: f64 = -0.6;
const TONE_NEUTRAL: f64 = 0.0;
const TONE_CLACK: f64 = 0.6;

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum AppStatus {
    Active = 0,
    Muted = 1,
    MicActive = 2,
}

#[cfg(target_os = "linux")]
impl AppStatus {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => AppStatus::Active,
            1 => AppStatus::Muted,
            2 => AppStatus::MicActive,
            _ => AppStatus::Muted,
        }
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn read_config_stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta.modified().ok()?;
    Some((mtime, meta.len()))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn merge_enabled_with_disk_config(
    path: &Path,
    fallback: &AppConfig,
    target_enabled: bool,
) -> AppConfig {
    let mut cfg = if path.is_file() {
        match AppConfig::load_from_path_strict(path) {
            Ok(loaded) => loaded,
            Err(_) => fallback.clone(),
        }
    } else {
        fallback.clone()
    };
    cfg.is_enabled = target_enabled;
    cfg.sanitized()
}

#[cfg(target_os = "linux")]
pub struct AppState {
    pub mixer: Arc<Mixer>,
    /// `Arc` snapshot publication: the evdev reader clones a pointer per
    /// keystroke instead of the whole config (String + Vec).
    config: RwLock<Arc<AppConfig>>,
    config_path: PathBuf,
    config_stamp: Mutex<Option<(SystemTime, u64)>>,
    config_update_lock: Mutex<()>,
    status: AtomicU8,
    mic_active: Arc<AtomicBool>,
    start_instant: Instant,
}

#[cfg(target_os = "linux")]
impl AppState {
    pub fn new(initial_config: AppConfig) -> Self {
        let config_path = config_file_path();
        let initial_stamp = read_config_stamp(&config_path);
        let clean = initial_config.sanitized();
        let mixer = Arc::new(Mixer::new());
        mixer.set_tone_balance(clean.tone_balance);
        mixer.set_reverb_mix(clean.reverb_mix);
        let initial_status = if clean.is_enabled {
            AppStatus::Active
        } else {
            AppStatus::Muted
        };
        Self {
            mixer,
            config: RwLock::new(Arc::new(clean)),
            config_path,
            config_stamp: Mutex::new(initial_stamp),
            config_update_lock: Mutex::new(()),
            status: AtomicU8::new(initial_status as u8),
            mic_active: Arc::new(AtomicBool::new(false)),
            start_instant: Instant::now(),
        }
    }

    pub fn uptime_seconds(&self) -> f64 {
        self.start_instant.elapsed().as_secs_f64()
    }

    pub fn config_snapshot(&self) -> AppConfig {
        (*self.config_snapshot_arc()).clone()
    }

    /// Cheap `Arc` clone of the current config for hot paths (evdev reader).
    pub fn config_snapshot_arc(&self) -> Arc<AppConfig> {
        self.config
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(AppConfig::default()))
    }

    fn apply_loaded_pack_if_changed(&self, prev_pack_id: &str, next_pack_id: &str) {
        if prev_pack_id == next_pack_id {
            return;
        }
        let packs = pack_lookup::load_all_packs();
        let selected = packs
            .iter()
            .find(|p| p.id == next_pack_id)
            .or_else(|| packs.first());
        if let Some(pack) = selected {
            if let Some(loaded) = LoadedPack::from_pack(pack) {
                self.mixer.set_pack(Arc::new(loaded));
                eprintln!("[klickr] Switched pack: {} ({})", pack.name, pack.id);
            } else {
                eprintln!(
                    "[klickr] Warning: failed to decode sound pack '{}'",
                    pack.id
                );
            }
        }
    }

    fn update_config_locked(&self, next: AppConfig) {
        let clean = next.sanitized();
        let prev_pack_id = self.config_snapshot().selected_pack_id;
        self.mixer.set_tone_balance(clean.tone_balance);
        self.mixer.set_reverb_mix(clean.reverb_mix);
        self.apply_loaded_pack_if_changed(&prev_pack_id, &clean.selected_pack_id);
        if let Ok(mut guard) = self.config.write() {
            *guard = Arc::new(clean.clone());
        }
        // Surface save failures instead of silently dropping them: a CLI
        // toggle that never reaches disk looks like a daemon bug otherwise.
        if let Err(err) = clean.save_to_path(&self.config_path) {
            eprintln!("[klickr] Warning: failed to save config: {err}");
        }
        if let Ok(mut stamp_guard) = self.config_stamp.lock() {
            *stamp_guard = read_config_stamp(&self.config_path);
        }
    }

    /// Re-reads `config.json` from disk before applying a hotkey mute toggle so
    /// concurrent CLI edits (`--pack`, `--volume`, etc.) are never clobbered.
    pub fn toggle_enabled_from_disk(&self, target_enabled: bool) -> AppConfig {
        let _guard = self
            .config_update_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let current = self.config_snapshot();
        let merged = merge_enabled_with_disk_config(&self.config_path, &current, target_enabled);
        self.update_config_locked(merged.clone());
        merged
    }

    /// Reloads `config.json` when its mtime or size changes on disk (e.g. after CLI updates).
    pub fn reload_config_if_changed(&self) -> bool {
        let _guard = self
            .config_update_lock
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(disk_stamp) = read_config_stamp(&self.config_path) else {
            return false;
        };
        let changed = self
            .config_stamp
            .lock()
            .map(|g| *g != Some(disk_stamp))
            .unwrap_or(false);
        if !changed {
            return false;
        }

        let next = match AppConfig::load_from_path_strict(&self.config_path) {
            Ok(cfg) => cfg,
            Err(err) => {
                eprintln!(
                    "[klickr] Warning: skipping config reload due to read/parse error: {err}"
                );
                return false;
            }
        };
        let prev = self.config_snapshot();
        self.mixer.set_tone_balance(next.tone_balance);
        self.mixer.set_reverb_mix(next.reverb_mix);
        self.apply_loaded_pack_if_changed(&prev.selected_pack_id, &next.selected_pack_id);

        if let Ok(mut guard) = self.config.write() {
            *guard = Arc::new(next.clone());
        }
        if let Ok(mut stamp_guard) = self.config_stamp.lock() {
            *stamp_guard = Some(disk_stamp);
        }

        if !next.is_enabled {
            self.set_status(AppStatus::Muted);
        } else if next.auto_mute_on_mic && self.is_mic_active() {
            self.set_status(AppStatus::MicActive);
        } else {
            self.set_status(AppStatus::Active);
        }
        true
    }

    pub fn current_status(&self) -> AppStatus {
        AppStatus::from_u8(self.status.load(Ordering::Acquire))
    }

    pub fn set_status(&self, next: AppStatus) {
        self.status.store(next as u8, Ordering::Release);
    }

    pub fn is_mic_active(&self) -> bool {
        self.mic_active.load(Ordering::Acquire)
    }
}

#[derive(Debug, Default, PartialEq)]
struct ConfigUpdates {
    is_enabled: Option<bool>,
    pack_id: Option<String>,
    volume: Option<f64>,
    tone_balance: Option<f64>,
    velocity_mode: Option<VelocityMode>,
    auto_mute_on_mic: Option<bool>,
    release_enabled: Option<bool>,
    spatial_audio: Option<bool>,
    pitch_variation: Option<bool>,
}

impl ConfigUpdates {
    fn is_empty(&self) -> bool {
        self.is_enabled.is_none()
            && self.pack_id.is_none()
            && self.volume.is_none()
            && self.tone_balance.is_none()
            && self.velocity_mode.is_none()
            && self.auto_mute_on_mic.is_none()
            && self.release_enabled.is_none()
            && self.spatial_audio.is_none()
            && self.pitch_variation.is_none()
    }

    fn apply_to(&self, cfg: &mut AppConfig) {
        if let Some(enabled) = self.is_enabled {
            cfg.is_enabled = enabled;
        }
        if let Some(ref pack_id) = self.pack_id {
            cfg.selected_pack_id = pack_id.clone();
        }
        if let Some(vol) = self.volume {
            cfg.volume = vol;
        }
        if let Some(tone) = self.tone_balance {
            cfg.tone_balance = tone;
        }
        if let Some(mode) = self.velocity_mode {
            cfg.velocity_mode = mode;
        }
        if let Some(mic_mute) = self.auto_mute_on_mic {
            cfg.auto_mute_on_mic = mic_mute;
        }
        if let Some(rel) = self.release_enabled {
            cfg.release_enabled = rel;
        }
        if let Some(spatial) = self.spatial_audio {
            cfg.spatial_audio = spatial;
        }
        if let Some(pitch) = self.pitch_variation {
            cfg.pitch_variation = pitch;
        }
    }
}

#[derive(Debug, Default, PartialEq)]
struct CliOptions {
    show_help: bool,
    show_version: bool,
    show_status: bool,
    list_packs: bool,
    run_test: bool,
    install_service: bool,
    uninstall_service: bool,
    doctor: bool,
    updates: ConfigUpdates,
}

impl CliOptions {
    fn has_standalone_command(&self) -> bool {
        self.show_help
            || self.show_version
            || self.show_status
            || self.list_packs
            || self.run_test
            || self.install_service
            || self.uninstall_service
            || self.doctor
    }
}

fn parse_args(args: &[String]) -> Result<CliOptions, String> {
    let mut opts = CliOptions::default();
    let mut i = 0;

    while i < args.len() {
        let raw = &args[i];
        let (flag, inline_val) = match raw.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k, Some(v)),
            _ => (raw.as_str(), None),
        };

        let mut next_value = |name: &str| -> Result<String, String> {
            if let Some(v) = inline_val {
                return Ok(v.to_string());
            }
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| format!("missing value for {name}"))
        };

        match flag {
            "--help" | "-h" => opts.show_help = true,
            "--version" | "-V" => opts.show_version = true,
            "--status" => opts.show_status = true,
            "--enable" => opts.updates.is_enabled = Some(true),
            "--disable" => opts.updates.is_enabled = Some(false),
            "--list-packs" => opts.list_packs = true,
            "--test" => opts.run_test = true,
            "--install-service" => opts.install_service = true,
            "--uninstall-service" => opts.uninstall_service = true,
            "--doctor" => opts.doctor = true,
            "--pack" => {
                let val = next_value("--pack")?;
                let trimmed = val.trim();
                if trimmed.is_empty() {
                    return Err("--pack requires a non-empty pack id".to_string());
                }
                opts.updates.pack_id = Some(trimmed.to_string());
            }
            "--volume" => {
                let val = next_value("--volume")?;
                let pct: f64 = val
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid --volume value '{val}' (expected 0-100)"))?;
                if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
                    return Err(format!("invalid --volume value '{val}' (expected 0-100)"));
                }
                opts.updates.volume = Some(pct / 100.0);
            }
            "--tone" => {
                let val = next_value("--tone")?;
                let tone = match val.trim().to_ascii_lowercase().as_str() {
                    "thock" => TONE_THOCK,
                    "neutral" => TONE_NEUTRAL,
                    "clack" => TONE_CLACK,
                    _ => {
                        return Err(format!(
                            "invalid --tone value '{val}' (expected thock|neutral|clack)"
                        ))
                    }
                };
                opts.updates.tone_balance = Some(tone);
            }
            "--mode" => {
                let val = next_value("--mode")?;
                let mode = match val.trim().to_ascii_lowercase().as_str() {
                    "cadence" => VelocityMode::Cadence,
                    "fixed" => VelocityMode::Fixed,
                    _ => {
                        return Err(format!(
                            "invalid --mode value '{val}' (expected cadence|fixed)"
                        ))
                    }
                };
                opts.updates.velocity_mode = Some(mode);
            }
            "--mic-mute" => {
                opts.updates.auto_mute_on_mic =
                    Some(parse_on_off("--mic-mute", &next_value("--mic-mute")?)?);
            }
            "--release" => {
                opts.updates.release_enabled =
                    Some(parse_on_off("--release", &next_value("--release")?)?);
            }
            "--spatial" => {
                opts.updates.spatial_audio =
                    Some(parse_on_off("--spatial", &next_value("--spatial")?)?);
            }
            "--pitch" => {
                opts.updates.pitch_variation =
                    Some(parse_on_off("--pitch", &next_value("--pitch")?)?);
            }
            other => {
                return Err(format!("unknown argument '{other}' (try --help)"));
            }
        }

        i += 1;
    }

    Ok(opts)
}

fn parse_on_off(flag: &str, raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(format!("invalid {flag} value '{raw}' (expected on|off)")),
    }
}

fn print_help() {
    println!(
        "\
klickr {VERSION} — Velocity-sensitive mechanical keyboard acoustics for Linux

Usage:
  klickr [OPTIONS]

Running with no options starts the foreground daemon (Wayland-native via evdev
+ PipeWire/ALSA). Press Ctrl+Shift+M to toggle mute, or Ctrl+C to quit.

Options:
  -h, --help                   Show this help text and exit
  -V, --version                Print version and exit
      --status                 Print active state, pack, DSP settings, systemd, and audio/mic summary
      --enable                 Enable keystroke sounds (updates config.json; live-reloaded)
      --disable                Disable/mute keystroke sounds (updates config.json; live-reloaded)
      --list-packs             List built-in and custom Schema v2 sound packs
      --pack <id>              Select and persist sound pack
      --volume <0-100>         Set master volume percentage (0 = true silence)
      --tone <thock|neutral|clack>
                               Set 1-pole tilt EQ tone balance
      --mode <cadence|fixed>   Set velocity estimation mode
      --mic-mute <on|off>      Auto-mute while a microphone is capturing
      --release <on|off>       Toggle key-up release sounds
      --spatial <on|off>       Toggle QWERTY stereo panning
      --pitch <on|off>         Toggle subtle natural pitch variation
      --test                   Play one preview keystroke via default output
      --install-service        Install and enable systemd user service
      --uninstall-service      Disable and remove systemd user service
      --doctor                 Diagnose packs, audio output, evdev, and mic monitor

Config: {}
Custom packs: {}",
        config_file_path().display(),
        klickr::config::custom_packs_dir().display()
    );
}

fn list_packs(cfg: &AppConfig) {
    let packs = pack_lookup::load_all_packs();
    if packs.is_empty() {
        eprintln!("No sound packs found.");
        return;
    }

    for pack in &packs {
        let active = if pack.id == cfg.selected_pack_id {
            "*"
        } else {
            " "
        };
        let origin = if pack.is_custom { " [custom]" } else { "" };
        let release = if pack.has_release_sounds() {
            "press+release"
        } else {
            "press-only"
        };
        println!(
            "{active} {:<20} {:<24} {:<10} ({release}){origin}",
            pack.id, pack.name, pack.pack_type
        );
    }
}

fn apply_config_updates(opts: &CliOptions, cfg: &mut AppConfig) -> Result<(), String> {
    apply_config_updates_to_path(opts, cfg, &config_file_path())
}

fn apply_config_updates_to_path(
    opts: &CliOptions,
    cfg: &mut AppConfig,
    cfg_path: &Path,
) -> Result<(), String> {
    if let Some(ref pack_id) = opts.updates.pack_id {
        let packs = pack_lookup::load_all_packs();
        if !packs.iter().any(|p| p.id == *pack_id) {
            return Err(format!(
                "sound pack '{pack_id}' not found (run `klickr --list-packs`)"
            ));
        }
    }

    opts.updates.apply_to(cfg);
    let clean = cfg.clone().sanitized();
    clean
        .save_to_path(cfg_path)
        .map_err(|e| format!("failed to save config {}: {e}", cfg_path.display()))?;
    *cfg = clean;
    println!("Saved config to {}", cfg_path.display());
    Ok(())
}

fn format_tone_label(tone: f64) -> String {
    if tone <= -0.25 {
        format!("thock ({tone:+.2})")
    } else if tone >= 0.25 {
        format!("clack ({tone:+.2})")
    } else {
        format!("neutral ({tone:+.2})")
    }
}

fn format_config_status_lines(cfg: &AppConfig, pack_label: &str, unit_status: &str) -> Vec<String> {
    let enabled_str = if cfg.is_enabled {
        "enabled"
    } else {
        "disabled"
    };
    let volume_pct = (cfg.volume * 100.0).round() as u32;
    let reverb_pct = (cfg.reverb_mix * 100.0).round() as u32;
    vec![
        format!("State: {enabled_str}"),
        format!("Pack: {pack_label}"),
        format!("Volume: {volume_pct}%"),
        format!("Tone: {}", format_tone_label(cfg.tone_balance)),
        format!("Velocity mode: {}", cfg.velocity_mode.display_name()),
        format!("Reverb: {reverb_pct}%"),
        format!("Systemd unit: {unit_status}"),
    ]
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opts = match parse_args(&args) {
        Ok(o) => o,
        Err(msg) => {
            eprintln!("error: {msg}");
            return ExitCode::FAILURE;
        }
    };

    if opts.show_help {
        print_help();
        return ExitCode::SUCCESS;
    }
    if opts.show_version {
        println!("klickr {VERSION}");
        return ExitCode::SUCCESS;
    }

    let cfg_path = config_file_path();
    let mut cfg = AppConfig::load_from_path(&cfg_path);

    if !opts.updates.is_empty() {
        if let Err(msg) = apply_config_updates(&opts, &mut cfg) {
            eprintln!("error: {msg}");
            return ExitCode::FAILURE;
        }
    }

    if opts.list_packs {
        list_packs(&cfg);
        return ExitCode::SUCCESS;
    }

    if opts.install_service || opts.uninstall_service {
        #[cfg(target_os = "linux")]
        {
            let res = if opts.install_service {
                service::install_service()
            } else {
                service::uninstall_service()
            };
            return match res {
                Ok(()) => ExitCode::SUCCESS,
                Err(msg) => {
                    eprintln!("error: {msg}");
                    ExitCode::FAILURE
                }
            };
        }
        #[cfg(not(target_os = "linux"))]
        {
            eprintln!(
                "systemd user service management is only supported on Linux (unit template is unit-tested cross-platform)."
            );
            return ExitCode::FAILURE;
        }
    }

    if opts.doctor {
        run_doctor(&cfg);
        return ExitCode::SUCCESS;
    }

    if opts.show_status {
        run_status(&cfg);
        return ExitCode::SUCCESS;
    }

    if opts.run_test {
        return run_test(&cfg);
    }

    // Exit after applying config-only flags (e.g. `klickr --pack topre --volume 70`).
    if !opts.updates.is_empty() && !opts.has_standalone_command() {
        return ExitCode::SUCCESS;
    }

    run_daemon(cfg)
}

#[cfg(target_os = "linux")]
fn run_test(cfg: &AppConfig) -> ExitCode {
    let packs = pack_lookup::load_all_packs();
    let Some(pack) = packs
        .iter()
        .find(|p| p.id == cfg.selected_pack_id)
        .or_else(|| packs.first())
    else {
        eprintln!("error: no sound packs found");
        return ExitCode::FAILURE;
    };

    if pack.id != cfg.selected_pack_id {
        eprintln!(
            "note: configured pack '{}' not found; previewing '{}'",
            cfg.selected_pack_id, pack.id
        );
    }

    let Some(loaded) = LoadedPack::from_pack(pack) else {
        eprintln!("error: failed to decode sound pack '{}'", pack.id);
        return ExitCode::FAILURE;
    };
    let Some(preview) = loaded.preview_buffer() else {
        eprintln!(
            "error: sound pack '{}' has no previewable press sample",
            pack.id
        );
        return ExitCode::FAILURE;
    };

    if cfg.volume <= 0.001 {
        eprintln!("note: volume is currently 0% (silent); adjust with --volume <1-100>");
    }

    let mixer = Arc::new(Mixer::new());
    mixer.set_tone_balance(cfg.tone_balance);
    mixer.set_reverb_mix(cfg.reverb_mix);
    let mut audio_out = audio::AudioOutput::start(Arc::clone(&mixer));
    // Give PipeWire/ALSA a moment to open the default output stream before triggering.
    thread::sleep(Duration::from_millis(120));
    println!("Playing preview for '{}' ({})...", pack.name, pack.id);
    mixer.trigger_preview(preview, cfg.volume);
    thread::sleep(Duration::from_millis(450));
    audio_out.stop();
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn run_test(_cfg: &AppConfig) -> ExitCode {
    eprintln!(
        "klickr-linux targets Linux (build on Linux with `cargo build --release`). Run `cargo test` to execute cross-platform unit tests."
    );
    ExitCode::FAILURE
}

#[cfg(target_os = "linux")]
fn run_status(cfg: &AppConfig) {
    let packs = pack_lookup::load_all_packs();
    let pack_label = match packs.iter().find(|p| p.id == cfg.selected_pack_id) {
        Some(pack) => format!("{} ({})", pack.name, pack.id),
        None => format!("{} (not found)", cfg.selected_pack_id),
    };
    let unit = service::unit_status();
    println!("klickr {VERSION} status");
    for line in format_config_status_lines(cfg, &pack_label, &unit) {
        println!("{line}");
    }
    match audio::check_output_device() {
        Ok((name, rate, ch, fmt)) => {
            println!("Audio output: {name} ({rate} Hz, {ch} ch, {fmt})");
        }
        Err(err) => println!("Audio output: unavailable ({err})"),
    }
    let (has_alsa, has_wpctl, mic_active) = mic_monitor::availability_summary();
    println!(
        "Mic auto-mute: {} (capturing={}, alsa={}, wpctl={})",
        if cfg.auto_mute_on_mic { "on" } else { "off" },
        if mic_active { "yes" } else { "no" },
        if has_alsa { "yes" } else { "no" },
        if has_wpctl { "yes" } else { "no" },
    );
    println!("Config: {}", config_file_path().display());
}

#[cfg(not(target_os = "linux"))]
fn run_status(cfg: &AppConfig) {
    let packs = pack_lookup::load_all_packs();
    let pack_label = match packs.iter().find(|p| p.id == cfg.selected_pack_id) {
        Some(pack) => format!("{} ({})", pack.name, pack.id),
        None => format!("{} (not found)", cfg.selected_pack_id),
    };
    let unit = service::unit_status();
    println!("klickr {VERSION} status (non-Linux host)");
    for line in format_config_status_lines(cfg, &pack_label, &unit) {
        println!("{line}");
    }
    println!("Audio/Mic: available on Linux only");
    println!("Config: {}", config_file_path().display());
}

#[cfg(target_os = "linux")]
fn run_doctor(cfg: &AppConfig) {
    println!("klickr {VERSION} doctor");
    println!("Config: {}", config_file_path().display());
    println!(
        "Enabled: {}",
        if cfg.is_enabled {
            "yes"
        } else {
            "no (disabled)"
        }
    );
    println!("Systemd unit: {}", service::unit_status());

    let (built_in_dir, packs) = pack_lookup::load_all_packs_with_dir();
    match built_in_dir {
        Some(dir) => println!("Built-in packs dir: {} (ok)", dir.display()),
        None => println!("Built-in packs dir: NOT FOUND"),
    }
    let custom_count = packs.iter().filter(|p| p.is_custom).count();
    let selected_found = packs.iter().any(|p| p.id == cfg.selected_pack_id);
    println!(
        "Sound packs: {} total ({} custom); selected '{}' ({})",
        packs.len(),
        custom_count,
        cfg.selected_pack_id,
        if selected_found {
            "ok"
        } else {
            "missing, will fall back"
        }
    );

    match audio::check_output_device() {
        Ok((name, rate, ch, fmt)) => {
            println!("Audio output: {name} ({rate} Hz, {ch} ch, {fmt}) (ok)");
        }
        Err(err) => println!("Audio output: UNAVAILABLE ({err})"),
    }

    let report = evdev_input::doctor_report();
    println!(
        "evdev nodes: {} total, {} readable, {} permission-denied, {} keyboards detected",
        report.total_nodes, report.readable_nodes, report.denied_nodes, report.keyboard_devices
    );
    println!(
        "input group: {}",
        if report.in_input_group {
            "yes (broad device access)"
        } else {
            "no (unnecessary if a keyboard is already readable)"
        }
    );
    if report.keyboard_devices == 0 && report.denied_nodes > 0 {
        println!("Ask for read access to your keyboard. The input group grants broader access to programs running as your user.");
    }

    let (has_alsa, has_wpctl, mic_active) = mic_monitor::availability_summary();
    println!(
        "Mic monitor: /proc/asound={}, wpctl={}, currently_capturing={}",
        if has_alsa { "yes" } else { "no" },
        if has_wpctl { "yes" } else { "no" },
        if mic_active { "yes" } else { "no" }
    );
}

#[cfg(not(target_os = "linux"))]
fn run_doctor(cfg: &AppConfig) {
    println!("klickr {VERSION} doctor (non-Linux host)");
    println!("Config: {}", config_file_path().display());
    println!(
        "Enabled: {}",
        if cfg.is_enabled {
            "yes"
        } else {
            "no (disabled)"
        }
    );
    println!("Systemd unit: {}", service::unit_status());
    let (built_in_dir, packs) = pack_lookup::load_all_packs_with_dir();
    match built_in_dir {
        Some(dir) => println!("Built-in packs dir: {} (ok)", dir.display()),
        None => println!("Built-in packs dir: NOT FOUND"),
    }
    println!(
        "Sound packs: {} total; selected '{}'",
        packs.len(),
        cfg.selected_pack_id
    );
    println!("Note: audio output, evdev input, and mic monitoring run on Linux only.");
}

#[cfg(target_os = "linux")]
fn run_daemon(initial_cfg: AppConfig) -> ExitCode {
    let packs = pack_lookup::load_all_packs();
    let selected_pack = packs
        .iter()
        .find(|p| p.id == initial_cfg.selected_pack_id)
        .or_else(|| packs.first())
        .cloned();

    let state = Arc::new(AppState::new(initial_cfg.clone()));
    if let Some(pack) = selected_pack {
        if let Some(loaded) = LoadedPack::from_pack(&pack) {
            state.mixer.set_pack(Arc::new(loaded));
            eprintln!(
                "[klickr] Pack: {} ({}) | Volume: {}% | Mode: {} | Hotkey: Ctrl+Shift+M",
                pack.name,
                pack.id,
                (initial_cfg.volume * 100.0).round() as u32,
                initial_cfg.velocity_mode.display_name()
            );
        } else {
            eprintln!(
                "[klickr] Warning: failed to decode sound pack '{}'",
                pack.id
            );
        }
    } else {
        eprintln!("[klickr] Warning: no sound packs found; running silent");
    }

    let running = Arc::new(AtomicBool::new(true));
    let signal_running = Arc::clone(&running);
    if let Err(err) = ctrlc::set_handler(move || {
        signal_running.store(false, Ordering::Release);
    }) {
        eprintln!("[klickr] Warning: failed to install signal handler: {err}");
    }

    let mut audio_out = audio::AudioOutput::start(Arc::clone(&state.mixer));
    let mut evdev_mon = evdev_input::EvdevMonitor::start(Arc::clone(&state));
    let mic_tracker = evdev_mon.tracker();
    let mic_state = Arc::clone(&state);
    let mut mic_mon = mic_monitor::MicMonitor::start(
        Arc::clone(&state.mic_active),
        Arc::new(move |active| {
            let cfg = mic_state.config_snapshot();
            if cfg.is_enabled && cfg.auto_mute_on_mic {
                if active {
                    evdev_input::reset_keys(&mic_tracker);
                    mic_state.set_status(AppStatus::MicActive);
                    eprintln!("[klickr] Paused (microphone active)");
                } else if mic_state.current_status() == AppStatus::MicActive {
                    mic_state.set_status(AppStatus::Active);
                    eprintln!("[klickr] Resumed (microphone idle)");
                }
            }
        }),
    );

    eprintln!("[klickr] Running in foreground (press Ctrl+C to quit).");
    let mut tick = 0u32;
    while running.load(Ordering::Acquire) {
        thread::sleep(Duration::from_millis(100));
        tick = tick.wrapping_add(1);
        if tick.is_multiple_of(10) && state.reload_config_if_changed() {
            let updated = state.config_snapshot();
            eprintln!(
                "[klickr] Reloaded config (pack={}, volume={}%, tone={:.2})",
                updated.selected_pack_id,
                (updated.volume * 100.0).round() as u32,
                updated.tone_balance
            );
        }
    }

    eprintln!("[klickr] Shutting down...");
    evdev_mon.stop();
    mic_mon.stop();
    audio_out.stop();
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn run_daemon(_initial_cfg: AppConfig) -> ExitCode {
    eprintln!(
        "klickr-linux targets Linux (build on Linux with `cargo build --release`). Run `cargo test` to execute cross-platform unit tests."
    );
    ExitCode::SUCCESS
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    fn s(items: &[&str]) -> Vec<String> {
        items.iter().map(|i| (*i).to_string()).collect()
    }

    #[test]
    fn parses_config_and_action_flags() {
        let opts = parse_args(&s(&[
            "--pack",
            "cherry-mx-blue",
            "--volume=75",
            "--tone",
            "thock",
            "--mode",
            "fixed",
            "--mic-mute",
            "off",
            "--release=on",
            "--spatial",
            "off",
            "--pitch",
            "on",
            "--test",
        ]))
        .expect("valid flags");

        assert_eq!(opts.updates.pack_id.as_deref(), Some("cherry-mx-blue"));
        assert_eq!(opts.updates.volume, Some(0.75));
        assert_eq!(opts.updates.tone_balance, Some(TONE_THOCK));
        assert_eq!(opts.updates.velocity_mode, Some(VelocityMode::Fixed));
        assert_eq!(opts.updates.auto_mute_on_mic, Some(false));
        assert_eq!(opts.updates.release_enabled, Some(true));
        assert_eq!(opts.updates.spatial_audio, Some(false));
        assert_eq!(opts.updates.pitch_variation, Some(true));
        assert!(opts.run_test);
    }

    #[test]
    fn rejects_invalid_and_missing_values() {
        assert!(parse_args(&s(&["--volume", "150"])).is_err());
        assert!(parse_args(&s(&["--volume", "-1"])).is_err());
        assert!(parse_args(&s(&["--volume", "NaN"])).is_err());
        assert!(parse_args(&s(&["--tone", "bright"])).is_err());
        assert!(parse_args(&s(&["--mode", "accel"])).is_err());
        assert!(parse_args(&s(&["--mic-mute", "maybe"])).is_err());
        assert!(parse_args(&s(&["--pack"])).is_err());
        assert!(parse_args(&s(&["--unknown"])).is_err());
    }

    #[test]
    fn hotkey_toggle_preserves_concurrent_disk_config_edits() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("klickr_linux_merge_{nanos}"));
        let cfg_path = dir.join("config.json");

        let in_memory = AppConfig::default();
        let mut on_disk = AppConfig::default();
        on_disk.selected_pack_id = "topre".to_string();
        on_disk.volume = 0.42;
        on_disk.tone_balance = -0.6;
        on_disk.reverb_mix = 0.15;
        on_disk.save_to_path(&cfg_path).expect("save disk config");

        assert!(read_config_stamp(&cfg_path).is_some());

        let merged = merge_enabled_with_disk_config(&cfg_path, &in_memory, false);
        assert!(!merged.is_enabled);
        assert_eq!(merged.selected_pack_id, "topre");
        assert!((merged.volume - 0.42).abs() < 1e-6);
        assert!((merged.tone_balance - (-0.6)).abs() < 1e-6);
        assert!((merged.reverb_mix - 0.15).abs() < 1e-6);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_status_enable_and_disable_flags() {
        let status_opts = parse_args(&s(&["--status"])).expect("parse --status");
        assert!(status_opts.show_status);
        assert!(status_opts.has_standalone_command());
        assert!(status_opts.updates.is_empty());

        let enable_opts = parse_args(&s(&["--enable"])).expect("parse --enable");
        assert_eq!(enable_opts.updates.is_enabled, Some(true));
        assert!(!enable_opts.has_standalone_command());
        assert!(!enable_opts.updates.is_empty());

        let disable_opts = parse_args(&s(&["--disable"])).expect("parse --disable");
        assert_eq!(disable_opts.updates.is_enabled, Some(false));
        assert!(!disable_opts.has_standalone_command());
        assert!(!disable_opts.updates.is_empty());
    }

    #[test]
    fn enable_and_disable_persist_atomically_without_clobbering_other_fields() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("klickr_linux_toggle_{nanos}"));
        let cfg_path = dir.join("config.json");

        let mut cfg = AppConfig::default();
        cfg.selected_pack_id = "topre".to_string();
        cfg.volume = 0.65;
        cfg.reverb_mix = 0.12;
        cfg.save_to_path(&cfg_path).expect("save initial config");

        let disable_opts = parse_args(&s(&["--disable"])).expect("parse --disable");
        apply_config_updates_to_path(&disable_opts, &mut cfg, &cfg_path).expect("apply --disable");
        let loaded_disabled = AppConfig::load_from_path(&cfg_path);
        assert!(!loaded_disabled.is_enabled);
        assert_eq!(loaded_disabled.selected_pack_id, "topre");
        assert!((loaded_disabled.volume - 0.65).abs() < 1e-6);

        let enable_opts = parse_args(&s(&["--enable"])).expect("parse --enable");
        apply_config_updates_to_path(&enable_opts, &mut cfg, &cfg_path).expect("apply --enable");
        let loaded_enabled = AppConfig::load_from_path(&cfg_path);
        assert!(loaded_enabled.is_enabled);
        assert_eq!(loaded_enabled.selected_pack_id, "topre");
        assert!((loaded_enabled.reverb_mix - 0.12).abs() < 1e-6);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_config_status_lines_includes_all_fields() {
        let mut cfg = AppConfig::default();
        cfg.is_enabled = false;
        cfg.volume = 0.75;
        cfg.tone_balance = TONE_THOCK;
        cfg.velocity_mode = VelocityMode::Fixed;
        cfg.reverb_mix = 0.10;

        let lines = format_config_status_lines(&cfg, "Holy Panda (holy-panda)", "enabled, active");
        let joined = lines.join("\n");
        assert!(joined.contains("State: disabled"));
        assert!(joined.contains("Pack: Holy Panda (holy-panda)"));
        assert!(joined.contains("Volume: 75%"));
        assert!(joined.contains("Tone: thock (-0.60)"));
        assert!(joined.contains("Velocity mode: Fixed Medium"));
        assert!(joined.contains("Reverb: 10%"));
        assert!(joined.contains("Systemd unit: enabled, active"));
    }
}
