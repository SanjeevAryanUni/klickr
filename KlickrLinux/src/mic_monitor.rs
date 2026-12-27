use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::mic_parse::{is_alsa_capture_running, is_capture_pcm_dir_name, is_wpctl_capture_active};
use crate::service::run_command_with_timeout;

const POLL_INTERVAL: Duration = Duration::from_millis(1500);
/// `wpctl status` spawns a short-lived process; the cheap ALSA `/proc` check
/// runs every poll, while wpctl is throttled to this cadence with its last
/// result cached in between. Mic state changes are noticed within ~3 s worst
/// case, ~1.5 s when ALSA sees them.
const WPCTL_POLL_INTERVAL: Duration = Duration::from_secs(3);
const WPCTL_TIMEOUT: Duration = Duration::from_secs(2);
const WPCTL_STDOUT_LIMIT: usize = 512 * 1024;
const PROC_ASOUND: &str = "/proc/asound";

/// Polls ALSA kernel status and PipeWire `wpctl status` (strictly read-only)
/// to detect when any application is actively capturing from a microphone.
pub struct MicMonitor {
    stop_flag: Arc<AtomicBool>,
    wake_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl MicMonitor {
    pub fn start(mic_active: Arc<AtomicBool>, on_change: Arc<dyn Fn(bool) + Send + Sync>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let wake_signal = Arc::new((Mutex::new(false), Condvar::new()));

        let thread_stop = Arc::clone(&stop_flag);
        let thread_wake = Arc::clone(&wake_signal);

        let handle = thread::Builder::new()
            .name("klickr-mic-monitor".to_string())
            .spawn(move || {
                let mut last_wpctl_check = Instant::now();
                let mut last_wpctl_active = is_mic_active_wpctl_with_stop(Some(&thread_stop));
                if thread_stop.load(Ordering::Acquire) {
                    return;
                }
                let mut last_state = is_mic_active_alsa() || last_wpctl_active;
                mic_active.store(last_state, Ordering::Release);
                if last_state {
                    on_change(true);
                }

                while !thread_stop.load(Ordering::Acquire) {
                    let (lock, cvar) = &*thread_wake;
                    if let Ok(guard) = lock.lock() {
                        if !*guard && !thread_stop.load(Ordering::Acquire) {
                            let _ = cvar.wait_timeout(guard, POLL_INTERVAL);
                        }
                    }
                    if thread_stop.load(Ordering::Acquire) {
                        break;
                    }

                    if last_wpctl_check.elapsed() >= WPCTL_POLL_INTERVAL {
                        last_wpctl_check = Instant::now();
                        last_wpctl_active = is_mic_active_wpctl_with_stop(Some(&thread_stop));
                        if thread_stop.load(Ordering::Acquire) {
                            break;
                        }
                    }
                    let current = is_mic_active_alsa() || last_wpctl_active;
                    if current != last_state {
                        last_state = current;
                        mic_active.store(current, Ordering::Release);
                        on_change(current);
                    }
                }
            })
            .ok();

        Self {
            stop_flag,
            wake_signal,
            handle,
        }
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, cvar) = &*self.wake_signal;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for MicMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn is_mic_active_alsa() -> bool {
    let Ok(cards) = fs::read_dir(PROC_ASOUND) else {
        return false;
    };
    for card in cards.flatten() {
        let card_name = card.file_name();
        let Some(name) = card_name.to_str() else {
            continue;
        };
        // Skip alias symlinks (e.g. `PCH -> card0`) and match only real `card<N>` dirs.
        if !(name.starts_with("card")
            && name.len() > 4
            && name[4..].bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        let Ok(pcms) = fs::read_dir(card.path()) else {
            continue;
        };
        for pcm in pcms.flatten() {
            let pcm_name = pcm.file_name();
            let Some(pcm_str) = pcm_name.to_str() else {
                continue;
            };
            if !is_capture_pcm_dir_name(pcm_str) {
                continue;
            }
            let Ok(subs) = fs::read_dir(pcm.path()) else {
                continue;
            };
            for sub in subs.flatten() {
                let sub_name = sub.file_name();
                let Some(sub_str) = sub_name.to_str() else {
                    continue;
                };
                if !sub_str.starts_with("sub") {
                    continue;
                }
                let status_path = sub.path().join("status");
                if let Ok(text) = fs::read_to_string(&status_path) {
                    if is_alsa_capture_running(&text) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn probe_wpctl_status(stop_flag: Option<&AtomicBool>) -> Option<String> {
    let mut cmd = Command::new("wpctl");
    cmd.arg("status").env("LC_ALL", "C");
    let out =
        run_command_with_timeout(&mut cmd, WPCTL_TIMEOUT, WPCTL_STDOUT_LIMIT, 0, stop_flag).ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn is_mic_active_wpctl_with_stop(stop_flag: Option<&AtomicBool>) -> bool {
    probe_wpctl_status(stop_flag)
        .map(|text| is_wpctl_capture_active(&text))
        .unwrap_or(false)
}

/// Returns `(has_proc_asound, has_wpctl, mic_currently_active)` for `--doctor`.
pub fn availability_summary() -> (bool, bool, bool) {
    let has_alsa = Path::new(PROC_ASOUND).is_dir();
    let wpctl_out = probe_wpctl_status(None);
    let has_wpctl = wpctl_out.is_some();
    let alsa_active = has_alsa && is_mic_active_alsa();
    let wpctl_active = wpctl_out
        .as_deref()
        .map(is_wpctl_capture_active)
        .unwrap_or(false);
    (has_alsa, has_wpctl, alsa_active || wpctl_active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::RunCommandError;

    #[test]
    fn command_timeout_returns_output_for_fast_command() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf ok"]);
        let out = run_command_with_timeout(&mut cmd, Duration::from_secs(2), 1024, 0, None)
            .expect("fast command should succeed");
        assert!(out.status.success());
        assert_eq!(out.stdout.as_slice(), b"ok");
    }

    #[test]
    fn command_timeout_kills_stalled_process_promptly() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 5"]);
        let started = Instant::now();
        let res = run_command_with_timeout(&mut cmd, Duration::from_millis(120), 1024, 0, None);
        assert!(matches!(res, Err(RunCommandError::Timeout)));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn command_drains_oversized_stdout_without_sigpipe_and_caps_buffer() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "head -c 600000 /dev/zero"]);
        let out = run_command_with_timeout(
            &mut cmd,
            Duration::from_secs(3),
            WPCTL_STDOUT_LIMIT,
            0,
            None,
        )
        .expect("oversized stdout should succeed without SIGPIPE");
        assert!(out.status.success());
        assert_eq!(out.stdout.len(), WPCTL_STDOUT_LIMIT);
    }

    #[test]
    fn command_returns_after_exit_even_if_grandchild_holds_pipe() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf ok; sleep 5 &"]);
        let started = Instant::now();
        let out = run_command_with_timeout(&mut cmd, Duration::from_secs(2), 1024, 0, None)
            .expect("should not hang on grandchild holding stdout");
        assert_eq!(out.stdout.as_slice(), b"ok");
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn command_aborts_promptly_when_stop_flag_is_set() {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let h = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            stop_bg.store(true, Ordering::Release);
        });
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 5"]);
        let started = Instant::now();
        let res = run_command_with_timeout(&mut cmd, Duration::from_secs(5), 1024, 0, Some(&stop));
        let _ = h.join();
        assert!(matches!(res, Err(RunCommandError::Stopped)));
        assert!(started.elapsed() < Duration::from_millis(750));
    }
}
