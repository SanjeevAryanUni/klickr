//! Systemd user service generator, installer, and status probe.

#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::io::{ErrorKind, Read};
#[cfg(target_os = "linux")]
use std::os::unix::io::{AsRawFd, RawFd};
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::process::{Command, ExitStatus, Stdio};
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

const UNIT_NAME: &str = "klickr.service";
#[cfg(target_os = "linux")]
const SYSTEMCTL_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(target_os = "linux")]
const SYSTEMCTL_ACTION_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(target_os = "linux")]
const SYSTEMCTL_STDOUT_LIMIT: usize = 256 * 1024;
#[cfg(target_os = "linux")]
const SYSTEMCTL_STDERR_LIMIT: usize = 64 * 1024;
#[cfg(target_os = "linux")]
const PIPE_DRAIN_GRACE: Duration = Duration::from_millis(200);
#[cfg(target_os = "linux")]
const COMMAND_POLL_STEP_MS: i32 = 25;
#[cfg(target_os = "linux")]
const SYSTEM_USER_UNIT_PATH: &str = "/usr/lib/systemd/user/klickr.service";

/// Resolves `$XDG_CONFIG_HOME/systemd/user/klickr.service` (or `~/.config/systemd/user/klickr.service`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn service_file_path_from(
    xdg_config_home: Option<&str>,
    home: Option<&str>,
) -> Option<PathBuf> {
    let base = xdg_config_home
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            home.map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".config"))
        })?;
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
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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
            '\n' | '\r' | '\0' => {}
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '%' => out.push_str("%%"),
            '$' => out.push_str("$$"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(target_os = "linux")]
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

#[cfg(target_os = "linux")]
pub fn install_service() -> Result<(), String> {
    let exe_path = std::env::current_exe()
        .map_err(|e| format!("Failed to resolve current executable path: {e}"))?;
    if exe_path
        .to_string_lossy()
        .chars()
        .any(|c| matches!(c, '\n' | '\r' | '\0'))
    {
        return Err(
            "Executable path contains control characters unsuitable for a systemd unit file."
                .to_string(),
        );
    }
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

#[cfg(target_os = "linux")]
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

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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
pub(crate) fn set_fd_nonblocking(fd: RawFd) -> std::io::Result<()> {
    // SAFETY: Caller provides a valid open FD; F_GETFL/F_SETFL only read/update status flags.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) struct CommandOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
pub(crate) enum RunCommandError {
    Spawn(std::io::Error),
    Timeout,
    Stopped,
    Io(std::io::Error),
}

#[cfg(target_os = "linux")]
fn drain_nonblocking_pipe<R: Read>(
    pipe: &mut Option<R>,
    kept: &mut Vec<u8>,
    limit: usize,
    scratch: &mut [u8; 8192],
) {
    let Some(reader) = pipe.as_mut() else {
        return;
    };
    loop {
        match reader.read(scratch) {
            Ok(0) => {
                *pipe = None;
                break;
            }
            Ok(n) => {
                if kept.len() < limit {
                    let take = (limit - kept.len()).min(n);
                    kept.extend_from_slice(&scratch[..take]);
                }
            }
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == ErrorKind::WouldBlock => break,
            Err(_) => {
                *pipe = None;
                break;
            }
        }
    }
}

/// Runs a command with bounded wall-clock timeout, optional `stop_flag` cancellation,
/// non-blocking `libc::poll()` draining to EOF (no `SIGPIPE` when output exceeds cap),
/// and a short post-exit grace window so grandchildren holding pipes open never hang.
#[cfg(target_os = "linux")]
pub(crate) fn run_command_with_timeout(
    cmd: &mut Command,
    timeout: Duration,
    max_stdout: usize,
    max_stderr: usize,
    stop_flag: Option<&AtomicBool>,
) -> Result<CommandOutput, RunCommandError> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(if max_stdout > 0 {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(if max_stderr > 0 {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .spawn()
        .map_err(RunCommandError::Spawn)?;

    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    if let Some(ref out) = stdout {
        if let Err(err) = set_fd_nonblocking(out.as_raw_fd()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunCommandError::Io(err));
        }
    }
    if let Some(ref err_pipe) = stderr {
        if let Err(err) = set_fd_nonblocking(err_pipe.as_raw_fd()) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunCommandError::Io(err));
        }
    }

    let deadline = Instant::now() + timeout;
    let mut drain_deadline: Option<Instant> = None;
    let mut exit_status: Option<ExitStatus> = None;
    let mut out_buf = Vec::new();
    let mut err_buf = Vec::new();
    let mut scratch = [0u8; 8192];

    loop {
        if stop_flag.is_some_and(|f| f.load(Ordering::Acquire)) {
            if exit_status.is_none() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return Err(RunCommandError::Stopped);
        }

        if exit_status.is_none() {
            match child.try_wait() {
                Ok(Some(status)) => {
                    exit_status = Some(status);
                    drain_deadline = Some(deadline.min(Instant::now() + PIPE_DRAIN_GRACE));
                }
                Ok(None) => {}
                Err(err) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RunCommandError::Io(err));
                }
            }
        }

        if exit_status.is_some() && stdout.is_none() && stderr.is_none() {
            break;
        }

        let active_deadline = drain_deadline.unwrap_or(deadline);
        let now = Instant::now();
        if now >= active_deadline {
            if exit_status.is_none() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunCommandError::Timeout);
            }
            break;
        }

        let remaining_ms = active_deadline
            .saturating_duration_since(now)
            .as_millis()
            .min(i32::MAX as u128) as i32;
        let wait_ms = remaining_ms.clamp(1, COMMAND_POLL_STEP_MS);

        let mut fds = [
            libc::pollfd {
                fd: stdout.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: stderr.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: libc::POLLIN,
                revents: 0,
            },
        ];

        // SAFETY: `fds` is a valid 2-element array living for the call duration.
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, wait_ms) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == ErrorKind::Interrupted {
                continue;
            }
            if exit_status.is_none() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RunCommandError::Io(err));
            }
            break;
        }

        if (fds[0].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
            drain_nonblocking_pipe(&mut stdout, &mut out_buf, max_stdout, &mut scratch);
            if (fds[0].revents & (libc::POLLERR | libc::POLLNVAL)) != 0 {
                stdout = None;
            }
        }
        if (fds[1].revents & (libc::POLLIN | libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
            drain_nonblocking_pipe(&mut stderr, &mut err_buf, max_stderr, &mut scratch);
            if (fds[1].revents & (libc::POLLERR | libc::POLLNVAL)) != 0 {
                stderr = None;
            }
        }
    }

    exit_status
        .map(|status| CommandOutput {
            status,
            stdout: out_buf,
            stderr: err_buf,
        })
        .ok_or(RunCommandError::Timeout)
}

#[cfg(target_os = "linux")]
fn query_systemctl(args: &[&str]) -> Option<String> {
    let mut cmd = Command::new("systemctl");
    cmd.args(args).env("LC_ALL", "C");
    // Do not require `out.status.success()`: `is-enabled`/`is-active` exit non-zero
    // while printing states like "disabled", "inactive", or "not-found".
    let out =
        run_command_with_timeout(&mut cmd, SYSTEMCTL_TIMEOUT, SYSTEMCTL_STDOUT_LIMIT, 0, None)
            .ok()?;
    let trimmed = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[cfg(target_os = "linux")]
fn run_systemctl(args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new("systemctl");
    cmd.args(args);
    let output = run_command_with_timeout(
        &mut cmd,
        SYSTEMCTL_ACTION_TIMEOUT,
        0,
        SYSTEMCTL_STDERR_LIMIT,
        None,
    )
    .map_err(|err| match err {
        RunCommandError::Spawn(e) => format!("could not run systemctl: {e}"),
        RunCommandError::Timeout => format!(
            "systemctl timed out after {}s",
            SYSTEMCTL_ACTION_TIMEOUT.as_secs()
        ),
        RunCommandError::Stopped => "systemctl cancelled".to_string(),
        RunCommandError::Io(e) => format!("systemctl error: {e}"),
    })?;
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
        let dollar_unit = render_systemd_unit(Path::new("/opt/$USER/bad\nline/klickr"));
        assert!(dollar_unit.contains("ExecStart=\"/opt/$$USER/badline/klickr\""));
        assert!(!dollar_unit.contains("bad\nline"));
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
