use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::velocity::VelocityMode;

pub const DEFAULT_PACK_ID: &str = "holy-panda";
pub const DEFAULT_VOLUME: f64 = 0.80;
pub const DEFAULT_SENSITIVITY: f64 = 1.0;
pub const DEFAULT_TONE_BALANCE: f64 = 0.0;
pub const DEFAULT_RELEASE_VOLUME: f64 = 0.55;
pub const DEFAULT_SPATIAL_WIDTH: f64 = 0.6;
pub const DEFAULT_REVERB_MIX: f64 = 0.0;
/// Current on-disk config schema. Bump when a field changes meaning (not for
/// purely additive fields, which serde defaults already tolerate).
pub const CURRENT_SCHEMA_VERSION: u32 = 1;

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn default_true() -> bool {
    true
}
fn default_false() -> bool {
    false
}
fn default_pack_id() -> String {
    DEFAULT_PACK_ID.to_string()
}
fn default_volume() -> f64 {
    DEFAULT_VOLUME
}
fn default_sensitivity() -> f64 {
    DEFAULT_SENSITIVITY
}
fn default_tone_balance() -> f64 {
    DEFAULT_TONE_BALANCE
}
fn default_release_volume() -> f64 {
    DEFAULT_RELEASE_VOLUME
}
fn default_spatial_width() -> f64 {
    DEFAULT_SPATIAL_WIDTH
}
fn default_reverb_mix() -> f64 {
    DEFAULT_REVERB_MIX
}
fn default_schema_version() -> u32 {
    // Legacy files have no schema_version; they are schema 1 by definition.
    CURRENT_SCHEMA_VERSION
}

/// User configuration persisted atomically to `%APPDATA%\Klickr\config.json`
/// (or `$XDG_CONFIG_HOME/klickr/config.json` on Unix).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_true")]
    pub is_enabled: bool,
    #[serde(default = "default_volume")]
    pub volume: f64,
    #[serde(default = "default_pack_id")]
    pub selected_pack_id: String,
    #[serde(default)]
    pub velocity_mode: VelocityMode,
    #[serde(default = "default_sensitivity")]
    pub sensitivity: f64,
    #[serde(default = "default_tone_balance")]
    pub tone_balance: f64,
    #[serde(default = "default_true")]
    pub release_enabled: bool,
    #[serde(default = "default_release_volume")]
    pub release_volume: f64,
    #[serde(default = "default_true")]
    pub spatial_audio: bool,
    #[serde(default = "default_spatial_width")]
    pub spatial_width: f64,
    #[serde(default = "default_reverb_mix")]
    pub reverb_mix: f64,
    #[serde(default = "default_true")]
    pub pitch_variation: bool,
    #[serde(default = "default_true")]
    pub play_modifier_keys: bool,
    #[serde(default = "default_false")]
    pub play_key_repeat: bool,
    #[serde(default = "default_true")]
    pub auto_mute_on_mic: bool,
    #[serde(default = "default_true")]
    pub hotkey_enabled: bool,
    #[serde(default)]
    pub excluded_exes: Vec<String>,
    #[serde(default = "default_false")]
    pub has_shown_welcome: bool,
    #[serde(default = "default_false")]
    pub always_on_top: bool,
    /// Unknown fields from a newer Klickr version, preserved verbatim on
    /// re-save so downgrading never silently destroys newer settings.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            is_enabled: true,
            volume: DEFAULT_VOLUME,
            selected_pack_id: DEFAULT_PACK_ID.to_string(),
            velocity_mode: VelocityMode::Cadence,
            sensitivity: DEFAULT_SENSITIVITY,
            tone_balance: DEFAULT_TONE_BALANCE,
            release_enabled: true,
            release_volume: DEFAULT_RELEASE_VOLUME,
            spatial_audio: true,
            spatial_width: DEFAULT_SPATIAL_WIDTH,
            reverb_mix: DEFAULT_REVERB_MIX,
            pitch_variation: true,
            play_modifier_keys: true,
            play_key_repeat: false,
            auto_mute_on_mic: true,
            hotkey_enabled: true,
            excluded_exes: Vec::new(),
            has_shown_welcome: false,
            always_on_top: false,
            extra: serde_json::Map::new(),
        }
    }
}

impl AppConfig {
    /// Clamps every numeric field to safe bounds and normalizes string fields.
    pub fn sanitized(mut self) -> Self {
        // 0 is never written by any released version; treat it as legacy v1.
        // A higher version is left untouched: unknown fields ride along in
        // `extra`, and stamping it down would lie about the file's origin.
        if self.schema_version == 0 {
            self.schema_version = CURRENT_SCHEMA_VERSION;
        }
        self.volume = clamp_finite(self.volume, 0.0, 1.0, DEFAULT_VOLUME);
        let trimmed_pack = self.selected_pack_id.trim();
        self.selected_pack_id = if trimmed_pack.is_empty() {
            DEFAULT_PACK_ID.to_string()
        } else {
            trimmed_pack.to_string()
        };
        self.sensitivity = clamp_finite(self.sensitivity, 0.4, 2.0, DEFAULT_SENSITIVITY);
        self.tone_balance = clamp_finite(self.tone_balance, -1.0, 1.0, DEFAULT_TONE_BALANCE);
        self.release_volume = clamp_finite(self.release_volume, 0.0, 1.0, DEFAULT_RELEASE_VOLUME);
        self.spatial_width = clamp_finite(self.spatial_width, 0.0, 1.0, DEFAULT_SPATIAL_WIDTH);
        self.reverb_mix = clamp_finite(self.reverb_mix, 0.0, 0.25, DEFAULT_REVERB_MIX);
        self.excluded_exes = normalize_exes(self.excluded_exes);
        self
    }

    /// Loads config from `path`, backing up any corrupt JSON to sibling `.bak` before
    /// falling back to defaults.
    pub fn load_from_path(path: &Path) -> Self {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(_) => return Self::default(),
        };
        match serde_json::from_slice::<AppConfig>(&bytes) {
            Ok(cfg) => cfg.sanitized(),
            Err(_) => {
                backup_corrupt_config(path, &bytes);
                Self::default()
            }
        }
    }

    /// Loads config from `path`, distinguishing missing files from transient read errors.
    pub fn load_from_path_checked(path: &Path) -> Result<Self, String> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(format!(
                    "Could not read config file '{}': {err}",
                    path.display()
                ));
            }
        };
        match serde_json::from_slice::<AppConfig>(&bytes) {
            Ok(cfg) => Ok(cfg.sanitized()),
            Err(_) => {
                backup_corrupt_config(path, &bytes);
                Ok(Self::default())
            }
        }
    }

    /// Loads config without modifying or backing up the file on parse errors.
    /// Ideal for live hot-reload/merge where an external editor may briefly truncate the file.
    pub fn load_from_path_strict(path: &Path) -> Result<Self, String> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(format!(
                    "Could not read config file '{}': {err}",
                    path.display()
                ));
            }
        };
        serde_json::from_slice::<AppConfig>(&bytes)
            .map(AppConfig::sanitized)
            .map_err(|err| format!("Could not parse config file '{}': {err}", path.display()))
    }

    /// Atomically persists sanitized config JSON via sibling temp file + rename.
    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        let sanitized = self.clone().sanitized();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }

        let json = serde_json::to_vec_pretty(&sanitized)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        // Unique per-process/per-save temp name: a fixed `config.json.tmp`
        // races when the daemon and a CLI invocation save concurrently.
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(
            "{}.{}.{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("config.json"),
            std::process::id(),
            seq
        );
        let tmp_path = path.with_file_name(tmp_name);

        let write_result = (|| -> std::io::Result<()> {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&json)?;
            file.write_all(b"\n")?;
            file.flush()?;
            file.sync_all()?;
            drop(file);
            rename_with_retry(&tmp_path, path)?;
            Ok(())
        })();

        if write_result.is_err() {
            let _ = fs::remove_file(&tmp_path);
        }
        write_result
    }

    /// Returns whether `exe_name` matches any configured excluded executable.
    /// Matching is ASCII case-insensitive and accepts names with or without `.exe`.
    pub fn is_excluded_exe(&self, exe_name: &str) -> bool {
        let target = normalize_exe_token(exe_name);
        if target.is_empty() {
            return false;
        }
        let target_stem = target.strip_suffix(".exe").unwrap_or(&target);
        self.excluded_exes.iter().any(|entry| {
            let norm = normalize_exe_token(entry);
            let entry_stem = norm.strip_suffix(".exe").unwrap_or(&norm);
            norm == target || entry_stem == target_stem
        })
    }
}

fn rename_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..5u64 {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(err)
                if attempt < 4
                    && matches!(
                        err.kind(),
                        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::AlreadyExists
                    ) =>
            {
                last_err = Some(err);
                std::thread::sleep(std::time::Duration::from_millis(15 * (attempt + 1)));
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

fn backup_corrupt_config(path: &Path, bytes: &[u8]) {
    let bak_name = format!(
        "{}.bak",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json")
    );
    let bak_path = path.with_file_name(bak_name);
    if fs::rename(path, &bak_path).is_err() {
        let _ = fs::write(&bak_path, bytes);
    }
}

/// Returns `%APPDATA%\Klickr` on Windows, or `$XDG_CONFIG_HOME/klickr`
/// (falling back to `$HOME/.config/klickr`) on non-Windows platforms.
pub fn app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            if !appdata.is_empty() {
                return PathBuf::from(appdata).join("Klickr");
            }
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            if !profile.is_empty() {
                return PathBuf::from(profile)
                    .join("AppData")
                    .join("Roaming")
                    .join("Klickr");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("klickr");
        }
        PathBuf::from(".").join("Klickr")
    }
    #[cfg(not(windows))]
    {
        resolve_non_windows_app_data_dir(
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )
    }
}

#[cfg(not(windows))]
fn resolve_non_windows_app_data_dir(
    xdg_config_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> PathBuf {
    if let Some(xdg) = xdg_config_home {
        let candidate = match xdg.to_str() {
            Some(s) => {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(trimmed))
                }
            }
            None => {
                if xdg.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(xdg))
                }
            }
        };
        if let Some(path) = candidate {
            if path.is_absolute() {
                return path.join("klickr");
            }
        }
    }
    if let Some(home_dir) = home {
        if !home_dir.is_empty() {
            return PathBuf::from(home_dir).join(".config").join("klickr");
        }
    }
    PathBuf::from(".").join("Klickr")
}

pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn custom_packs_dir() -> PathBuf {
    app_data_dir().join("SoundPacks")
}

fn clamp_finite(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if !value.is_finite() {
        return fallback;
    }
    value.clamp(min, max)
}

fn normalize_exe_token(raw: &str) -> String {
    let trimmed = raw.trim();
    // Strip any directory prefix if a user pasted a full path.
    let base = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
    base.to_ascii_lowercase()
}

fn normalize_exes(raw: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in raw {
        let norm = normalize_exe_token(&entry);
        if norm.is_empty() || out.iter().any(|existing| existing == &norm) {
            continue;
        }
        out.push(norm);
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir()
            .join(format!("klickr_cfg_test_{}_{}", label, nanos))
            .join("config.json")
    }

    #[test]
    fn round_trip_persists_and_loads_config() {
        let path = temp_config_path("roundtrip");
        let cfg = AppConfig {
            is_enabled: false,
            volume: 0.42,
            selected_pack_id: "topre".to_string(),
            velocity_mode: VelocityMode::Fixed,
            sensitivity: 1.5,
            tone_balance: -0.6,
            release_enabled: false,
            release_volume: 0.35,
            spatial_audio: false,
            spatial_width: 0.85,
            reverb_mix: 0.18,
            pitch_variation: false,
            play_modifier_keys: false,
            play_key_repeat: true,
            auto_mute_on_mic: false,
            hotkey_enabled: false,
            excluded_exes: vec![
                "C:\\Games\\Valorant.EXE".to_string(),
                "discord.exe".to_string(),
            ],
            has_shown_welcome: true,
            ..AppConfig::default()
        };

        cfg.save_to_path(&path).expect("save should succeed");
        let loaded = AppConfig::load_from_path(&path);
        assert_eq!(loaded, cfg.sanitized());
        assert_eq!(loaded.excluded_exes, vec!["discord.exe", "valorant.exe"]);
        assert!((loaded.reverb_mix - 0.18).abs() < 1e-6);
        assert!(loaded.has_shown_welcome);

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn clamping_sanitizes_out_of_range_and_non_finite_values() {
        let dirty = AppConfig {
            volume: 5.0,
            selected_pack_id: "   ".to_string(),
            sensitivity: f64::NAN,
            tone_balance: -99.0,
            release_volume: -0.5,
            spatial_width: f64::INFINITY,
            reverb_mix: 0.9,
            excluded_exes: vec![
                "  Zoom.exe ".to_string(),
                "zoom.exe".to_string(),
                "".to_string(),
            ],
            ..AppConfig::default()
        };

        let clean = dirty.sanitized();
        assert_eq!(clean.volume, 1.0);
        assert_eq!(clean.selected_pack_id, DEFAULT_PACK_ID);
        assert_eq!(clean.sensitivity, DEFAULT_SENSITIVITY);
        assert_eq!(clean.tone_balance, -1.0);
        assert_eq!(clean.release_volume, 0.0);
        assert_eq!(clean.spatial_width, DEFAULT_SPATIAL_WIDTH);
        assert_eq!(clean.reverb_mix, 0.25);
        assert_eq!(clean.excluded_exes, vec!["zoom.exe"]);

        let negative_reverb = AppConfig {
            reverb_mix: -0.5,
            ..AppConfig::default()
        }
        .sanitized();
        assert_eq!(negative_reverb.reverb_mix, 0.0);

        let nan_reverb = AppConfig {
            reverb_mix: f64::NAN,
            ..AppConfig::default()
        }
        .sanitized();
        assert_eq!(nan_reverb.reverb_mix, DEFAULT_REVERB_MIX);
    }

    #[test]
    fn excluded_exe_matching_is_case_and_extension_insensitive() {
        let cfg = AppConfig {
            excluded_exes: vec!["Discord.exe".to_string(), "obs64".to_string()],
            ..AppConfig::default()
        }
        .sanitized();

        assert!(cfg.is_excluded_exe("discord.exe"));
        assert!(cfg.is_excluded_exe("DISCORD"));
        assert!(cfg.is_excluded_exe("C:\\Program Files\\obs\\obs64.exe"));
        assert!(!cfg.is_excluded_exe("notepad.exe"));
        assert!(!cfg.is_excluded_exe(""));
    }

    #[test]
    fn missing_or_corrupt_json_backs_up_to_bak_and_returns_defaults() {
        let path = temp_config_path("corrupt");
        let bak_path = path.with_file_name("config.json.bak");
        assert_eq!(AppConfig::load_from_path(&path), AppConfig::default());
        assert!(!bak_path.exists());

        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).expect("mkdir");
        }
        let corrupt_bytes = b"{not valid json!!";
        fs::write(&path, corrupt_bytes).expect("write");
        let loaded = AppConfig::load_from_path(&path);
        assert_eq!(loaded, AppConfig::default());
        assert!(!loaded.has_shown_welcome);
        assert_eq!(loaded.reverb_mix, DEFAULT_REVERB_MIX);
        assert!(
            bak_path.is_file(),
            "corrupt config.json should be backed up to .bak"
        );
        assert_eq!(fs::read(&bak_path).expect("read bak"), corrupt_bytes);

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn legacy_json_without_new_fields_loads_defaults_for_reverb_and_welcome() {
        let path = temp_config_path("legacy");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).expect("mkdir");
        }
        fs::write(&path, br#"{"volume": 0.65, "selected_pack_id": "topre"}"#).expect("write");
        let loaded = AppConfig::load_from_path(&path);
        assert!((loaded.volume - 0.65).abs() < 1e-6);
        assert_eq!(loaded.selected_pack_id, "topre");
        assert_eq!(loaded.reverb_mix, DEFAULT_REVERB_MIX);
        assert!(!loaded.has_shown_welcome);

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn schema_version_defaults_for_legacy_and_unknown_fields_survive_round_trip() {
        let path = temp_config_path("schema");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).expect("mkdir");
        }
        // Legacy file: no schema_version at all.
        fs::write(&path, br#"{"volume": 0.5}"#).expect("write");
        assert_eq!(
            AppConfig::load_from_path(&path).schema_version,
            CURRENT_SCHEMA_VERSION
        );

        // File from a hypothetical newer version: unknown field must be
        // preserved verbatim through load + save, not silently dropped.
        fs::write(
            &path,
            br#"{"schema_version": 99, "volume": 0.5, "future_knob": {"nested": [1, 2]}}"#,
        )
        .expect("write");
        let loaded = AppConfig::load_from_path(&path);
        assert_eq!(loaded.schema_version, 99);
        loaded.save_to_path(&path).expect("save");
        let text = fs::read_to_string(&path).expect("read back");
        assert!(
            text.contains("\"future_knob\""),
            "unknown field lost: {text}"
        );
        assert!(
            text.contains("\"schema_version\": 99"),
            "version restamped: {text}"
        );
        // No temp file may be left behind after a successful atomic save.
        let leftovers: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("read_dir")
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "temp files left behind: {leftovers:?}"
        );

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_windows_app_data_respects_xdg_config_home() {
        assert_eq!(
            resolve_non_windows_app_data_dir(
                Some(std::ffi::OsStr::new("/tmp/xdg-cfg")),
                Some(std::ffi::OsStr::new("/home/tester")),
            ),
            PathBuf::from("/tmp/xdg-cfg/klickr")
        );
        // Empty or relative XDG_CONFIG_HOME falls back per XDG Base Directory spec.
        assert_eq!(
            resolve_non_windows_app_data_dir(
                Some(std::ffi::OsStr::new("   ")),
                Some(std::ffi::OsStr::new("/home/tester")),
            ),
            PathBuf::from("/home/tester/.config/klickr")
        );
        assert_eq!(
            resolve_non_windows_app_data_dir(
                Some(std::ffi::OsStr::new("relative/cfg")),
                Some(std::ffi::OsStr::new("/home/tester")),
            ),
            PathBuf::from("/home/tester/.config/klickr")
        );
        assert_eq!(
            resolve_non_windows_app_data_dir(None, Some(std::ffi::OsStr::new("/home/tester"))),
            PathBuf::from("/home/tester/.config/klickr")
        );
    }
}
