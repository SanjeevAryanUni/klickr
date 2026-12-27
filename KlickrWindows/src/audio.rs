use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};

use klickr::dsp::Mixer;

use crate::state::AppState;

const DEVICE_WATCH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
struct OutputSignature {
    device_name: Option<String>,
    sample_rate: u32,
    channels: u16,
    sample_format: SampleFormat,
}

/// Owns the WASAPI shared-mode output stream on a dedicated supervisor thread.
/// Automatically rebuilds the stream with bounded backoff when the default output
/// device errors, changes format, wakes from sleep, or disconnects.
pub struct AudioOutput {
    stop_flag: Arc<AtomicBool>,
    rebuild_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl AudioOutput {
    pub fn start(state: Arc<AppState>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let rebuild_signal = Arc::new((Mutex::new(false), Condvar::new()));

        let thread_stop = Arc::clone(&stop_flag);
        let thread_signal = Arc::clone(&rebuild_signal);

        let handle = thread::Builder::new()
            .name("klickr-audio".to_string())
            .spawn(move || supervisor_loop(state, thread_stop, thread_signal))
            .ok();

        Self {
            stop_flag,
            rebuild_signal,
            handle,
        }
    }

    pub fn rebuild_handle(&self) -> Arc<(Mutex<bool>, Condvar)> {
        Arc::clone(&self.rebuild_signal)
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        let (lock, cvar) = &*self.rebuild_signal;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.stop();
    }
}

fn supervisor_loop(
    state: Arc<AppState>,
    stop_flag: Arc<AtomicBool>,
    rebuild_signal: Arc<(Mutex<bool>, Condvar)>,
) {
    let mut backoff = Duration::from_millis(500);

    while !stop_flag.load(Ordering::Acquire) {
        // Clear pending rebuild flag before opening so any error fired during startup is preserved.
        {
            let (lock, _) = &*rebuild_signal;
            if let Ok(mut needs_rebuild) = lock.lock() {
                *needs_rebuild = false;
            }
        }

        let (stream, active_sig) =
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                build_default_stream(Arc::clone(&state), Arc::clone(&rebuild_signal))
            })) {
                Ok(Ok((stream, sig))) => {
                    backoff = Duration::from_millis(500);
                    state.set_audio_device_name(sig.device_name.clone());
                    let rebuild_already_pending =
                        rebuild_signal.0.lock().map(|g| *g).unwrap_or(false);
                    if !rebuild_already_pending {
                        state.set_audio_error(None);
                    }
                    (stream, sig)
                }
                Ok(Err(err)) => {
                    state.set_audio_device_name(None);
                    state.set_audio_error(Some(err));
                    if let Ok(mut needs_rebuild) = rebuild_signal.0.lock() {
                        *needs_rebuild = false;
                    }
                    wait_for_signal_or_timeout(&stop_flag, &rebuild_signal, backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(5));
                    continue;
                }
                Err(_) => {
                    state.set_audio_device_name(None);
                    state.set_audio_error(Some(
                        "Audio device query failed transiently — retrying".to_string(),
                    ));
                    if let Ok(mut needs_rebuild) = rebuild_signal.0.lock() {
                        *needs_rebuild = false;
                    }
                    wait_for_signal_or_timeout(&stop_flag, &rebuild_signal, backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(5));
                    continue;
                }
            };

        // Wait with ~0% CPU until stop_flag, stream error, sleep/wake rebuild, or 2s output switch.
        let (lock, cvar) = &*rebuild_signal;
        let Ok(mut guard) = lock.lock() else {
            break;
        };
        while !*guard && !stop_flag.load(Ordering::Acquire) {
            let (next_guard, wait_res) = match cvar.wait_timeout(guard, DEVICE_WATCH_INTERVAL) {
                Ok(pair) => pair,
                Err(_) => return,
            };
            guard = next_guard;
            if *guard || stop_flag.load(Ordering::Acquire) {
                break;
            }
            if wait_res.timed_out() {
                drop(guard);
                state.mixer.drain_retired();
                let current = std::panic::catch_unwind(current_default_output_signature)
                    .ok()
                    .flatten();
                let changed = output_signature_changed(&active_sig, current.as_ref());
                guard = match lock.lock() {
                    Ok(g) => g,
                    Err(_) => return,
                };
                if changed {
                    *guard = true;
                    break;
                }
            }
        }
        *guard = false;
        drop(guard);
        drop(stream);

        if !stop_flag.load(Ordering::Acquire) {
            // Brief settle pause lets Windows finish switching the default endpoint.
            wait_for_signal_or_timeout(&stop_flag, &rebuild_signal, Duration::from_millis(300));
        }
    }
}

fn current_default_output_signature() -> Option<OutputSignature> {
    let device = cpal::default_host().default_output_device()?;
    let device_name = device.name().ok();
    let supported = device.default_output_config().ok()?;
    let sample_format = supported.sample_format();
    let cfg: StreamConfig = supported.into();
    Some(OutputSignature {
        device_name,
        sample_rate: cfg.sample_rate.0,
        channels: cfg.channels,
        sample_format,
    })
}

fn output_signature_changed(active: &OutputSignature, current: Option<&OutputSignature>) -> bool {
    match current {
        Some(sig) => sig != active,
        // Ignore transient query blips; genuine disconnects fire `err_fn`.
        None => false,
    }
}

fn wait_for_signal_or_timeout(
    stop_flag: &AtomicBool,
    rebuild_signal: &(Mutex<bool>, Condvar),
    duration: Duration,
) {
    let (lock, cvar) = rebuild_signal;
    if let Ok(guard) = lock.lock() {
        if !stop_flag.load(Ordering::Acquire) && !*guard {
            let _ = cvar.wait_timeout(guard, duration);
        }
    }
}

fn build_default_stream(
    state: Arc<AppState>,
    rebuild_signal: Arc<(Mutex<bool>, Condvar)>,
) -> Result<(Stream, OutputSignature), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "No default audio output device".to_string())?;
    let device_name = device.name().ok();
    let supported = device
        .default_output_config()
        .map_err(|e| format!("Audio device config error: {}", e))?;

    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let sample_rate = config.sample_rate.0;
    let channels = (config.channels as usize).max(1);
    let sig = OutputSignature {
        device_name,
        sample_rate,
        channels: config.channels,
        sample_format,
    };
    let mixer = Arc::clone(&state.mixer);

    let err_state = Arc::clone(&state);
    let err_signal = Arc::clone(&rebuild_signal);
    let err_fn = move |err: cpal::StreamError| {
        let (lock, cvar) = &*err_signal;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
        err_state.set_audio_error(Some(format!("Audio stream disconnected: {}", err)));
    };

    let stream = match sample_format {
        SampleFormat::F32 => device
            .build_output_stream(
                &config,
                move |data: &mut [f32], _| {
                    mixer.render(data, channels, sample_rate);
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Failed to open audio stream: {}", e))?,
        SampleFormat::U8 => device
            .build_output_stream(
                &config,
                move |data: &mut [u8], _| {
                    render_converted(data, channels, sample_rate, &mixer, |s| {
                        let norm = (s.clamp(-1.0, 1.0) + 1.0) * 0.5;
                        (norm * u8::MAX as f32).round() as u8
                    });
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Failed to open audio stream: {}", e))?,
        SampleFormat::I16 => device
            .build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    render_converted(data, channels, sample_rate, &mixer, |s| {
                        (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16
                    });
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Failed to open audio stream: {}", e))?,
        SampleFormat::U16 => device
            .build_output_stream(
                &config,
                move |data: &mut [u16], _| {
                    render_converted(data, channels, sample_rate, &mixer, |s| {
                        let norm = (s.clamp(-1.0, 1.0) + 1.0) * 0.5;
                        (norm * u16::MAX as f32).round() as u16
                    });
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Failed to open audio stream: {}", e))?,
        SampleFormat::I32 => device
            .build_output_stream(
                &config,
                move |data: &mut [i32], _| {
                    render_converted(data, channels, sample_rate, &mixer, |s| {
                        (s.clamp(-1.0, 1.0) as f64 * i32::MAX as f64) as i32
                    });
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Failed to open audio stream: {}", e))?,
        SampleFormat::I64 => device
            .build_output_stream(
                &config,
                move |data: &mut [i64], _| {
                    render_converted(data, channels, sample_rate, &mixer, |s| {
                        (s.clamp(-1.0, 1.0) as f64 * i64::MAX as f64) as i64
                    });
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("Failed to open audio stream: {}", e))?,
        other => return Err(format!("Unsupported audio sample format: {:?}", other)),
    };

    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {}", e))?;
    Ok((stream, sig))
}

/// Zero-allocation chunked format converter using a fixed stack scratch buffer.
/// Batches both `<= 8` and `> 8` channel layouts cleanly (avoiding per-frame locking).
fn render_converted<T: Copy>(
    out: &mut [T],
    channels: usize,
    sample_rate: u32,
    mixer: &Mixer,
    convert: impl Fn(f32) -> T,
) {
    if channels == 0 || out.is_empty() {
        return;
    }
    let mut scratch = [0.0f32; 512];
    if channels <= 8 {
        let max_chunk_samples = (scratch.len() / channels) * channels;
        for chunk in out.chunks_mut(max_chunk_samples) {
            let n = chunk.len();
            mixer.render(&mut scratch[..n], channels, sample_rate);
            for (dst, &src) in chunk.iter_mut().zip(&scratch[..n]) {
                *dst = convert(src);
            }
        }
    } else {
        let max_stereo_frames = scratch.len() / 2;
        let max_out_samples = max_stereo_frames * channels;
        let silence = convert(0.0);
        for out_chunk in out.chunks_mut(max_out_samples) {
            let frame_count = out_chunk.len() / channels;
            if frame_count == 0 {
                for sample in out_chunk.iter_mut() {
                    *sample = silence;
                }
                break;
            }
            let stereo_samples = frame_count * 2;
            mixer.render(&mut scratch[..stereo_samples], 2, sample_rate);
            for (frame_idx, frame) in out_chunk.chunks_mut(channels).enumerate() {
                if frame.len() < channels {
                    frame.fill(silence);
                    break;
                }
                let base = frame_idx * 2;
                frame[0] = convert(scratch[base]);
                frame[1] = convert(scratch[base + 1]);
                for extra in &mut frame[2..] {
                    *extra = silence;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_converted_batches_high_channel_counts_cleanly() {
        let mixer = Mixer::new();
        // 300 frames * 10 channels > 256-frame scratch batch, exercises multi-batch chunking.
        let mut out = vec![99i16; 300 * 10];
        render_converted(&mut out, 10, 48_000, &mixer, |s| {
            (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
        });
        assert!(out.iter().all(|&v| v == 0));
    }

    #[test]
    fn output_signature_changed_detects_endpoint_and_format_switches() {
        let base = OutputSignature {
            device_name: Some("Speakers (Realtek)".to_string()),
            sample_rate: 48_000,
            channels: 2,
            sample_format: SampleFormat::F32,
        };
        assert!(!output_signature_changed(&base, Some(&base)));
        assert!(!output_signature_changed(&base, None));

        let diff_dev = OutputSignature {
            device_name: Some("Headphones (USB)".to_string()),
            ..base.clone()
        };
        assert!(output_signature_changed(&base, Some(&diff_dev)));

        let diff_rate = OutputSignature {
            sample_rate: 44_100,
            ..base.clone()
        };
        assert!(output_signature_changed(&base, Some(&diff_rate)));

        let diff_fmt = OutputSignature {
            sample_format: SampleFormat::I16,
            ..base.clone()
        };
        assert!(output_signature_changed(&base, Some(&diff_fmt)));
    }
}
