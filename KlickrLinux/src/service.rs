//! Systemd user service generator, installer, and status probe.

use std::fs;
#[cfg(target_os = "linux")]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(target_os = "linux")]
use std::process::Stdio;
#[cfg(target_os = "linux")]
use std::thread;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

const UNIT_NAME: &str = "klickr.service";
#[cfg(target_os = "linux")]
const SYSTEMCTL_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(target_os = "linux")]
const SYSTEM_USER_UNIT_PATH: &str = "/usr/lib/systemd/user/klickr.service";

/// Resolves `$XDG_CONFIG_HOME/systemd/user/klickr.service` (or `~/.config/systemd/user/klickr.service`).
pub fn service_file_path_from(
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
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
///
/// Standardizes on `WantedBy=default.target` instead of `graphical-session.target` so
/// headless SSH/TTY sessions continue to work while `After=pipewire.service pipewire-pulse.service sound.target`
/// orders startup after PipeWire/ALSA audio initialization.
pub fn render_systemd_unit(exe_path: &Path) -> String {
    let escaped = escape_exec_start(&exe_path.to_string_lossy());
    format!(
        "[Unit]\n\
Description=Klickr — velocity-sensitive mechanical keyboard acoustics daemon\n\
After=pipewire.service pipewire-pulse.service sound.target\n\
\n\
[Service]\n\
Type=simple\n\
ExecStart=\"{escaped}\"\n\
Restart=on-failure\n\
RestartSec=2\n\
# Conservative sandboxing. Deliberately NOT set: PrivateDevices/DeviceAllow\n\
# (must read /dev/input/event* via the login session's `input` group),\n\
# ProtectHome/ProtectSystem=strict (config + packs live under $HOME),\n\
# MemoryDenyWriteExecute (audio backend libraries).\n\
NoNewPrivileges=true\n\
PrivateTmp=true\n\
ProtectSystem=full\n\
ProtectKernelTunables=true\n\
ProtectKernelModules=true\n\
ProtectControlGroups=true\n\
RestrictSUIDSGID=true\n\
LockPersonality=true\n\
UMask=0077\n\
\n\
[Install]\n\
# WantedBy=default.target keeps headless SSH/TTY working (unlike graphical-session.target)\n\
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

/// Returns a concise systemd user unit status summary for `--status` and `--doctor`.
pub fn unit_status() -> String {
    #[cfg(target_os = "linux")]
    {
        let user_unit_exists = service_file_path().map(|p| p.is_file()).unwrap_or(false);
        let system_unit_exists = Path::new(SYSTEM_USER_UNIT_PATH).is_file();
        let unit_installed = user_unit_exists || system_unit_exists;

        let enabled_out = query_systemctl(&["--user", "is-enabled", UNIT_NAME]);
        let active_out = query_systemctl(&["--user", "is-active", UNIT_NAME]);
        format_unit_status(
            enabled_out.as_deref(),
            active_out.as_deref(),
            unit_installed,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        "not applicable (non-Linux host)".to_string()
    }
}

fn format_unit_status(
    enabled_out: Option<&str>,
    active_out: Option<&str>,
    unit_installed: bool,
) -> String {
    let enabled = enabled_out.map(str::trim).filter(|s| !s.is_empty());
    let active = active_out.map(str::trim).filter(|s| !s.is_empty());

    match (enabled, active) {
        (None, None) => {
            if unit_installed {
                "installed (systemctl unavailable)".to_string()
            } else {
                "not installed".to_string()
            }
        }
        (Some("not-found"), _) => "not installed".to_string(),
        (None, Some("inactive")) if !unit_installed => "not installed".to_string(),
        _ => {
            let e_label = enabled.unwrap_or(if unit_installed {
                "disabled"
            } else {
                "not installed"
            });
            let a_label = active.unwrap_or("inactive");
            if e_label == "not installed" && a_label == "inactive" {
                "not installed".to_string()
            } else {
                format!("{e_label}, {a_label}")
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn query_systemctl(args: &[&str]) -> Option<String> {
    let mut child = Command::new("systemctl")
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let reader_handle = child.stdout.take().map(|mut out| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = out.read_to_end(&mut buf);
            buf
        })
    });

    let deadline = Instant::now() + SYSTEMCTL_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }

    let bytes = reader_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let trimmed = String::from_utf8_lossy(&bytes).trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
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
        assert!(unit.contains("Description=Klickr"));
        assert!(unit.contains("After=pipewire.service pipewire-pulse.service sound.target"));
        assert!(unit.contains("Restart=on-failure"));
        // Sandbox directives present, device access deliberately unrestricted.
        assert!(unit.contains("NoNewPrivileges=true"));
        assert!(unit.contains("ProtectSystem=full"));
        assert!(!unit.contains("PrivateDevices=true"));
        assert!(unit.contains("WantedBy=default.target"));
        assert!(unit.contains("ExecStart=\"/opt/my apps/100%%/klickr\""));
    }

    #[test]
    fn formats_unit_status_across_states() {
        assert_eq!(
            format_unit_status(Some("enabled"), Some("active"), true),
            "enabled, active"
        );
        assert_eq!(
            format_unit_status(Some("disabled"), Some("inactive"), true),
            "disabled, inactive"
        );
        assert_eq!(
            format_unit_status(Some("not-found"), Some("inactive"), false),
            "not installed"
        );
        assert_eq!(format_unit_status(None, None, false), "not installed");
        assert_eq!(
            format_unit_status(None, None, true),
            "installed (systemctl unavailable)"
        );
    }

    #[test]
    fn resolves_service_path_with_xdg_and_home_fallback() {
        assert_eq!(
            service_file_path_from(Some("/custom/cfg"), Some("/home/tester")),
            Some(PathBuf::from("/custom/cfg/systemd/user/klickr.service"))
        );
        assert_eq!(
            service_file_path_from(Some("relative/cfg"), Some("/home/tester")),
            Some(PathBuf::from(
                "/home/tester/.config/systemd/user/klickr.service"
            ))
        );
        assert_eq!(
            service_file_path_from(None, Some("/home/tester")),
            Some(PathBuf::from(
                "/home/tester/.config/systemd/user/klickr.service"
            ))
        );
        assert_eq!(service_file_path_from(None, None), None);
    }
}
