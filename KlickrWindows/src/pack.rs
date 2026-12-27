use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::config::custom_packs_dir;
use crate::dsp::PcmBuffer;
use crate::keygroup::{KeyGroup, KeyPhase};

const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_CUSTOM_PACK_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_CUSTOM_PACK_ENTRIES: usize = 200;

const ALLOWED_METADATA_FILES: &[&str] = &[
    "LICENSE",
    "LICENSE.txt",
    "LICENSE.md",
    "README.md",
    "CREDITS.md",
];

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
    #[serde(skip)]
    pub has_release_cached: bool,
}

fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        if (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
            return true;
        }
    }
    false
}

impl SoundPack {
    /// Parses and validates a Schema v2 `manifest.json` inside `pack_dir`.
    pub fn load_from_dir(pack_dir: &Path, is_custom: bool) -> Option<Self> {
        let dir_meta = fs::symlink_metadata(pack_dir).ok()?;
        if is_symlink_or_reparse(&dir_meta) || !dir_meta.is_dir() {
            return None;
        }
        let canonical_dir = fs::canonicalize(pack_dir).ok()?;

        if is_custom && validate_pack_tree(&canonical_dir).is_err() {
            return None;
        }

        let manifest_path = canonical_dir.join("manifest.json");
        let manifest_meta = fs::symlink_metadata(&manifest_path).ok()?;
        if is_symlink_or_reparse(&manifest_meta)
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

        // Cache once at load time so UI rendering never performs NTFS syscalls per frame.
        pack.has_release_cached = KeyGroup::ALL
            .iter()
            .any(|g| !pack.sound_paths(*g, KeyPhase::Release).is_empty());

        Some(pack)
    }

    pub fn category_label(&self) -> &str {
        self.pack_type.trim()
    }

    pub fn has_release_sounds(&self) -> bool {
        self.has_release_cached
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

/// Validates a custom pack ID against `[A-Za-z0-9][A-Za-z0-9_-]{0,63}`,
/// rejecting Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`9`, `LPT1`–`9`).
pub fn is_valid_pack_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    if !bytes[1..]
        .iter()
        .all(|&b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return false;
    }
    let upper = id.to_ascii_uppercase();
    !matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Lexical safety check rejecting traversal, backslashes, drive letters, URL schemes,
/// absolute paths, leading `~`, empty segments, and null bytes.
pub fn is_safe_relative_path(relative_path: &str) -> bool {
    if relative_path.is_empty() {
        return false;
    }
    if relative_path.contains('\0') || relative_path.contains('\\') || relative_path.contains(':') {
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
        if is_symlink_or_reparse(&meta) {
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

/// Walks the entire directory tree without following symlinks, enforcing
/// `MAX_CUSTOM_PACK_ENTRIES`, `MAX_CUSTOM_PACK_BYTES`, and symlink-free contents.
fn validate_pack_tree(root: &Path) -> Result<(), String> {
    let mut stack = vec![root.to_path_buf()];
    let mut entry_count: usize = 0;
    let mut total_bytes: u64 = 0;

    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Failed to read folder '{}': {e}", dir.display()))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| {
                format!("Failed to inspect folder entry in '{}': {e}", dir.display())
            })?;
            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|e| format!("Failed to inspect '{}': {e}", path.display()))?;
            let file_type = meta.file_type();
            if is_symlink_or_reparse(&meta) {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("symlink");
                return Err(format!(
                    "Symbolic links and junctions are not allowed inside sound packs ({name})."
                ));
            }
            if !file_type.is_file() && !file_type.is_dir() {
                return Err(format!(
                    "Unsupported file type inside sound pack: '{}'.",
                    path.display()
                ));
            }

            entry_count += 1;
            if entry_count > MAX_CUSTOM_PACK_ENTRIES {
                return Err(format!(
                    "Sound pack contains more than {MAX_CUSTOM_PACK_ENTRIES} files and folders."
                ));
            }

            if file_type.is_file() {
                total_bytes = total_bytes.saturating_add(meta.len());
                if total_bytes > MAX_CUSTOM_PACK_BYTES {
                    return Err(format!(
                        "Sound pack exceeds the {} MB size limit.",
                        MAX_CUSTOM_PACK_BYTES / (1024 * 1024)
                    ));
                }
            } else if file_type.is_dir() {
                stack.push(path);
            }
        }
    }

    Ok(())
}

struct StagingCleanup {
    path: Option<PathBuf>,
}

impl Drop for StagingCleanup {
    fn drop(&mut self) {
        if let Some(ref p) = self.path {
            let _ = fs::remove_dir_all(p);
        }
    }
}

fn collect_and_verify_audio_paths(
    pack: &SoundPack,
    source_root: &Path,
) -> Result<Vec<String>, String> {
    let mut unique_paths = Vec::new();
    let mut seen = HashSet::new();
    let mut has_press = false;

    for paths in pack.sounds.press.values() {
        for rel_path in paths {
            let resolved = resolve_safe_path(source_root, rel_path)
                .ok_or_else(|| format!("Invalid or missing press audio path: '{rel_path}'"))?;
            if PcmBuffer::load_wav(&resolved).is_none() {
                return Err(format!(
                    "Audio file could not be decoded as WAV: '{rel_path}'"
                ));
            }
            has_press = true;
            if seen.insert(rel_path.clone()) {
                unique_paths.push(rel_path.clone());
            }
        }
    }

    if !has_press {
        return Err("Sound pack does not contain any press audio files.".to_string());
    }

    if let Some(ref release_map) = pack.sounds.release {
        for paths in release_map.values() {
            for rel_path in paths {
                let resolved = resolve_safe_path(source_root, rel_path).ok_or_else(|| {
                    format!("Invalid or missing release audio path: '{rel_path}'")
                })?;
                if PcmBuffer::load_wav(&resolved).is_none() {
                    return Err(format!(
                        "Audio file could not be decoded as WAV: '{rel_path}'"
                    ));
                }
                if seen.insert(rel_path.clone()) {
                    unique_paths.push(rel_path.clone());
                }
            }
        }
    }

    let has_playable_group = KeyGroup::ALL
        .iter()
        .any(|g| !pack.sound_paths(*g, KeyPhase::Press).is_empty());
    if !has_playable_group {
        return Err(
            "Sound pack manifest has no playable press key group (e.g. 'alpha').".to_string(),
        );
    }

    Ok(unique_paths)
}

/// Validates and copies a custom Schema v2 sound pack from `source_dir` into
/// `custom_packs_dir()`, rejecting symlinks, oversized packs, traversal paths,
/// bad IDs, duplicate IDs, and unreadable/non-WAV audio files.
pub fn import_custom_pack(source_dir: &Path) -> Result<SoundPack, String> {
    let existing_ids: HashSet<String> = load_all_packs()
        .into_iter()
        .map(|p| p.id.to_ascii_lowercase())
        .collect();
    import_custom_pack_into(source_dir, &custom_packs_dir(), &existing_ids)
}

/// Testable core for `import_custom_pack` accepting explicit destination and installed IDs.
pub fn import_custom_pack_into(
    source_dir: &Path,
    custom_root: &Path,
    existing_ids: &HashSet<String>,
) -> Result<SoundPack, String> {
    let dir_meta = fs::symlink_metadata(source_dir)
        .map_err(|_| format!("Selected folder is not readable: {}", source_dir.display()))?;
    if is_symlink_or_reparse(&dir_meta) {
        return Err("Symbolic links and junctions cannot be imported as sound packs.".to_string());
    }
    if !dir_meta.is_dir() {
        return Err(format!(
            "Selected path is not a folder: {}",
            source_dir.display()
        ));
    }

    let source_root =
        fs::canonicalize(source_dir).map_err(|e| format!("Failed to resolve folder path: {e}"))?;

    validate_pack_tree(&source_root)?;

    let manifest_path = source_root.join("manifest.json");
    let manifest_meta = fs::symlink_metadata(&manifest_path)
        .map_err(|_| "This folder is missing a required manifest.json file.".to_string())?;
    if is_symlink_or_reparse(&manifest_meta) || !manifest_meta.is_file() {
        return Err("manifest.json must be a regular file.".to_string());
    }
    if manifest_meta.len() > MAX_MANIFEST_BYTES {
        return Err("manifest.json exceeds the 2 MB size limit.".to_string());
    }

    let manifest_bytes =
        fs::read(&manifest_path).map_err(|e| format!("Failed to read manifest.json: {e}"))?;
    let mut pack: SoundPack = serde_json::from_slice(&manifest_bytes)
        .map_err(|e| format!("Invalid manifest.json: {e}"))?;

    if let Some(version) = pack.schema_version {
        if version != 2 {
            return Err(format!(
                "Unsupported schemaVersion {version}. Klickr supports Schema v2."
            ));
        }
    }

    if !is_valid_pack_id(&pack.id) {
        return Err(format!(
            "Invalid pack ID '{}'. Use 1–64 ASCII letters, numbers, hyphens, or underscores starting with a letter or number.",
            pack.id
        ));
    }
    if pack.name.trim().is_empty() {
        return Err("manifest.json 'name' must not be empty.".to_string());
    }
    if pack.pack_type.trim().is_empty() {
        return Err("manifest.json 'type' must not be empty.".to_string());
    }

    if existing_ids.contains(&pack.id.to_ascii_lowercase()) {
        return Err(format!(
            "A sound pack with ID '{}' is already installed.",
            pack.id
        ));
    }

    pack.directory = source_root.clone();
    pack.is_custom = true;

    let audio_rel_paths = collect_and_verify_audio_paths(&pack, &source_root)?;

    fs::create_dir_all(custom_root)
        .map_err(|e| format!("Failed to create custom packs directory: {e}"))?;
    let resolved_custom_root = fs::canonicalize(custom_root)
        .map_err(|e| format!("Failed to resolve custom packs directory: {e}"))?;

    let dest_dir = resolved_custom_root.join(&pack.id);
    if dest_dir.parent() != Some(resolved_custom_root.as_path()) {
        return Err(format!("Invalid pack ID '{}'.", pack.id));
    }
    if fs::symlink_metadata(&dest_dir).is_ok() {
        return Err(format!(
            "A custom sound pack with ID '{}' already exists.",
            pack.id
        ));
    }

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let staging_dir =
        resolved_custom_root.join(format!(".importing-{}-{}", std::process::id(), nanos));
    fs::create_dir_all(&staging_dir)
        .map_err(|e| format!("Failed to stage custom pack import: {e}"))?;
    let mut cleanup = StagingCleanup {
        path: Some(staging_dir.clone()),
    };

    fs::copy(&manifest_path, staging_dir.join("manifest.json"))
        .map_err(|e| format!("Failed to copy manifest.json: {e}"))?;

    for &meta_name in ALLOWED_METADATA_FILES {
        if let Some(src_meta) = resolve_safe_path(&source_root, meta_name) {
            let dst_meta = staging_dir.join(meta_name);
            if !dst_meta.exists() {
                fs::copy(&src_meta, &dst_meta)
                    .map_err(|e| format!("Failed to copy '{meta_name}': {e}"))?;
            }
        }
    }

    for rel_path in &audio_rel_paths {
        let src_file = resolve_safe_path(&source_root, rel_path)
            .ok_or_else(|| format!("Invalid or missing audio path: '{rel_path}'"))?;
        let dst_file = staging_dir.join(rel_path);
        if let Some(parent) = dst_file.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create directory for '{rel_path}': {e}"))?;
        }
        if !dst_file.exists() {
            fs::copy(&src_file, &dst_file)
                .map_err(|e| format!("Failed to copy '{rel_path}': {e}"))?;
        }
    }

    if SoundPack::load_from_dir(&staging_dir, true).is_none() {
        return Err("Staged custom pack failed Schema v2 validation.".to_string());
    }

    rename_dir_with_retry(&staging_dir, &dest_dir)
        .map_err(|e| format!("Failed to finalize custom pack import: {e}"))?;
    cleanup.path = None;

    SoundPack::load_from_dir(&dest_dir, true)
        .ok_or_else(|| "Imported custom pack could not be loaded after install.".to_string())
}

fn rename_dir_with_retry(src: &Path, dst: &Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..5u64 {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < 4 && err.kind() == std::io::ErrorKind::PermissionDenied => {
                last_err = Some(err);
                std::thread::sleep(std::time::Duration::from_millis(20 * (attempt + 1)));
            }
            Err(err) => return Err(err),
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("rename failed")))
}

/// Deletes a custom pack strictly inside `custom_packs_dir()`, rejecting invalid IDs,
/// symlinks, and built-in pack IDs.
pub fn delete_custom_pack(pack_id: &str) -> Result<(), String> {
    let built_in_ids: HashSet<String> = find_built_in_packs_dir()
        .map(|dir| load_packs_from_dir(&dir, false))
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.id.to_ascii_lowercase())
        .collect();
    delete_custom_pack_from(pack_id, &custom_packs_dir(), &built_in_ids)
}

/// Testable core for `delete_custom_pack` accepting explicit custom root and built-in IDs.
pub fn delete_custom_pack_from(
    pack_id: &str,
    custom_root: &Path,
    built_in_ids: &HashSet<String>,
) -> Result<(), String> {
    if !is_valid_pack_id(pack_id) {
        return Err(format!("Invalid pack ID '{pack_id}'."));
    }
    if built_in_ids.contains(&pack_id.to_ascii_lowercase()) {
        return Err(format!(
            "Built-in sound pack '{pack_id}' cannot be removed."
        ));
    }

    let root_meta = fs::symlink_metadata(custom_root)
        .map_err(|_| format!("Custom sound pack '{pack_id}' was not found."))?;
    if is_symlink_or_reparse(&root_meta) || !root_meta.is_dir() {
        return Err(format!("Custom sound pack '{pack_id}' was not found."));
    }
    let resolved_root = fs::canonicalize(custom_root)
        .map_err(|e| format!("Failed to resolve custom packs directory: {e}"))?;

    let target = resolved_root.join(pack_id);
    if target.parent() != Some(resolved_root.as_path()) {
        return Err(format!("Invalid pack ID '{pack_id}'."));
    }

    let meta = fs::symlink_metadata(&target)
        .map_err(|_| format!("Custom sound pack '{pack_id}' was not found."))?;
    if is_symlink_or_reparse(&meta) || !meta.is_dir() {
        return Err(format!(
            "Refusing to delete non-directory or symbolic link '{pack_id}'."
        ));
    }

    let canonical_target = fs::canonicalize(&target)
        .map_err(|e| format!("Failed to resolve custom pack '{pack_id}': {e}"))?;
    if !canonical_target.starts_with(&resolved_root)
        || canonical_target == resolved_root
        || canonical_target.parent() != Some(resolved_root.as_path())
    {
        return Err(format!(
            "Refusing to delete pack outside custom packs directory: '{pack_id}'."
        ));
    }

    fs::remove_dir_all(&canonical_target)
        .map_err(|e| format!("Failed to remove custom pack '{pack_id}': {e}"))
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

    if cfg!(debug_assertions) {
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
    }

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
        if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.starts_with('.'))
        {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_symlink_or_reparse(&meta) || !meta.is_dir() {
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

/// Loads all built-in packs plus validated custom packs from `custom_packs_dir()`
/// (`%APPDATA%\Klickr\SoundPacks` on Windows, `$XDG_CONFIG_HOME/klickr/SoundPacks` on Unix).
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

    fn repo_sound_packs_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks")
    }

    fn temp_test_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "klickr_pack_test_{}_{}_{}",
            label,
            std::process::id(),
            nanos
        ))
    }

    fn write_tiny_wav(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("mkdir wav parent");
        }
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: 44_100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).expect("create wav");
        for i in 0..128 {
            let sample = ((i as f32 * 0.25).sin() * 8_000.0) as i16;
            writer.write_sample(sample).expect("write L");
            writer.write_sample(sample).expect("write R");
        }
        writer.finalize().expect("finalize wav");
    }

    fn write_manifest(dir: &Path, json: &str) {
        fs::create_dir_all(dir).expect("mkdir manifest");
        fs::write(dir.join("manifest.json"), json.as_bytes()).expect("write manifest");
    }

    #[test]
    fn loads_all_14_real_schema_v2_sound_packs() {
        let dir = repo_sound_packs_dir();
        let packs = load_packs_from_dir(&dir, false);
        assert_eq!(packs.len(), 14, "expected 14 built-in packs");

        let holy_panda = packs
            .iter()
            .find(|p| p.id == "holy-panda")
            .expect("holy-panda");
        assert_eq!(holy_panda.category_label(), "Tactile");
        assert!(holy_panda.has_release_sounds());
        assert_eq!(
            holy_panda
                .sound_paths(KeyGroup::Alpha, KeyPhase::Press)
                .len(),
            5
        );
        // Navigation maps navigation -> modifier -> alpha.
        let nav_press = holy_panda.sound_paths(KeyGroup::Navigation, KeyPhase::Press);
        let mod_press = holy_panda.sound_paths(KeyGroup::Modifier, KeyPhase::Press);
        assert_eq!(nav_press, mod_press);

        let typewriter = packs
            .iter()
            .find(|p| p.id == "typewriter")
            .expect("typewriter");
        assert!(!typewriter.has_release_sounds());
        // Missing release group MUST remain silent (never fake press audio!).
        assert!(typewriter
            .sound_paths(KeyGroup::Alpha, KeyPhase::Release)
            .is_empty());
        assert!(typewriter
            .sound_paths(KeyGroup::Space, KeyPhase::Release)
            .is_empty());
        assert!(typewriter
            .sound_paths(KeyGroup::Navigation, KeyPhase::Release)
            .is_empty());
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
        assert!(!is_valid_pack_id("CON"));
        assert!(!is_valid_pack_id("nul"));
        assert!(!is_valid_pack_id("com1"));
        assert!(!is_valid_pack_id("LPT9"));
    }

    #[test]
    fn rejects_traversal_and_escaping_symlinks_on_disk() {
        let root = temp_test_dir("traversal");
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
        let pack_dir = temp_test_dir("schema");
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

    #[test]
    fn import_and_delete_custom_pack_validates_and_cleans_up() {
        let root = temp_test_dir("import_ok");
        let src = root.join("source");
        let custom_root = root.join("custom_packs");
        write_tiny_wav(&src.join("press").join("alpha_1.wav"));
        write_tiny_wav(&src.join("release").join("alpha_1.wav"));
        fs::write(src.join("LICENSE"), b"MIT").expect("write license");
        write_manifest(
            &src,
            r#"{
                "schemaVersion": 2,
                "id": "custom-studio-1",
                "name": "Custom Studio",
                "type": "Tactile",
                "description": "Unit test custom pack",
                "author": "Tester",
                "sounds": {
                    "press": { "alpha": ["press/alpha_1.wav"] },
                    "release": { "alpha": ["release/alpha_1.wav"] }
                }
            }"#,
        );

        let mut built_ins = HashSet::new();
        built_ins.insert("holy-panda".to_string());

        let imported = import_custom_pack_into(&src, &custom_root, &built_ins)
            .expect("valid custom pack should import");
        assert_eq!(imported.id, "custom-studio-1");
        assert_eq!(imported.category_label(), "Tactile");
        assert!(imported.is_custom);
        assert!(imported.has_release_sounds());
        assert!(custom_root
            .join("custom-studio-1")
            .join("LICENSE")
            .is_file());

        // Duplicate import rejected (via existing_ids and destination collision).
        let mut with_installed = built_ins.clone();
        with_installed.insert("custom-studio-1".to_string());
        assert!(import_custom_pack_into(&src, &custom_root, &with_installed).is_err());

        // Deleting a built-in pack ID is rejected.
        assert!(delete_custom_pack_from("holy-panda", &custom_root, &built_ins).is_err());
        assert!(delete_custom_pack_from("../escape", &custom_root, &built_ins).is_err());

        // Deleting the imported custom pack removes it cleanly.
        delete_custom_pack_from("custom-studio-1", &custom_root, &built_ins)
            .expect("delete should succeed");
        assert!(!custom_root.join("custom-studio-1").exists());
        assert!(delete_custom_pack_from("custom-studio-1", &custom_root, &built_ins).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn import_custom_pack_rejects_missing_non_wav_bad_id_caps_and_symlinks() {
        let root = temp_test_dir("import_rejects");
        let custom_root = root.join("custom_packs");
        let empty_existing = HashSet::new();

        // 1. Missing manifest.json
        let no_manifest = root.join("no-manifest");
        fs::create_dir_all(&no_manifest).expect("mkdir");
        assert!(import_custom_pack_into(&no_manifest, &custom_root, &empty_existing).is_err());

        // 2. Non-WAV / corrupt WAV file referenced in manifest
        let non_wav = root.join("non-wav");
        fs::create_dir_all(non_wav.join("press")).expect("mkdir");
        fs::write(non_wav.join("press").join("fake.wav"), b"not a wav").expect("write fake wav");
        write_manifest(
            &non_wav,
            r#"{
                "schemaVersion": 2,
                "id": "non-wav-pack",
                "name": "Bad Audio",
                "type": "Linear",
                "sounds": { "press": { "alpha": ["press/fake.wav"] } }
            }"#,
        );
        assert!(import_custom_pack_into(&non_wav, &custom_root, &empty_existing).is_err());

        // 3. Missing referenced WAV file
        let missing_wav = root.join("missing-wav");
        write_manifest(
            &missing_wav,
            r#"{
                "schemaVersion": 2,
                "id": "missing-wav-pack",
                "name": "Missing Audio",
                "type": "Linear",
                "sounds": { "press": { "alpha": ["press/does_not_exist.wav"] } }
            }"#,
        );
        assert!(import_custom_pack_into(&missing_wav, &custom_root, &empty_existing).is_err());

        // 4. Bad pack ID
        let bad_id = root.join("bad-id");
        write_tiny_wav(&bad_id.join("press").join("a.wav"));
        write_manifest(
            &bad_id,
            r#"{
                "schemaVersion": 2,
                "id": "../evil",
                "name": "Evil ID",
                "type": "Linear",
                "sounds": { "press": { "alpha": ["press/a.wav"] } }
            }"#,
        );
        assert!(import_custom_pack_into(&bad_id, &custom_root, &empty_existing).is_err());

        // 5. Too many entries (> MAX_CUSTOM_PACK_ENTRIES)
        let too_many = root.join("too-many");
        fs::create_dir_all(&too_many).expect("mkdir");
        for i in 0..=MAX_CUSTOM_PACK_ENTRIES {
            fs::write(too_many.join(format!("f_{i}.txt")), b"x").expect("write entry");
        }
        assert!(import_custom_pack_into(&too_many, &custom_root, &empty_existing).is_err());

        // 6. Escaping symlink anywhere inside tree
        #[cfg(unix)]
        {
            let sym_pack = root.join("sym-pack");
            let outside_wav = root.join("outside.wav");
            write_tiny_wav(&outside_wav);
            write_tiny_wav(&sym_pack.join("press").join("ok.wav"));
            write_manifest(
                &sym_pack,
                r#"{
                    "schemaVersion": 2,
                    "id": "sym-pack",
                    "name": "Symlink Pack",
                    "type": "Clicky",
                    "sounds": { "press": { "alpha": ["press/ok.wav"] } }
                }"#,
            );
            std::os::unix::fs::symlink(&outside_wav, sym_pack.join("press").join("escape.wav"))
                .expect("create symlink");
            assert!(import_custom_pack_into(&sym_pack, &custom_root, &empty_existing).is_err());
        }

        let _ = fs::remove_dir_all(&root);
    }
}
