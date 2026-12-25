use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_4, SQRT_2};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use hound::{SampleFormat, WavReader};

use crate::config::AppConfig;
use crate::keygroup::{KeyGroup, KeyPhase};
use crate::pack::SoundPack;
use crate::velocity::{compute_gain, VelocityTier};

pub const VOICE_COUNT: usize = 16;
const MAX_BUFFER_SECONDS: u32 = 10;
const MASTER_HEADROOM: f32 = 0.82; // ~-1.7 dB headroom before soft tanh limiter
const OUTPUT_CEILING: f32 = 0.98; // ~-0.18 dBFS true-peak ceiling after tanh saturation
const TILT_CUTOFF_HZ: f32 = 1200.0;

/// Decoded interleaved stereo `f32` PCM buffer.
#[derive(Debug, Clone)]
pub struct PcmBuffer {
    pub sample_rate: u32,
    /// Interleaved `[L0, R0, L1, R1, ...]` samples normalized to `-1.0..=1.0`.
    pub frames: Vec<f32>,
}

impl PcmBuffer {
    pub fn frame_count(&self) -> usize {
        self.frames.len() / 2
    }

    pub fn from_stereo(sample_rate: u32, frames: Vec<f32>) -> Self {
        let even_len = frames.len() & !1;
        Self {
            sample_rate: sample_rate.max(1),
            frames: frames[..even_len].to_vec(),
        }
    }

    /// Decodes a WAV file (8/16/24/32-bit PCM int or 32-bit float) into stereo `f32`.
    pub fn load_wav(path: &Path) -> Option<Self> {
        let mut reader = WavReader::open(path).ok()?;
        let spec = reader.spec();
        let channels = spec.channels as usize;
        if channels == 0 || channels > 8 {
            return None;
        }
        if spec.sample_rate < 8_000 || spec.sample_rate > 192_000 {
            return None;
        }

        let max_frames = (spec.sample_rate as usize).saturating_mul(MAX_BUFFER_SECONDS as usize);
        let max_samples = max_frames.saturating_mul(channels);

        let interleaved: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
            (SampleFormat::Float, 32) => reader
                .samples::<f32>()
                .take(max_samples)
                .map(|s| {
                    let v = s.ok()?;
                    Some(if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 })
                })
                .collect::<Option<Vec<f32>>>()?,
            (SampleFormat::Int, 8) => reader
                .samples::<i8>()
                .take(max_samples)
                .map(|s| s.ok().map(|v| (v as f32) / 128.0))
                .collect::<Option<Vec<f32>>>()?,
            (SampleFormat::Int, 16) => reader
                .samples::<i16>()
                .take(max_samples)
                .map(|s| s.ok().map(|v| (v as f32) / 32_768.0))
                .collect::<Option<Vec<f32>>>()?,
            (SampleFormat::Int, 24) => reader
                .samples::<i32>()
                .take(max_samples)
                .map(|s| s.ok().map(|v| ((v as f32) / 8_388_608.0).clamp(-1.0, 1.0)))
                .collect::<Option<Vec<f32>>>()?,
            (SampleFormat::Int, 32) => reader
                .samples::<i32>()
                .take(max_samples)
                .map(|s| s.ok().map(|v| ((v as f32) / 2_147_483_648.0).clamp(-1.0, 1.0)))
                .collect::<Option<Vec<f32>>>()?,
            _ => return None,
        };

        let frame_count = interleaved.len() / channels;
        if frame_count == 0 {
            return None;
        }

        let mut stereo = Vec::with_capacity(frame_count * 2);
        for chunk in interleaved.chunks_exact(channels) {
            let (l, r) = if channels == 1 {
                (chunk[0], chunk[0])
            } else {
                (chunk[0], chunk[1])
            };
            stereo.push(l);
            stereo.push(r);
        }

        Some(Self {
            sample_rate: spec.sample_rate,
            frames: stereo,
        })
    }
}

/// Pre-decoded pack buffers ready for zero-allocation real-time playback.
#[derive(Debug)]
pub struct LoadedPack {
    pub id: String,
    press: HashMap<KeyGroup, Vec<Arc<PcmBuffer>>>,
    release: HashMap<KeyGroup, Vec<Arc<PcmBuffer>>>,
}

impl LoadedPack {
    pub fn from_pack(pack: &SoundPack) -> Option<Self> {
        let mut cache: HashMap<PathBuf, Arc<PcmBuffer>> = HashMap::new();
        let mut load_cached = |path: PathBuf| -> Option<Arc<PcmBuffer>> {
            if let Some(existing) = cache.get(&path) {
                return Some(Arc::clone(existing));
            }
            let buf = Arc::new(PcmBuffer::load_wav(&path)?);
            cache.insert(path, Arc::clone(&buf));
            Some(buf)
        };

        let mut press = HashMap::new();
        let mut release = HashMap::new();

        for group in KeyGroup::ALL {
            let press_list: Vec<Arc<PcmBuffer>> = pack
                .sound_paths(group, KeyPhase::Press)
                .into_iter()
                .filter_map(&mut load_cached)
                .collect();
            if !press_list.is_empty() {
                press.insert(group, press_list);
            }

            let release_list: Vec<Arc<PcmBuffer>> = pack
                .sound_paths(group, KeyPhase::Release)
                .into_iter()
                .filter_map(&mut load_cached)
                .collect();
            if !release_list.is_empty() {
                release.insert(group, release_list);
            }
        }

        if press.is_empty() {
            return None;
        }

        Some(Self {
            id: pack.id.clone(),
            press,
            release,
        })
    }

    pub fn buffers_for(&self, group: KeyGroup, phase: KeyPhase) -> &[Arc<PcmBuffer>] {
        match phase {
            KeyPhase::Press => {
                if let Some(list) = self.press.get(&group) {
                    if !list.is_empty() {
                        return list;
                    }
                }
                self.press.get(&KeyGroup::Alpha).map(Vec::as_slice).unwrap_or(&[])
            }
            // Never fall back to press buffers for a release event.
            KeyPhase::Release => self.release.get(&group).map(Vec::as_slice).unwrap_or(&[]),
        }
    }

    /// Returns a representative preview buffer without touching typing voice state.
    pub fn preview_buffer(&self) -> Option<Arc<PcmBuffer>> {
        for group in [
            KeyGroup::Alpha,
            KeyGroup::Space,
            KeyGroup::Enter,
            KeyGroup::Modifier,
            KeyGroup::Backspace,
            KeyGroup::Navigation,
        ] {
            if let Some(first) = self.press.get(&group).and_then(|v| v.first()) {
                return Some(Arc::clone(first));
            }
        }
        None
    }
}

#[derive(Debug, Default)]
struct Voice {
    buffer: Option<Arc<PcmBuffer>>,
    position: f64,
    rate: f64,
    gain_l: f32,
    gain_r: f32,
    start_seq: u64,
    active: bool,
}

impl Voice {
    fn start(
        &mut self,
        buffer: Arc<PcmBuffer>,
        rate: f64,
        pan: f32,
        gain: f32,
        start_seq: u64,
    ) {
        let clamped_pan = pan.clamp(-1.0, 1.0);
        let theta = (clamped_pan + 1.0) * FRAC_PI_4;
        // Constant-power panning normalized so center (pan = 0.0) has unity (1.0, 1.0) gain.
        let pan_l = theta.cos() * SQRT_2;
        let pan_r = theta.sin() * SQRT_2;

        self.buffer = Some(buffer);
        self.position = 0.0;
        self.rate = rate.max(0.25);
        self.gain_l = gain * pan_l * MASTER_HEADROOM;
        self.gain_r = gain * pan_r * MASTER_HEADROOM;
        self.start_seq = start_seq;
        self.active = true;
    }

    fn next_sample(&mut self, output_rate: f64) -> Option<(f32, f32)> {
        if !self.active {
            return None;
        }
        let Some(ref buf) = self.buffer else {
            self.active = false;
            return None;
        };

        let frame_count = buf.frame_count();
        if frame_count == 0 {
            self.active = false;
            self.buffer = None;
            return None;
        }

        let idx = self.position as usize;
        if idx >= frame_count {
            self.active = false;
            self.buffer = None;
            return None;
        }

        let frac = (self.position - idx as f64) as f32;
        let base = idx * 2;
        let l0 = buf.frames[base];
        let r0 = buf.frames[base + 1];

        let (l, r) = if idx + 1 < frame_count {
            let l1 = buf.frames[base + 2];
            let r1 = buf.frames[base + 3];
            (l0 + (l1 - l0) * frac, r0 + (r1 - r0) * frac)
        } else {
            // Smooth end fade on final fractional frame.
            let fade = 1.0 - frac;
            (l0 * fade, r0 * fade)
        };

        let step = (buf.sample_rate as f64 / output_rate.max(1.0)) * self.rate;
        self.position += step;
        if self.position >= frame_count as f64 {
            self.active = false;
            self.buffer = None;
        }

        Some((l * self.gain_l, r * self.gain_r))
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct RoundRobinState {
    next_index: usize,
    last_index: Option<usize>,
}

struct MixerState {
    active_pack: Option<Arc<LoadedPack>>,
    voices: [Voice; VOICE_COUNT],
    preview_voice: Voice,
    round_robin: [RoundRobinState; 12], // 6 groups * 2 phases
    tone_balance: f32,
    lp_l: f32,
    lp_r: f32,
    seq: u64,
    rng_state: u64,
}

impl MixerState {
    fn new() -> Self {
        Self {
            active_pack: None,
            voices: std::array::from_fn(|_| Voice::default()),
            preview_voice: Voice::default(),
            round_robin: [RoundRobinState::default(); 12],
            tone_balance: 0.0,
            lp_l: 0.0,
            lp_r: 0.0,
            seq: 0,
            rng_state: 0xD1B5_4A32_D192_ED03,
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        x
    }

    fn next_pitch_rate(&mut self, tier: VelocityTier, phase: KeyPhase, enabled: bool) -> f64 {
        if !enabled {
            return 1.0;
        }
        let spread = if tier == VelocityTier::Slam && phase == KeyPhase::Press {
            0.020 // ±2.0%
        } else {
            0.015 // ±1.5%
        };
        let unit = (self.next_u64() as f64) / (u64::MAX as f64); // 0..1
        1.0 + (unit * 2.0 - 1.0) * spread
    }

    fn round_robin_slot(group: KeyGroup, phase: KeyPhase) -> usize {
        let g = match group {
            KeyGroup::Alpha => 0,
            KeyGroup::Modifier => 1,
            KeyGroup::Space => 2,
            KeyGroup::Enter => 3,
            KeyGroup::Backspace => 4,
            KeyGroup::Navigation => 5,
        };
        let p = match phase {
            KeyPhase::Press => 0,
            KeyPhase::Release => 1,
        };
        g * 2 + p
    }

    fn pick_round_robin(&mut self, group: KeyGroup, phase: KeyPhase, count: usize) -> usize {
        if count <= 1 {
            return 0;
        }
        let slot = Self::round_robin_slot(group, phase);
        let state = self.round_robin[slot];
        let mut idx = state.next_index % count;
        if count >= 3 && (self.next_u64() % 3 == 0) {
            idx = (idx + 1) % count;
        }
        if Some(idx) == state.last_index {
            idx = (idx + 1) % count;
        }
        self.round_robin[slot] = RoundRobinState {
            next_index: (idx + 1) % count,
            last_index: Some(idx),
        };
        idx
    }

    fn allocate_voice_index(&self) -> usize {
        if let Some((idx, _)) = self.voices.iter().enumerate().find(|(_, v)| !v.active) {
            return idx;
        }
        // Voice stealing: evict the oldest active voice.
        let mut oldest_idx = 0;
        let mut oldest_seq = u64::MAX;
        for (idx, voice) in self.voices.iter().enumerate() {
            if voice.start_seq < oldest_seq {
                oldest_seq = voice.start_seq;
                oldest_idx = idx;
            }
        }
        oldest_idx
    }
}

/// Thread-safe, low-latency 16-voice stereo f32 PCM mixer with zero allocations in `render`.
pub struct Mixer {
    state: Mutex<MixerState>,
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

impl Mixer {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MixerState::new()),
        }
    }

    pub fn set_pack(&self, pack: Arc<LoadedPack>) {
        if let Ok(mut guard) = self.state.lock() {
            guard.active_pack = Some(pack);
            guard.round_robin = [RoundRobinState::default(); 12];
        }
    }

    pub fn active_pack_id(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|g| g.active_pack.as_ref().map(|p| p.id.clone()))
    }

    pub fn set_tone_balance(&self, tone_balance: f64) {
        if let Ok(mut guard) = self.state.lock() {
            guard.tone_balance = if tone_balance.is_finite() {
                tone_balance.clamp(-1.0, 1.0) as f32
            } else {
                0.0
            };
        }
    }

    /// Triggers a keystroke sound on one of the 16 typing voices.
    pub fn trigger_key(
        &self,
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        vk_code: u16,
        volume_multiplier: f64,
        config: &AppConfig,
        bypass_enabled: bool,
    ) {
        if !bypass_enabled {
            if !config.is_enabled {
                return;
            }
            if phase == KeyPhase::Release && !config.release_enabled {
                return;
            }
        }

        let gain = compute_gain(
            config.volume,
            tier,
            volume_multiplier,
            config.release_volume,
            phase == KeyPhase::Release,
        );
        if gain <= 0.0005 {
            return;
        }

        let pan = if config.spatial_audio {
            let width = if config.spatial_width.is_finite() {
                config.spatial_width.clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            (KeyGroup::pan_position(vk_code) * width).clamp(-1.0, 1.0)
        } else {
            0.0
        };

        let Ok(mut guard) = self.state.lock() else {
            return;
        };
        let Some(pack) = guard.active_pack.clone() else {
            return;
        };
        let buffers = pack.buffers_for(group, phase);
        if buffers.is_empty() {
            return;
        }

        let idx = guard.pick_round_robin(group, phase, buffers.len());
        let buf = Arc::clone(&buffers[idx]);
        let rate = guard.next_pitch_rate(tier, phase, config.pitch_variation);
        let voice_idx = guard.allocate_voice_index();
        guard.seq = guard.seq.wrapping_add(1);
        let seq = guard.seq;
        guard.voices[voice_idx].start(buf, rate, pan, gain, seq);
    }

    /// Plays a buffer on the isolated preview slot without disturbing the active pack or typing voices.
    pub fn trigger_preview(&self, buffer: Arc<PcmBuffer>, volume: f64) {
        if !volume.is_finite() || volume <= 0.001 {
            return;
        }
        let gain = volume.clamp(0.0, 1.0) as f32;
        if let Ok(mut guard) = self.state.lock() {
            guard.seq = guard.seq.wrapping_add(1);
            let seq = guard.seq;
            guard.preview_voice.start(buffer, 1.0, 0.0, gain, seq);
        }
    }

    /// Renders interleaved audio frames directly into `out`.
    /// Strictly zero heap allocations; uses `try_lock` so the audio callback never blocks.
    pub fn render(&self, out: &mut [f32], channels: usize, sample_rate: u32) {
        if channels == 0 {
            return;
        }
        let Ok(mut guard) = self.state.try_lock() else {
            out.fill(0.0);
            return;
        };

        let sr = (sample_rate.max(1)) as f64;
        let alpha = 1.0 - (-2.0 * std::f32::consts::PI * TILT_CUTOFF_HZ / sr as f32).exp();
        let tone = guard.tone_balance;
        let (low_gain, high_gain) = if tone < 0.0 {
            let amt = -tone;
            (1.0 + amt * 0.65, 1.0 - amt * 0.55)
        } else {
            (1.0 - tone * 0.55, 1.0 + tone * 0.65)
        };

        let mut lp_l = guard.lp_l;
        let mut lp_r = guard.lp_r;

        for frame in out.chunks_mut(channels) {
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            for voice in &mut guard.voices {
                if let Some((l, r)) = voice.next_sample(sr) {
                    sum_l += l;
                    sum_r += r;
                }
            }
            if let Some((l, r)) = guard.preview_voice.next_sample(sr) {
                sum_l += l;
                sum_r += r;
            }

            if !sum_l.is_finite() {
                sum_l = 0.0;
            }
            if !sum_r.is_finite() {
                sum_r = 0.0;
            }

            // 1-pole tilt EQ (Thock <-> Clack). At tone == 0.0, low + high == sum cleanly.
            lp_l += alpha * (sum_l - lp_l);
            lp_r += alpha * (sum_r - lp_r);
            let out_l = (lp_l * low_gain + (sum_l - lp_l) * high_gain).tanh() * OUTPUT_CEILING;
            let out_r = (lp_r * low_gain + (sum_r - lp_r) * high_gain).tanh() * OUTPUT_CEILING;

            if channels == 1 || frame.len() < 2 {
                frame[0] = (out_l + out_r) * 0.5;
            } else {
                frame[0] = out_l;
                frame[1] = out_r;
                for extra in &mut frame[2..] {
                    *extra = 0.0;
                }
            }
        }

        guard.lp_l = if lp_l.is_finite() { lp_l } else { 0.0 };
        guard.lp_r = if lp_r.is_finite() { lp_r } else { 0.0 };
    }

    pub fn active_voice_count(&self) -> usize {
        self.state
            .lock()
            .map(|g| g.voices.iter().filter(|v| v.active).count())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keygroup::vk;

    fn make_dc_buffer(sample_rate: u32, frames: usize, value: f32) -> Arc<PcmBuffer> {
        let mut data = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            data.push(value);
            data.push(value);
        }
        Arc::new(PcmBuffer::from_stereo(sample_rate, data))
    }

    fn make_sine_buffer(sample_rate: u32, frames: usize, freq_hz: f32, amp: f32) -> Arc<PcmBuffer> {
        let mut data = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f32 / sample_rate as f32;
            let s = (2.0 * std::f32::consts::PI * freq_hz * t).sin() * amp;
            data.push(s);
            data.push(s);
        }
        Arc::new(PcmBuffer::from_stereo(sample_rate, data))
    }

    fn make_single_pack(id: &str, buf: Arc<PcmBuffer>) -> Arc<LoadedPack> {
        let mut press = HashMap::new();
        press.insert(KeyGroup::Alpha, vec![buf]);
        Arc::new(LoadedPack {
            id: id.to_string(),
            press,
            release: HashMap::new(),
        })
    }

    #[test]
    fn volume_zero_is_true_silence() {
        let mixer = Mixer::new();
        mixer.set_pack(make_single_pack("dc", make_dc_buffer(48_000, 128, 0.9)));
        let cfg = AppConfig {
            volume: 0.0,
            ..AppConfig::default()
        };
        mixer.trigger_key(KeyGroup::Alpha, KeyPhase::Press, VelocityTier::Slam, vk::A, 1.05, &cfg, false);
        assert_eq!(mixer.active_voice_count(), 0);

        let mut out = vec![0.0f32; 256];
        mixer.render(&mut out, 2, 48_000);
        assert!(out.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn spatial_panning_biases_left_and_right_channels() {
        let mixer = Mixer::new();
        mixer.set_pack(make_single_pack("dc", make_dc_buffer(48_000, 256, 0.5)));
        let cfg = AppConfig {
            volume: 1.0,
            spatial_audio: true,
            spatial_width: 1.0,
            pitch_variation: false,
            ..AppConfig::default()
        };

        // Left key (Q -> pan -0.29).
        mixer.trigger_key(KeyGroup::Alpha, KeyPhase::Press, VelocityTier::Slam, vk::Q, 1.05, &cfg, false);
        let mut left_out = vec![0.0f32; 64];
        mixer.render(&mut left_out, 2, 48_000);
        assert!(left_out[0] > left_out[1], "left key should be louder on L channel");

        // Flush, then right key (P -> pan +0.25).
        let mixer_r = Mixer::new();
        mixer_r.set_pack(make_single_pack("dc", make_dc_buffer(48_000, 256, 0.5)));
        mixer_r.trigger_key(KeyGroup::Alpha, KeyPhase::Press, VelocityTier::Slam, vk::P, 1.05, &cfg, false);
        let mut right_out = vec![0.0f32; 64];
        mixer_r.render(&mut right_out, 2, 48_000);
        assert!(right_out[1] > right_out[0], "right key should be louder on R channel");
    }

    #[test]
    fn tilt_eq_changes_high_frequency_energy() {
        let high_tone = make_sine_buffer(48_000, 1024, 6000.0, 0.4);
        let cfg = AppConfig {
            volume: 1.0,
            spatial_audio: false,
            pitch_variation: false,
            ..AppConfig::default()
        };

        let rms = |tone: f64| -> f32 {
            let m = Mixer::new();
            m.set_pack(make_single_pack("hi", Arc::clone(&high_tone)));
            m.set_tone_balance(tone);
            m.trigger_key(KeyGroup::Alpha, KeyPhase::Press, VelocityTier::Slam, vk::G, 1.05, &cfg, false);
            let mut out = vec![0.0f32; 1024];
            m.render(&mut out, 2, 48_000);
            let energy: f32 = out.iter().map(|s| s * s).sum();
            (energy / out.len() as f32).sqrt()
        };

        let thock_rms = rms(-1.0);
        let neutral_rms = rms(0.0);
        let clack_rms = rms(1.0);
        assert!(thock_rms < neutral_rms, "thock should attenuate highs");
        assert!(clack_rms > neutral_rms, "clack should boost highs");
    }

    #[test]
    fn voice_stealing_caps_active_voices_at_16() {
        let mixer = Mixer::new();
        mixer.set_pack(make_single_pack("long", make_dc_buffer(48_000, 10_000, 0.1)));
        let cfg = AppConfig {
            volume: 0.8,
            pitch_variation: false,
            ..AppConfig::default()
        };

        for _ in 0..24 {
            mixer.trigger_key(KeyGroup::Alpha, KeyPhase::Press, VelocityTier::Hard, vk::A, 0.9, &cfg, false);
        }
        assert_eq!(mixer.active_voice_count(), VOICE_COUNT);
    }

    #[test]
    fn linear_resampler_scales_44100_to_48000_duration() {
        let mixer = Mixer::new();
        mixer.set_pack(make_single_pack("sr", make_dc_buffer(44_100, 441, 0.5)));
        let cfg = AppConfig {
            volume: 1.0,
            spatial_audio: false,
            pitch_variation: false,
            ..AppConfig::default()
        };
        mixer.trigger_key(KeyGroup::Alpha, KeyPhase::Press, VelocityTier::Slam, vk::G, 1.05, &cfg, false);

        let mut out = vec![0.0f32; 600 * 2];
        mixer.render(&mut out, 2, 48_000);
        // 441 frames @ 44.1 kHz == 480 frames @ 48 kHz.
        let non_zero_frames = out
            .chunks_exact(2)
            .filter(|f| f[0].abs() > 0.001)
            .count();
        assert!(
            (478..=482).contains(&non_zero_frames),
            "expected ~480 resampled frames, got {}",
            non_zero_frames
        );
    }

    #[test]
    fn preview_slot_is_isolated_from_active_pack() {
        let mixer = Mixer::new();
        let active_pack = make_single_pack("holy-panda", make_dc_buffer(48_000, 100, 0.0));
        mixer.set_pack(active_pack);

        let preview = make_dc_buffer(48_000, 64, 0.6);
        mixer.trigger_preview(preview, 0.8);

        let mut out = vec![0.0f32; 64 * 2];
        mixer.render(&mut out, 2, 48_000);
        assert!(out[0] > 0.1, "preview audio should play");
        assert_eq!(mixer.active_pack_id().as_deref(), Some("holy-panda"));
        assert_eq!(mixer.active_voice_count(), 0, "preview must not consume typing voices");
    }

    #[test]
    fn tanh_limiter_prevents_clipping_with_16_slam_voices() {
        let mixer = Mixer::new();
        mixer.set_pack(make_single_pack("hot", make_dc_buffer(48_000, 256, 1.0)));
        mixer.set_tone_balance(1.0);
        let cfg = AppConfig {
            volume: 1.0,
            spatial_audio: false,
            pitch_variation: false,
            ..AppConfig::default()
        };
        for _ in 0..VOICE_COUNT {
            mixer.trigger_key(KeyGroup::Alpha, KeyPhase::Press, VelocityTier::Slam, vk::G, 1.05, &cfg, false);
        }

        let mut out = vec![0.0f32; 256 * 2];
        mixer.render(&mut out, 2, 48_000);
        for &sample in &out {
            assert!(sample.is_finite());
            assert!(sample > -1.0 && sample < 1.0, "sample {} clipped", sample);
        }
    }

    #[test]
    fn round_robin_avoids_immediate_repeat() {
        let mut state = MixerState::new();
        let mut prev = None;
        for _ in 0..50 {
            let idx = state.pick_round_robin(KeyGroup::Alpha, KeyPhase::Press, 5);
            if let Some(p) = prev {
                assert_ne!(idx, p, "round-robin repeated index {}", idx);
            }
            prev = Some(idx);
        }
    }

    #[test]
    fn loads_real_wav_from_holy_panda_pack() {
        let wav_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("Klickr")
            .join("Sources")
            .join("KlickrCore")
            .join("Resources")
            .join("SoundPacks")
            .join("holy-panda")
            .join("press")
            .join("alpha_1.wav");
        let pcm = PcmBuffer::load_wav(&wav_path).expect("should decode real holy-panda alpha_1.wav");
        assert_eq!(pcm.sample_rate, 44_100);
        assert!(pcm.frame_count() > 100);
        assert!(pcm.frames.iter().all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
    }
}
