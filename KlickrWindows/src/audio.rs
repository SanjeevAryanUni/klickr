use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};

use klickr::dsp::Mixer;

use crate::state::AppState;

const DEVICE_WATCH_INTERVAL: Duration = Duration::from_secs(2);

/// Owns the WASAPI shared-mode output stream on a dedicated supervisor thread.
/// Automatically rebuilds the stream with bounded backoff when the default output
/// device errors or disconnects (e.g., Bluetooth headset plug/unplug).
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

        let (stream, active_device_name) =
            match build_default_stream(Arc::clone(&state), Arc::clone(&rebuild_signal)) {
                Ok((stream, device_name)) => {
                    backoff = Duration::from_millis(500);
                    state.set_audio_device_name(device_name.clone());
                    state.set_audio_error(None);
                    (stream, device_name)
                }
                Err(err) => {
                    state.set_audio_device_name(None);
                    state.set_audio_error(Some(err));
                    wait_for_signal_or_timeout(&stop_flag, &rebuild_signal, backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(5));
                    continue;
                }
            };

        // Wait with ~0% CPU until stop_flag, stream error, or 2s default output device switch.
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
                let changed = device_name_changed(
                    active_device_name.as_deref(),
                    current_default_output_device_name().as_deref(),
                );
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

fn current_default_output_device_name() -> Option<String> {
    cpal::default_host()
        .default_output_device()
        .and_then(|d| d.name().ok())
}

fn device_name_changed(active: Option<&str>, current: Option<&str>) -> bool {
    active != current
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
) -> Result<(Stream, Option<String>), String> {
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
    let mixer = Arc::clone(&state.mixer);

    let err_state = Arc::clone(&state);
    let err_signal = Arc::clone(&rebuild_signal);
    let err_fn = move |err: cpal::StreamError| {
        err_state.set_audio_error(Some(format!("Audio stream disconnected: {}", err)));
        let (lock, cvar) = &*err_signal;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cvar.notify_all();
        }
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
        SampleFormat::I16 => device
            .build_output_stream(
                &config,
                move |data: &mut [i16], _| {
                    render_converted(data, channels, sample_rate, &mixer, |s| {
                        (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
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
                        (norm * u16::MAX as f32) as u16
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
        other => return Err(format!("Unsupported audio sample format: {:?}", other)),
    };

    stream
        .play()
        .map_err(|e| format!("Failed to start audio stream: {}", e))?;
    Ok((stream, device_name))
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
    fn device_name_changed_detects_endpoint_switches() {
        assert!(!device_name_changed(
            Some("Speakers (Realtek)"),
            Some("Speakers (Realtek)")
        ));
        assert!(!device_name_changed(None, None));
        assert!(device_name_changed(
            Some("Speakers (Realtek)"),
            Some("Headphones (Sony WH-1000XM5)")
        ));
        assert!(device_name_changed(Some("Speakers (Realtek)"), None));
        assert!(device_name_changed(None, Some("Headphones (USB)")));
    }
}
