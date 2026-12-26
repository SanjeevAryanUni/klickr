//! Systemd user service generator and installer (`--install-service` / `--uninstall-service`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const UNIT_NAME: &str = "klickr.service";

/// Resolves `$XDG_CONFIG_HOME/systemd/user/klickr.service` (or `~/.config/systemd/user/klickr.service`).
pub fn service_file_path_from(xdg_config_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
    let base = xdg_config_home
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("systemd").join("user").join(UNIT_NAME))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn service_file_path() -> Result<PathBuf, String> {
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    service_file_path_from(xdg.as_deref(), home.as_deref())
        .ok_or_else(|| "Could not determine config directory (HOME is not set)".to_string())
}

/// Renders the systemd user unit file, safely quoting and escaping `exe_path` for `ExecStart=`.
pub fn render_systemd_unit(exe_path: &Path) -> String {
    let escaped = escape_exec_start(&exe_path.to_string_lossy());
    format!(
        "[Unit]\n\
Description=Klickr mechanical keyboard acoustics daemon\n\
After=pipewire.service pipewire-pulse.service sound.target\n\
\n\
[Service]\n\
Type=simple\n\
ExecStart=\"{escaped}\"\n\
Restart=on-failure\n\
RestartSec=2\n\
\n\
[Install]\n\
WantedBy=default.target\n"
    )
}

fn escape_exec_start(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn current_user_in_input_group() -> bool {
    let Ok(output) = Command::new("id").arg("-nG").output() else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    String::from_utf8_lossy(&output.stdout)
        .split_whitespace()
        .any(|g| g == "input")
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn install_service() -> Result<(), String> {
    let exe_path = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve current executable path: {e}"))?;
    let unit_path = service_file_path()?;

    if let Some(parent) = unit_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {e}", parent.display()))?;
    }

    let unit_contents = render_systemd_unit(&exe_path);
    fs::write(&unit_path, unit_contents)
        .map_err(|e| format!("Failed to write {}: {e}", unit_path.display()))?;
    println!("Wrote systemd user unit: {}", unit_path.display());

    if !current_user_in_input_group() {
        eprintln!(
            "Warning: current user is not in the 'input' group yet.\n\
             The service will wait for /dev/input/event* access until you run:\n\
             \n  sudo usermod -aG input \"$USER\"\n\
             \nand log out and back in."
        );
    }

    run_systemctl(&["--user", "daemon-reload"]).map_err(|msg| {
        format!(
            "Wrote {}, but `systemctl --user daemon-reload` failed: {msg}.\n\
             Inside a graphical/user systemd session, run:\n  systemctl --user daemon-reload && systemctl --user enable --now {UNIT_NAME}",
            unit_path.display()
        )
    })?;

    run_systemctl(&["--user", "enable", "--now", UNIT_NAME]).map_err(|msg| {
        format!(
            "Wrote {}, but `systemctl --user enable --now {UNIT_NAME}` failed: {msg}.\n\
             Inside a graphical/user systemd session, run:\n  systemctl --user enable --now {UNIT_NAME}",
            unit_path.display()
        )
    })?;

    println!("Enabled and started {UNIT_NAME}.");
    println!("Check status with: systemctl --user status {UNIT_NAME}");
    Ok(())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn uninstall_service() -> Result<(), String> {
    let unit_path = service_file_path()?;

    if let Err(msg) = run_systemctl(&["--user", "disable", "--now", UNIT_NAME]) {
        eprintln!("Note: systemctl --user disable --now {UNIT_NAME} skipped: {msg}");
    }

    if unit_path.exists() {
        fs::remove_file(&unit_path)
            .map_err(|e| format!("Failed to remove {}: {e}", unit_path.display()))?;
        println!("Removed systemd user unit: {}", unit_path.display());
    } else {
        println!("No systemd user unit found at {}", unit_path.display());
    }

    if let Err(msg) = run_systemctl(&["--user", "daemon-reload"]) {
        eprintln!("Note: systemctl --user daemon-reload skipped: {msg}");
    }

    Ok(())
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn run_systemctl(args: &[&str]) -> Result<(), String> {
    let output = Command::new("systemctl")
        .args(args)
        .output()
        .map_err(|e| format!("could not run systemctl: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            Err(format!("exit status {}", output.status))
        } else {
            Err(stderr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_systemd_unit_with_escaping() {
        let unit = render_systemd_unit(Path::new("/opt/my apps/100%/klickr"));
        assert!(unit.contains("After=pipewire.service pipewire-pulse.service sound.target"));
        assert!(unit.contains("Restart=on-failure"));
        assert!(unit.contains("WantedBy=default.target"));
        assert!(unit.contains("ExecStart=\"/opt/my apps/100%%/klickr\""));
    }

    #[test]
    fn resolves_service_path_with_xdg_and_home_fallback() {
        assert_eq!(
            service_file_path_from(Some("/custom/cfg"), Some("/home/tester")),
            Some(PathBuf::from("/custom/cfg/systemd/user/klickr.service"))
        );
        assert_eq!(
            service_file_path_from(Some("relative/cfg"), Some("/home/tester")),
            Some(PathBuf::from("/home/tester/.config/systemd/user/klickr.service"))
        );
        assert_eq!(
            service_file_path_from(None, Some("/home/tester")),
            Some(PathBuf::from("/home/tester/.config/systemd/user/klickr.service"))
        );
        assert_eq!(service_file_path_from(None, None), None);
    }
}
