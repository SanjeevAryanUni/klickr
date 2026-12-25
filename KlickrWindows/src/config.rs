use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::velocity::VelocityMode;

pub const DEFAULT_PACK_ID: &str = "holy-panda";
pub const DEFAULT_VOLUME: f64 = 0.80;
pub const DEFAULT_SENSITIVITY: f64 = 1.0;
pub const DEFAULT_TONE_BALANCE: f64 = 0.0;
pub const DEFAULT_RELEASE_VOLUME: f64 = 0.55;
pub const DEFAULT_SPATIAL_WIDTH: f64 = 0.6;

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

/// User configuration persisted atomically to `%APPDATA%\Klickr\config.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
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
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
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
            pitch_variation: true,
            play_modifier_keys: true,
            play_key_repeat: false,
            auto_mute_on_mic: true,
            hotkey_enabled: true,
            excluded_exes: Vec::new(),
        }
    }
}

impl AppConfig {
    /// Clamps every numeric field to safe bounds and normalizes string fields.
    pub fn sanitized(mut self) -> Self {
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
        self.excluded_exes = normalize_exes(self.excluded_exes);
        self
    }

    /// Loads config from `path`, falling back to defaults if missing or invalid.
    pub fn load_from_path(path: &Path) -> Self {
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        match serde_json::from_slice::<AppConfig>(&bytes) {
            Ok(cfg) => cfg.sanitized(),
            Err(_) => Self::default(),
        }
    }

    /// Atomically persists sanitized config JSON via sibling temp file + rename.
    pub fn save_to_path(&self, path: &Path) -> std::io::Result<()> {
        let sanitized = self.clone().sanitized();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let json = serde_json::to_vec_pretty(&sanitized)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let tmp_name = format!(
            "{}.tmp",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("config.json")
        );
        let tmp_path = path.with_file_name(tmp_name);

        let write_result = (|| -> std::io::Result<()> {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&json)?;
            file.write_all(b"\n")?;
            file.flush()?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp_path, path)?;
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

/// Returns `%APPDATA%\Klickr` on Windows (or `$HOME/.config/klickr` on non-Windows).
pub fn app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Klickr");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("klickr");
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
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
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
            pitch_variation: false,
            play_modifier_keys: false,
            play_key_repeat: true,
            auto_mute_on_mic: false,
            hotkey_enabled: false,
            excluded_exes: vec!["C:\\Games\\Valorant.EXE".to_string(), "discord.exe".to_string()],
        };

        cfg.save_to_path(&path).expect("save should succeed");
        let loaded = AppConfig::load_from_path(&path);
        assert_eq!(loaded, cfg.sanitized());
        assert_eq!(loaded.excluded_exes, vec!["discord.exe", "valorant.exe"]);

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
            excluded_exes: vec!["  Zoom.exe ".to_string(), "zoom.exe".to_string(), "".to_string()],
            ..AppConfig::default()
        };

        let clean = dirty.sanitized();
        assert_eq!(clean.volume, 1.0);
        assert_eq!(clean.selected_pack_id, DEFAULT_PACK_ID);
        assert_eq!(clean.sensitivity, DEFAULT_SENSITIVITY);
        assert_eq!(clean.tone_balance, -1.0);
        assert_eq!(clean.release_volume, 0.0);
        assert_eq!(clean.spatial_width, DEFAULT_SPATIAL_WIDTH);
        assert_eq!(clean.excluded_exes, vec!["zoom.exe"]);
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
    fn missing_or_corrupt_json_falls_back_to_defaults() {
        let path = temp_config_path("corrupt");
        assert_eq!(AppConfig::load_from_path(&path), AppConfig::default());

        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).expect("mkdir");
        }
        fs::write(&path, b"{not valid json").expect("write");
        assert_eq!(AppConfig::load_from_path(&path), AppConfig::default());

        if let Some(dir) = path.parent() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}
