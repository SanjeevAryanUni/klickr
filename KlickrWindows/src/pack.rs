use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;

use crate::config::custom_packs_dir;
use crate::keygroup::{KeyGroup, KeyPhase};

const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct ManifestSounds {
    pub press: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub release: Option<HashMap<String, Vec<String>>>,
}

/// Schema v2 sound pack metadata and resolved filesystem directory.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundPack {
    #[serde(default)]
    pub schema_version: Option<u32>,
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub pack_type: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default, rename = "sourceURL")]
    pub source_url: Option<String>,
    #[serde(default)]
    pub key_groups: Vec<String>,
    pub sounds: ManifestSounds,

    #[serde(skip)]
    pub directory: PathBuf,
    #[serde(skip)]
    pub is_custom: bool,
}

impl SoundPack {
    /// Parses and validates a Schema v2 `manifest.json` inside `pack_dir`.
    pub fn load_from_dir(pack_dir: &Path, is_custom: bool) -> Option<Self> {
        let dir_meta = fs::symlink_metadata(pack_dir).ok()?;
        if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
            return None;
        }
        let canonical_dir = fs::canonicalize(pack_dir).ok()?;

        let manifest_path = pack_dir.join("manifest.json");
        let manifest_meta = fs::symlink_metadata(&manifest_path).ok()?;
        if manifest_meta.file_type().is_symlink()
            || !manifest_meta.is_file()
            || manifest_meta.len() > MAX_MANIFEST_BYTES
        {
            return None;
        }

        let bytes = fs::read(&manifest_path).ok()?;
        let mut pack: SoundPack = serde_json::from_slice(&bytes).ok()?;

        // Accept missing schemaVersion or version 2; reject unknown future schema versions.
        if let Some(version) = pack.schema_version {
            if version != 2 {
                return None;
            }
        }
        if !is_valid_pack_id(&pack.id) {
            return None;
        }
        if pack.name.trim().is_empty() || pack.pack_type.trim().is_empty() {
            return None;
        }

        pack.directory = canonical_dir;
        pack.is_custom = is_custom;

        // Require at least one valid, safely resolved press audio file.
        let has_press = KeyGroup::ALL
            .iter()
            .any(|g| !pack.sound_paths(*g, KeyPhase::Press).is_empty());
        if !has_press {
            return None;
        }

        Some(pack)
    }

    pub fn has_release_sounds(&self) -> bool {
        KeyGroup::ALL
            .iter()
            .any(|g| !self.sound_paths(*g, KeyPhase::Release).is_empty())
    }

    /// Resolves validated WAV paths for `(group, phase)` strictly inside `self.directory`.
    /// - `.navigation` maps `navigation -> modifier -> alpha`.
    /// - Missing `release` entries stay silent (never falls back to `press`!).
    pub fn sound_paths(&self, group: KeyGroup, phase: KeyPhase) -> Vec<PathBuf> {
        let mapping = match phase {
            KeyPhase::Press => &self.sounds.press,
            KeyPhase::Release => match &self.sounds.release {
                Some(map) => map,
                None => return Vec::new(),
            },
        };

        for &candidate in lookup_keys(group, phase) {
            let Some(rel_paths) = mapping.get(candidate) else {
                continue;
            };
            if rel_paths.is_empty() {
                continue;
            }
            let resolved: Vec<PathBuf> = rel_paths
                .iter()
                .filter_map(|rel| resolve_safe_path(&self.directory, rel))
                .collect();
            if !resolved.is_empty() {
                return resolved;
            }
        }
        Vec::new()
    }

    /// Picks a representative press audio file for isolated pack previewing.
    pub fn preview_path(&self) -> Option<PathBuf> {
        const ORDER: [KeyGroup; 6] = [
            KeyGroup::Alpha,
            KeyGroup::Space,
            KeyGroup::Enter,
            KeyGroup::Modifier,
            KeyGroup::Backspace,
            KeyGroup::Navigation,
        ];
        for group in ORDER {
            if let Some(first) = self.sound_paths(group, KeyPhase::Press).into_iter().next() {
                return Some(first);
            }
        }
        None
    }
}

/// Lookup priority matching macOS `SoundPack.swift`.
fn lookup_keys(group: KeyGroup, phase: KeyPhase) -> &'static [&'static str] {
    match (group, phase) {
        (KeyGroup::Navigation, _) => &["navigation", "modifier", "alpha"],
        (KeyGroup::Alpha, _) => &["alpha"],
        (KeyGroup::Modifier, KeyPhase::Press) => &["modifier", "alpha"],
        (KeyGroup::Modifier, KeyPhase::Release) => &["modifier"],
        (KeyGroup::Space, KeyPhase::Press) => &["space", "alpha"],
        (KeyGroup::Space, KeyPhase::Release) => &["space"],
        (KeyGroup::Enter, KeyPhase::Press) => &["enter", "alpha"],
        (KeyGroup::Enter, KeyPhase::Release) => &["enter"],
        (KeyGroup::Backspace, KeyPhase::Press) => &["backspace", "alpha"],
        (KeyGroup::Backspace, KeyPhase::Release) => &["backspace"],
    }
}

/// Validates a custom pack ID against `[A-Za-z0-9][A-Za-z0-9_-]{0,63}`.
pub fn is_valid_pack_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Lexical safety check rejecting traversal, backslashes, drive letters, URL schemes,
/// absolute paths, leading `~`, empty segments, and null bytes.
pub fn is_safe_relative_path(relative_path: &str) -> bool {
    if relative_path.is_empty() {
        return false;
    }
    if relative_path.contains('\0')
        || relative_path.contains('\\')
        || relative_path.contains(':')
    {
        return false;
    }
    if relative_path.starts_with('/') || relative_path.starts_with('~') {
        return false;
    }
    let mut has_real_component = false;
    for component in relative_path.split('/') {
        if component.is_empty() || component == ".." {
            return false;
        }
        if component != "." {
            has_real_component = true;
        }
    }
    has_real_component
}

/// Resolves `relative_path` strictly inside `pack_dir`, rejecting symlinks that escape
/// (or any symlink component within the relative path) and confirming the target is a file.
pub fn resolve_safe_path(pack_dir: &Path, relative_path: &str) -> Option<PathBuf> {
    if !is_safe_relative_path(relative_path) {
        return None;
    }

    let base_canonical = fs::canonicalize(pack_dir).ok()?;
    let mut cursor = base_canonical.clone();

    for segment in relative_path.split('/') {
        if segment == "." {
            continue;
        }
        cursor.push(segment);
        let meta = fs::symlink_metadata(&cursor).ok()?;
        if meta.file_type().is_symlink() {
            return None;
        }
    }

    // Double-check normalized components contain no RootDir/Prefix/ParentDir.
    for comp in cursor.strip_prefix(&base_canonical).ok()?.components() {
        match comp {
            Component::Normal(_) => {}
            _ => return None,
        }
    }

    let resolved = fs::canonicalize(&cursor).ok()?;
    if !resolved.starts_with(&base_canonical) || resolved == base_canonical {
        return None;
    }
    if !resolved.is_file() {
        return None;
    }
    Some(resolved)
}

/// Finds the built-in `SoundPacks` directory checking release bundle and dev paths.
pub fn find_built_in_packs_dir() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            candidates.push(exe_dir.join("SoundPacks"));
            candidates.push(exe_dir.join("..").join("Resources").join("SoundPacks"));
            candidates.push(
                exe_dir
                    .join("..")
                    .join("Klickr")
                    .join("Sources")
                    .join("KlickrCore")
                    .join("Resources")
                    .join("SoundPacks"),
            );
        }
    }

    candidates.push(
        PathBuf::from("..")
            .join("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks"),
    );
    candidates.push(
        PathBuf::from("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks"),
    );

    candidates.into_iter().find(|p| p.is_dir())
}

/// Loads all valid packs from a single root directory without following symlinked subdirs.
pub fn load_packs_from_dir(root: &Path, is_custom: bool) -> Vec<SoundPack> {
    let Ok(canonical_root) = fs::canonicalize(root) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&canonical_root) else {
        return Vec::new();
    };

    let mut packs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        let Ok(canonical_child) = fs::canonicalize(&path) else {
            continue;
        };
        if !canonical_child.starts_with(&canonical_root) || canonical_child == canonical_root {
            continue;
        }
        if let Some(pack) = SoundPack::load_from_dir(&canonical_child, is_custom) {
            packs.push(pack);
        }
    }

    sort_packs(&mut packs);
    packs
}

/// Loads all built-in packs plus validated custom packs from `%APPDATA%\Klickr\SoundPacks`.
pub fn load_all_packs() -> Vec<SoundPack> {
    let mut packs = find_built_in_packs_dir()
        .map(|dir| load_packs_from_dir(&dir, false))
        .unwrap_or_default();

    let mut seen_ids: HashSet<String> = packs.iter().map(|p| p.id.to_ascii_lowercase()).collect();

    let custom_dir = custom_packs_dir();
    if custom_dir.is_dir() {
        for pack in load_packs_from_dir(&custom_dir, true) {
            let key = pack.id.to_ascii_lowercase();
            if seen_ids.insert(key) {
                packs.push(pack);
            }
        }
    }

    sort_packs(&mut packs);
    packs
}

fn sort_packs(packs: &mut [SoundPack]) {
    packs.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn repo_sound_packs_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks")
    }

    #[test]
    fn loads_all_14_real_schema_v2_sound_packs() {
        let dir = repo_sound_packs_dir();
        let packs = load_packs_from_dir(&dir, false);
        assert_eq!(packs.len(), 14, "expected 14 built-in packs");

        let holy_panda = packs.iter().find(|p| p.id == "holy-panda").expect("holy-panda");
        assert!(holy_panda.has_release_sounds());
        assert_eq!(holy_panda.sound_paths(KeyGroup::Alpha, KeyPhase::Press).len(), 5);
        // Navigation maps navigation -> modifier -> alpha.
        let nav_press = holy_panda.sound_paths(KeyGroup::Navigation, KeyPhase::Press);
        let mod_press = holy_panda.sound_paths(KeyGroup::Modifier, KeyPhase::Press);
        assert_eq!(nav_press, mod_press);

        let typewriter = packs.iter().find(|p| p.id == "typewriter").expect("typewriter");
        assert!(!typewriter.has_release_sounds());
        // Missing release group MUST remain silent (never fake press audio!).
        assert!(typewriter.sound_paths(KeyGroup::Alpha, KeyPhase::Release).is_empty());
        assert!(typewriter.sound_paths(KeyGroup::Space, KeyPhase::Release).is_empty());
        assert!(typewriter.sound_paths(KeyGroup::Navigation, KeyPhase::Release).is_empty());
    }

    #[test]
    fn rejects_unsafe_relative_paths_and_bad_pack_ids() {
        assert!(is_safe_relative_path("press/alpha_1.wav"));
        assert!(!is_safe_relative_path(""));
        assert!(!is_safe_relative_path("."));
        assert!(!is_safe_relative_path("./."));
        assert!(!is_safe_relative_path("../secret.wav"));
        assert!(!is_safe_relative_path("press/../secret.wav"));
        assert!(!is_safe_relative_path("press\\alpha.wav"));
        assert!(!is_safe_relative_path("/etc/passwd"));
        assert!(!is_safe_relative_path("~/sound.wav"));
        assert!(!is_safe_relative_path("C:/Windows/System32/cmd.exe"));
        assert!(!is_safe_relative_path("file:///tmp/a.wav"));
        assert!(!is_safe_relative_path("press//alpha.wav"));
        assert!(!is_safe_relative_path("press/alpha.wav\0.png"));

        assert!(is_valid_pack_id("holy-panda"));
        assert!(is_valid_pack_id("My_Pack_2"));
        assert!(!is_valid_pack_id(""));
        assert!(!is_valid_pack_id("-leading-dash"));
        assert!(!is_valid_pack_id("bad/id"));
        assert!(!is_valid_pack_id("bad id"));
        assert!(!is_valid_pack_id(&"a".repeat(65)));
    }

    #[test]
    fn rejects_traversal_and_escaping_symlinks_on_disk() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!("klickr_pack_test_{}", nanos));
        let pack_dir = root.join("custom");
        fs::create_dir_all(pack_dir.join("press")).expect("mkdir");
        let outside_file = root.join("outside.wav");
        fs::write(&outside_file, b"RIFF").expect("write outside");
        let inside_file = pack_dir.join("press").join("ok.wav");
        fs::write(&inside_file, b"RIFF").expect("write inside");

        assert!(resolve_safe_path(&pack_dir, "press/ok.wav").is_some());
        assert!(resolve_safe_path(&pack_dir, "../outside.wav").is_none());
        assert!(resolve_safe_path(&pack_dir, "press/../../outside.wav").is_none());

        #[cfg(unix)]
        {
            let link_path = pack_dir.join("press").join("escape.wav");
            std::os::unix::fs::symlink(&outside_file, &link_path).expect("symlink");
            assert!(resolve_safe_path(&pack_dir, "press/escape.wav").is_none());
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_unsupported_schema_version() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pack_dir = std::env::temp_dir().join(format!("klickr_schema_test_{}", nanos));
        fs::create_dir_all(pack_dir.join("press")).expect("mkdir");
        fs::write(pack_dir.join("press").join("a.wav"), b"RIFF").expect("write");
        let manifest = r#"{
            "schemaVersion": 99,
            "id": "future-pack",
            "name": "Future",
            "type": "Linear",
            "sounds": { "press": { "alpha": ["press/a.wav"] } }
        }"#;
        fs::write(pack_dir.join("manifest.json"), manifest).expect("write manifest");
        assert!(SoundPack::load_from_dir(&pack_dir, true).is_none());
        let _ = fs::remove_dir_all(&pack_dir);
    }
}
