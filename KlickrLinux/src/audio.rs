use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};

use klickr::dsp::Mixer;

/// Owns the PipeWire/ALSA output stream (via `cpal`) on a dedicated supervisor thread.
/// Automatically rebuilds the stream with bounded backoff when the default output
/// device errors or disconnects (e.g., Bluetooth headset plug/unplug).
pub struct AudioOutput {
    stop_flag: Arc<AtomicBool>,
    rebuild_signal: Arc<(Mutex<bool>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl AudioOutput {
    pub fn start(mixer: Arc<Mixer>) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let rebuild_signal = Arc::new((Mutex::new(false), Condvar::new()));

        let thread_stop = Arc::clone(&stop_flag);
        let thread_signal = Arc::clone(&rebuild_signal);

        let handle = thread::Builder::new()
            .name("klickr-audio".to_string())
            .spawn(move || supervisor_loop(mixer, thread_stop, thread_signal))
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

/// Probes the default output device for `--doctor` diagnostics.
pub fn check_output_device() -> Result<(String, u32, u16, String), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let name = device.name().unwrap_or_else(|_| "Unknown".to_string());
    let supported = device
        .default_output_config()
        .map_err(|e| e.to_string())?;
    let fmt = format!("{:?}", supported.sample_format());
    let config: StreamConfig = supported.into();
    Ok((name, config.sample_rate.0, config.channels, fmt))
}

fn supervisor_loop(
    mixer: Arc<Mixer>,
    stop_flag: Arc<AtomicBool>,
    rebuild_signal: Arc<(Mutex<bool>, Condvar)>,
) {
    let mut backoff = Duration::from_millis(500);

    while !stop_flag.load(Ordering::Acquire) {
        // Clear any prior rebuild flag before opening the stream so an error callback
        // firing during or immediately after stream creation is never lost.
        let (lock, _) = &*rebuild_signal;
        if let Ok(mut needs_rebuild) = lock.lock() {
            *needs_rebuild = false;
        }

        let stream = match build_default_stream(Arc::clone(&mixer), Arc::clone(&rebuild_signal)) {
            Ok(stream) => {
                backoff = Duration::from_millis(500);
                stream
            }
            Err(_) => {
                wait_for_signal_or_timeout(&stop_flag, &rebuild_signal, backoff);
                backoff = (backoff * 2).min(Duration::from_secs(5));
                continue;
            }
        };

        // Block with zero CPU until either stop_flag or a stream error signals rebuild.
        let (lock, cvar) = &*rebuild_signal;
        let Ok(mut guard) = lock.lock() else {
            break;
        };
        while !*guard && !stop_flag.load(Ordering::Acquire) {
            guard = match cvar.wait(guard) {
                Ok(g) => g,
                Err(_) => return,
            };
        }
        *guard = false;
        drop(stream);

        if !stop_flag.load(Ordering::Acquire) {
            // Brief settle pause lets PipeWire/ALSA finish switching the default endpoint.
            wait_for_signal_or_timeout(&stop_flag, &rebuild_signal, Duration::from_millis(300));
        }
    }
}

fn wait_for_signal_or_timeout(
    stop_flag: &AtomicBool,
    rebuild_signal: &(Mutex<bool>, Condvar),
    duration: Duration,
) {
    let (lock, cvar) = rebuild_signal;
    if let Ok(guard) = lock.lock() {
        if !stop_flag.load(Ordering::Acquire) {
            let _ = cvar.wait_timeout(guard, duration);
        }
    }
}

fn build_default_stream(
    mixer: Arc<Mixer>,
    rebuild_signal: Arc<(Mutex<bool>, Condvar)>,
) -> Result<Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|e| e.to_string())?;

    let sample_format = supported.sample_format();
    let config: StreamConfig = supported.into();
    let sample_rate = config.sample_rate.0;
    let channels = (config.channels as usize).max(1);

    let err_signal = Arc::clone(&rebuild_signal);
    let err_fn = move |_err| {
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
            .map_err(|e| e.to_string())?,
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
            .map_err(|e| e.to_string())?,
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
            .map_err(|e| e.to_string())?,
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
            .map_err(|e| e.to_string())?,
        other => return Err(format!("unsupported sample format: {:?}", other)),
    };

    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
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
                out_chunk.fill(silence);
                break;
            }
            let stereo_samples = frame_count * 2;
            mixer.render(&mut scratch[..stereo_samples], 2, sample_rate);
            for (frame_idx, frame) in out_chunk.chunks_mut(channels).enumerate() {
                if frame.len() < channels || frame.len() < 2 {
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
    fn render_converted_handles_partial_multichannel_frames_safely() {
        let mixer = Mixer::new();
        for len in [1usize, 5, 300 * 10 + 1, 300 * 10 + 5] {
            let mut out = vec![77i16; len];
            render_converted(&mut out, 10, 48_000, &mixer, |s| {
                (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16
            });
            assert!(out.iter().all(|&v| v == 0), "len={len}");
        }
    }
}
