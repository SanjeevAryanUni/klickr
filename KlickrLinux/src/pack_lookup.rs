//! Linux sound pack directory discovery following XDG and system install conventions.
//!
//! Reuses `klickr::pack::{load_packs_from_dir, SoundPack}` and
//! `klickr::config::custom_packs_dir` so pack validation and Schema v2 parsing
//! have zero duplication with Windows.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use klickr::config::custom_packs_dir;
use klickr::pack::{load_packs_from_dir, SoundPack};

/// Computes the ordered list of built-in `SoundPacks` candidate directories.
pub fn built_in_pack_candidates(
    exe_dir: Option<&Path>,
    xdg_data_home: Option<&str>,
    home: Option<&str>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    if let Some(dir) = exe_dir {
        candidates.push(dir.join("SoundPacks"));
        candidates.push(
            dir.join("..")
                .join("share")
                .join("klickr")
                .join("SoundPacks"),
        );
    }

    candidates.push(PathBuf::from("/usr/share/klickr/SoundPacks"));

    if let Some(xdg_dir) = resolve_xdg_data_dir(xdg_data_home, home) {
        candidates.push(xdg_dir.join("klickr").join("SoundPacks"));
    }
    if let Some(home_dir) = home.map(str::trim).filter(|s| !s.is_empty()) {
        let local_share_packs = PathBuf::from(home_dir)
            .join(".local")
            .join("share")
            .join("klickr")
            .join("SoundPacks");
        if !candidates.contains(&local_share_packs) {
            candidates.push(local_share_packs);
        }
    }

    // Development repo layouts (running from `KlickrLinux/`, repo root, or `target/{debug,release}`).
    if let Some(dir) = exe_dir {
        candidates.push(
            dir.join("..")
                .join("Klickr")
                .join("Sources")
                .join("KlickrCore")
                .join("Resources")
                .join("SoundPacks"),
        );
        candidates.push(
            dir.join("..")
                .join("..")
                .join("..")
                .join("Klickr")
                .join("Sources")
                .join("KlickrCore")
                .join("Resources")
                .join("SoundPacks"),
        );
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

    candidates
}

fn resolve_xdg_data_dir(xdg_data_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = xdg_data_home {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() {
                return Some(p);
            }
        }
    }
    home.map(|h| PathBuf::from(h).join(".local").join("share"))
}

/// Returns the first existing built-in `SoundPacks` directory on disk.
pub fn find_built_in_packs_dir() -> Option<PathBuf> {
    let exe_path = std::env::current_exe().ok();
    let exe_dir = exe_path.as_deref().and_then(|p| p.parent());
    let xdg_data_home = std::env::var("XDG_DATA_HOME").ok();
    let home = std::env::var("HOME").ok();

    built_in_pack_candidates(exe_dir, xdg_data_home.as_deref(), home.as_deref())
        .into_iter()
        .find(|p| p.is_dir())
}

/// Loads built-in packs and merges validated custom packs from `~/.config/klickr/SoundPacks`.
/// Built-in IDs take precedence over duplicate custom pack IDs (case-insensitive).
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

    packs.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    packs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_follow_documented_priority_order() {
        let exe_dir = Path::new("/opt/klickr/bin");
        let list =
            built_in_pack_candidates(Some(exe_dir), Some("/custom/data"), Some("/home/tester"));

        assert_eq!(list[0], PathBuf::from("/opt/klickr/bin/SoundPacks"));
        assert_eq!(
            list[1],
            PathBuf::from("/opt/klickr/bin/../share/klickr/SoundPacks")
        );
        assert_eq!(list[2], PathBuf::from("/usr/share/klickr/SoundPacks"));
        assert_eq!(list[3], PathBuf::from("/custom/data/klickr/SoundPacks"));
        assert_eq!(
            list[4],
            PathBuf::from("/home/tester/.local/share/klickr/SoundPacks")
        );
        assert!(list[5].ends_with("Klickr/Sources/KlickrCore/Resources/SoundPacks"));
    }

    #[test]
    fn custom_xdg_data_home_keeps_local_share_fallback() {
        let list = built_in_pack_candidates(None, Some("/var/xdg-data"), Some("/home/tester"));
        let xdg_pos = list
            .iter()
            .position(|p| p == &PathBuf::from("/var/xdg-data/klickr/SoundPacks"))
            .expect("custom XDG_DATA_HOME candidate missing");
        let fallback_pos = list
            .iter()
            .position(|p| p == &PathBuf::from("/home/tester/.local/share/klickr/SoundPacks"))
            .expect("~/.local/share fallback missing");
        assert!(xdg_pos < fallback_pos);
    }

    #[test]
    fn empty_or_relative_xdg_data_home_falls_back_to_local_share() {
        let list_empty = built_in_pack_candidates(None, Some("   "), Some("/home/tester"));
        assert_eq!(
            list_empty[1],
            PathBuf::from("/home/tester/.local/share/klickr/SoundPacks")
        );

        let list_rel = built_in_pack_candidates(None, Some("relative/data"), Some("/home/tester"));
        assert_eq!(
            list_rel[1],
            PathBuf::from("/home/tester/.local/share/klickr/SoundPacks")
        );

        let list_none = built_in_pack_candidates(None, None, Some("/home/tester"));
        assert_eq!(
            list_none[1],
            PathBuf::from("/home/tester/.local/share/klickr/SoundPacks")
        );
    }

    #[test]
    fn cwd_dev_paths_follow_debug_assertions() {
        let list = built_in_pack_candidates(None, None, Some("/home/tester"));
        let rel_parent = PathBuf::from("..")
            .join("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks");
        let rel_root = PathBuf::from("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks");
        assert_eq!(list.contains(&rel_parent), cfg!(debug_assertions));
        assert_eq!(list.contains(&rel_root), cfg!(debug_assertions));
    }

    #[test]
    fn loads_real_14_shared_sound_packs() {
        let repo_packs = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks");
        let packs = load_packs_from_dir(&repo_packs, false);
        assert_eq!(packs.len(), 14, "expected 14 shared built-in packs");
        assert!(packs.iter().any(|p| p.id == "holy-panda"));
        assert!(packs.iter().any(|p| p.id == "typewriter"));
    }
}
