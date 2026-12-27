use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_4, SQRT_2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use hound::{SampleFormat, WavReader};

use crate::config::AppConfig;
use crate::keygroup::{vk, KeyGroup, KeyPhase};
use crate::pack::SoundPack;
use crate::velocity::{compute_gain, VelocityTier};

pub const VOICE_COUNT: usize = 16;
pub const DEMO_VOICE_COUNT: usize = 8;
const MAX_BUFFER_SECONDS: u32 = 10;
const MASTER_HEADROOM: f32 = 0.82; // ~-1.7 dB headroom before soft tanh limiter
const OUTPUT_CEILING: f32 = 0.98; // ~-0.18 dBFS true-peak ceiling after tanh saturation
const TILT_CUTOFF_HZ: f32 = 1200.0;
const MAX_REVERB_MIX: f64 = 0.25;
/// Samples over which a stolen voice fades out under its replacement
/// (~2 ms at 48 kHz): long enough to kill the click, short enough to
/// stay inaudible as a separate event.
const STEAL_FADE_SAMPLES: u32 = 96;
/// Per-frame decay applied to the held last frame while the mixer lock is
/// contended, so a contended render buffer fades instead of cutting to
/// digital silence (which clicks) or holding a DC level (which thumps).
const CONTENTION_DECAY: f32 = 0.92;

// Pre-allocated maximum delay buffer sizes (supports up to 192 kHz with zero render allocations).
const COMB1_MAX_LEN: usize = 4096;
const COMB2_MAX_LEN: usize = 8192;
const ALLPASS_MAX_LEN: usize = 2048;

/// Snapshot of the most recent triggered keystroke for live UI telemetry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TelemetrySnapshot {
    pub seq: u64,
    pub group: KeyGroup,
    pub phase: KeyPhase,
    pub tier: VelocityTier,
    pub velocity_multiplier: f64,
    pub active_voices: usize,
    pub timestamp_sec: f64,
}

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
                    Some(if v.is_finite() {
                        v.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    })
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
                .map(|s| {
                    s.ok()
                        .map(|v| ((v as f32) / 2_147_483_648.0).clamp(-1.0, 1.0))
                })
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
        Self::from_pack_with_cancel(pack, || false)
    }

    pub fn from_pack_with_cancel(
        pack: &SoundPack,
        should_cancel: impl Fn() -> bool,
    ) -> Option<Self> {
        let mut cache: HashMap<PathBuf, Arc<PcmBuffer>> = HashMap::new();
        let mut load_cached = |path: PathBuf| -> Option<Arc<PcmBuffer>> {
            if should_cancel() {
                return None;
            }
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
            if should_cancel() {
                return None;
            }
            let press_paths = pack.sound_paths(group, KeyPhase::Press);
            let mut press_list = Vec::with_capacity(press_paths.len());
            for path in press_paths {
                if should_cancel() {
                    return None;
                }
                if let Some(buf) = load_cached(path) {
                    press_list.push(buf);
                }
            }
            if !press_list.is_empty() {
                press.insert(group, press_list);
            }

            let release_paths = pack.sound_paths(group, KeyPhase::Release);
            let mut release_list = Vec::with_capacity(release_paths.len());
            for path in release_paths {
                if should_cancel() {
                    return None;
                }
                if let Some(buf) = load_cached(path) {
                    release_list.push(buf);
                }
            }
            if !release_list.is_empty() {
                release.insert(group, release_list);
            }
        }

        if should_cancel() || press.is_empty() {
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
                self.press
                    .get(&KeyGroup::Alpha)
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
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
    // Previous (stolen) voice still fading out under the current one.
    fade_buffer: Option<Arc<PcmBuffer>>,
    fade_position: f64,
    fade_rate: f64,
    fade_gain_l: f32,
    fade_gain_r: f32,
    fade_remaining: u32,
}

/// Interpolated stereo sample from `buf` at `position`, advancing it by one
/// output frame. Returns `None` once the buffer is exhausted.
fn sample_buffer(
    buf: &PcmBuffer,
    position: &mut f64,
    rate: f64,
    gain_l: f32,
    gain_r: f32,
    output_rate: f64,
) -> Option<(f32, f32)> {
    let frame_count = buf.frame_count();
    if frame_count == 0 {
        return None;
    }
    let idx = *position as usize;
    if idx >= frame_count {
        return None;
    }
    let frac = (*position - idx as f64) as f32;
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
    let step = (buf.sample_rate as f64 / output_rate.max(1.0)) * rate;
    *position += step;
    Some((l * gain_l, r * gain_r))
}

impl Voice {
    fn start(&mut self, buffer: Arc<PcmBuffer>, rate: f64, pan: f32, gain: f32, start_seq: u64) {
        let clamped_pan = pan.clamp(-1.0, 1.0);
        let theta = (clamped_pan + 1.0) * FRAC_PI_4;
        // Constant-power panning normalized so center (pan = 0.0) has unity (1.0, 1.0) gain.
        let pan_l = theta.cos() * SQRT_2;
        let pan_r = theta.sin() * SQRT_2;

        // Stealing a still-sounding voice: keep it as a short fade-out tail
        // under the new voice instead of cutting it mid-waveform (click).
        if self.active {
            if let Some(previous) = self.buffer.take() {
                self.fade_buffer = Some(previous);
                self.fade_position = self.position;
                self.fade_rate = self.rate;
                self.fade_gain_l = self.gain_l;
                self.fade_gain_r = self.gain_r;
                self.fade_remaining = STEAL_FADE_SAMPLES;
            }
        }
        self.buffer = Some(buffer);
        self.position = 0.0;
        self.rate = rate.max(0.25);
        self.gain_l = gain * pan_l * MASTER_HEADROOM;
        self.gain_r = gain * pan_r * MASTER_HEADROOM;
        self.start_seq = start_seq;
        self.active = true;
    }

    fn fade_out(&mut self) {
        if !self.active {
            return;
        }
        if let Some(previous) = self.buffer.take() {
            self.fade_buffer = Some(previous);
            self.fade_position = self.position;
            self.fade_rate = self.rate;
            self.fade_gain_l = self.gain_l;
            self.fade_gain_r = self.gain_r;
            self.fade_remaining = STEAL_FADE_SAMPLES;
        }
        if self.fade_buffer.is_none() || self.fade_remaining == 0 {
            self.active = false;
        }
    }

    fn next_sample(
        &mut self,
        output_rate: f64,
        retired: &mut Vec<Arc<PcmBuffer>>,
    ) -> Option<(f32, f32)> {
        if !self.active {
            return None;
        }

        let mut out = (0.0f32, 0.0f32);
        let mut produced = false;
        let mut main_done = self.buffer.is_none();

        // Disjoint field borrows: no Arc clone (atomic refcount) per sample.
        let main_sample = match &self.buffer {
            Some(buf) => sample_buffer(
                buf,
                &mut self.position,
                self.rate,
                self.gain_l,
                self.gain_r,
                output_rate,
            ),
            None => None,
        };
        match main_sample {
            Some((l, r)) => {
                out.0 += l;
                out.1 += r;
                produced = true;
                let exhausted = self
                    .buffer
                    .as_ref()
                    .map(|buf| self.position >= buf.frame_count() as f64)
                    .unwrap_or(true);
                if exhausted {
                    main_done = true;
                    try_retire(&mut self.buffer, retired);
                }
            }
            None => {
                main_done = true;
                try_retire(&mut self.buffer, retired);
            }
        }

        if self.fade_remaining > 0 {
            // Linear ramp 1.0 -> 0.0 across the fade window.
            let scale = self.fade_remaining as f32 / STEAL_FADE_SAMPLES as f32;
            let fade_sample = match &self.fade_buffer {
                Some(buf) => sample_buffer(
                    buf,
                    &mut self.fade_position,
                    self.fade_rate,
                    self.fade_gain_l * scale,
                    self.fade_gain_r * scale,
                    output_rate,
                ),
                None => None,
            };
            if let Some((l, r)) = fade_sample {
                out.0 += l;
                out.1 += r;
                produced = true;
            }
            self.fade_remaining -= 1;
            if self.fade_remaining == 0 {
                try_retire(&mut self.fade_buffer, retired);
            }
        }

        if main_done && self.fade_remaining == 0 {
            self.active = false;
        }
        if produced {
            Some(out)
        } else {
            None
        }
    }
}

struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    len: usize,
    lp: f32,
    feedback: f32,
    damp: f32,
}

impl CombFilter {
    fn new(max_len: usize, default_len: usize, feedback: f32, damp: f32) -> Self {
        Self {
            buf: vec![0.0; max_len],
            idx: 0,
            len: default_len.clamp(1, max_len),
            lp: 0.0,
            feedback,
            damp,
        }
    }

    fn set_delay_len(&mut self, len: usize) {
        let clamped = len.clamp(1, self.buf.len());
        if clamped != self.len {
            self.len = clamped;
            self.idx = 0;
            self.lp = 0.0;
            self.buf.fill(0.0);
        }
    }

    fn clear(&mut self) {
        self.idx = 0;
        self.lp = 0.0;
        self.buf.fill(0.0);
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.buf[self.idx];
        self.lp = delayed * (1.0 - self.damp) + self.lp * self.damp;
        if !self.lp.is_finite() || self.lp.abs() < 1e-7 {
            self.lp = 0.0;
        }
        let next = input + self.lp * self.feedback;
        self.buf[self.idx] = if next.is_finite() && next.abs() >= 1e-7 {
            next
        } else {
            0.0
        };
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        delayed
    }
}

struct AllpassFilter {
    buf: Vec<f32>,
    idx: usize,
    len: usize,
    gain: f32,
}

impl AllpassFilter {
    fn new(max_len: usize, default_len: usize, gain: f32) -> Self {
        Self {
            buf: vec![0.0; max_len],
            idx: 0,
            len: default_len.clamp(1, max_len),
            gain,
        }
    }

    fn set_delay_len(&mut self, len: usize) {
        let clamped = len.clamp(1, self.buf.len());
        if clamped != self.len {
            self.len = clamped;
            self.idx = 0;
            self.buf.fill(0.0);
        }
    }

    fn clear(&mut self) {
        self.idx = 0;
        self.buf.fill(0.0);
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.buf[self.idx];
        let v = input + delayed * self.gain;
        self.buf[self.idx] = if v.is_finite() && v.abs() >= 1e-7 {
            v
        } else {
            0.0
        };
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        let out = delayed - v * self.gain;
        if out.is_finite() && out.abs() >= 1e-7 {
            out
        } else {
            0.0
        }
    }
}

/// Lightweight 2-comb + 1-allpass stereo Schroeder small-room reverb with fixed pre-allocated buffers.
struct StereoReverb {
    comb_l1: CombFilter,
    comb_l2: CombFilter,
    comb_r1: CombFilter,
    comb_r2: CombFilter,
    allpass_l: AllpassFilter,
    allpass_r: AllpassFilter,
    configured_rate: u32,
    tail_active: bool,
    quiet_samples: usize,
}

impl StereoReverb {
    fn new() -> Self {
        Self {
            comb_l1: CombFilter::new(COMB1_MAX_LEN, 743, 0.74, 0.35),
            comb_l2: CombFilter::new(COMB2_MAX_LEN, 1109, 0.78, 0.35),
            comb_r1: CombFilter::new(COMB1_MAX_LEN, 773, 0.74, 0.35),
            comb_r2: CombFilter::new(COMB2_MAX_LEN, 1153, 0.78, 0.35),
            allpass_l: AllpassFilter::new(ALLPASS_MAX_LEN, 227, 0.50),
            allpass_r: AllpassFilter::new(ALLPASS_MAX_LEN, 241, 0.50),
            configured_rate: 48_000,
            tail_active: false,
            quiet_samples: 0,
        }
    }

    fn configure_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if sr == self.configured_rate {
            return;
        }
        self.configured_rate = sr;
        let scale = sr as f64 / 48_000.0;
        let scaled =
            |base_48k: usize| -> usize { ((base_48k as f64 * scale).round() as usize).max(16) };
        self.comb_l1.set_delay_len(scaled(743));
        self.comb_l2.set_delay_len(scaled(1109));
        self.comb_r1.set_delay_len(scaled(773));
        self.comb_r2.set_delay_len(scaled(1153));
        self.allpass_l.set_delay_len(scaled(227));
        self.allpass_r.set_delay_len(scaled(241));
        self.tail_active = false;
        self.quiet_samples = 0;
    }

    fn clear(&mut self) {
        self.comb_l1.clear();
        self.comb_l2.clear();
        self.comb_r1.clear();
        self.comb_r2.clear();
        self.allpass_l.clear();
        self.allpass_r.clear();
        self.tail_active = false;
        self.quiet_samples = 0;
    }

    #[inline]
    fn process_sample(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let feed_l = in_l * 0.75 + in_r * 0.25;
        let feed_r = in_r * 0.75 + in_l * 0.25;

        let c_l = (self.comb_l1.process(feed_l) + self.comb_l2.process(feed_l)) * 0.5;
        let c_r = (self.comb_r1.process(feed_r) + self.comb_r2.process(feed_r)) * 0.5;

        let wet_l = self.allpass_l.process(c_l);
        let wet_r = self.allpass_r.process(c_r);

        if in_l.abs() > 1e-6 || in_r.abs() > 1e-6 || wet_l.abs() > 1e-5 || wet_r.abs() > 1e-5 {
            self.tail_active = true;
            self.quiet_samples = 0;
        } else if self.tail_active {
            self.quiet_samples = self.quiet_samples.saturating_add(1);
            // Wait a full longest-comb + allpass cycle of silence before clearing tail state.
            let settle_window = self.comb_r2.len + self.allpass_r.len + 64;
            if self.quiet_samples >= settle_window {
                self.clear();
            }
        }

        (wet_l, wet_r)
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct RoundRobinState {
    next_index: usize,
    last_index: Option<usize>,
}

/// Pre-reserved capacity for buffers retired by the audio thread between non-RT drains.
/// Total live voice buffer slots = (VOICE_COUNT + DEMO_VOICE_COUNT + 1) * 2 = 50.
const RETIRED_BUFFER_CAPACITY: usize = 128;

/// Moves `slot` into `retired` without dropping or reallocating.
/// If `retired` is already full, leaves the `Arc` parked in `slot` so the
/// audio thread still never deallocates; the next non-RT drain collects it.
#[inline]
fn try_retire(slot: &mut Option<Arc<PcmBuffer>>, retired: &mut Vec<Arc<PcmBuffer>>) {
    if slot.is_some() && retired.len() < retired.capacity() {
        if let Some(buf) = slot.take() {
            retired.push(buf);
        }
    }
}

struct MixerState {
    active_pack: Option<Arc<LoadedPack>>,
    voices: [Voice; VOICE_COUNT],
    preview_voice: Voice,
    round_robin: [RoundRobinState; 12], // 6 groups * 2 phases
    demo_pack: Option<Arc<LoadedPack>>,
    demo_voices: [Voice; DEMO_VOICE_COUNT],
    demo_round_robin: [RoundRobinState; 12],
    retired_buffers: Vec<Arc<PcmBuffer>>,
    tone_balance: f32,
    reverb_mix: f32,
    reverb: StereoReverb,
    lp_l: f32,
    lp_r: f32,
    seq: u64,
    telemetry_seq: u64,
    telemetry: Option<TelemetrySnapshot>,
    rng_state: u64,
}

impl MixerState {
    fn new() -> Self {
        Self {
            active_pack: None,
            voices: std::array::from_fn(|_| Voice::default()),
            preview_voice: Voice::default(),
            round_robin: [RoundRobinState::default(); 12],
            demo_pack: None,
            demo_voices: std::array::from_fn(|_| Voice::default()),
            demo_round_robin: [RoundRobinState::default(); 12],
            retired_buffers: Vec::with_capacity(RETIRED_BUFFER_CAPACITY),
            tone_balance: 0.0,
            reverb_mix: 0.0,
            reverb: StereoReverb::new(),
            lp_l: 0.0,
            lp_r: 0.0,
            seq: 0,
            telemetry_seq: 0,
            telemetry: None,
            rng_state: 0xD1B5_4A32_D192_ED03,
        }
    }

    fn is_idle(&self) -> bool {
        !self.voices.iter().any(|v| v.active)
            && !self.preview_voice.active
            && !self.demo_voices.iter().any(|v| v.active)
            && !self.reverb.tail_active
    }

    fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    fn record_telemetry_locked(
        &mut self,
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        velocity_multiplier: f64,
        timestamp_sec: f64,
    ) {
        self.telemetry_seq = self.telemetry_seq.wrapping_add(1);
        self.telemetry = Some(TelemetrySnapshot {
            seq: self.telemetry_seq,
            group,
            phase,
            tier,
            velocity_multiplier,
            active_voices: self.active_voice_count(),
            timestamp_sec,
        });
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

    fn pick_round_robin_in(
        rr: &mut [RoundRobinState; 12],
        rng_roll: u64,
        group: KeyGroup,
        phase: KeyPhase,
        count: usize,
    ) -> usize {
        if count <= 1 {
            return 0;
        }
        let slot = Self::round_robin_slot(group, phase);
        let state = rr[slot];
        let mut idx = state.next_index % count;
        if count >= 3 && rng_roll.is_multiple_of(3) {
            idx = (idx + 1) % count;
        }
        if Some(idx) == state.last_index {
            idx = (idx + 1) % count;
        }
        rr[slot] = RoundRobinState {
            next_index: (idx + 1) % count,
            last_index: Some(idx),
        };
        idx
    }

    fn pick_round_robin(&mut self, group: KeyGroup, phase: KeyPhase, count: usize) -> usize {
        let roll = self.next_u64();
        Self::pick_round_robin_in(&mut self.round_robin, roll, group, phase, count)
    }

    fn allocate_voice_index_in(voices: &[Voice]) -> usize {
        if let Some((idx, _)) = voices.iter().enumerate().find(|(_, v)| !v.active) {
            return idx;
        }
        // Voice stealing: evict the oldest active voice.
        let mut oldest_idx = 0;
        let mut oldest_seq = u64::MAX;
        for (idx, voice) in voices.iter().enumerate() {
            if voice.start_seq < oldest_seq {
                oldest_seq = voice.start_seq;
                oldest_idx = idx;
            }
        }
        oldest_idx
    }

    fn allocate_voice_index(&self) -> usize {
        Self::allocate_voice_index_in(&self.voices)
    }
}

/// Thread-safe, low-latency 16-voice stereo f32 PCM mixer with zero allocations in `render`.
pub struct Mixer {
    state: Mutex<MixerState>,
    /// Last rendered stereo frame (f32 bits), held lock-free so a contended
    /// `render` can fade from it instead of emitting an abrupt silence cut.
    last_out_l: AtomicU32,
    last_out_r: AtomicU32,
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
            last_out_l: AtomicU32::new(0),
            last_out_r: AtomicU32::new(0),
        }
    }

    pub fn set_pack(&self, pack: Arc<LoadedPack>) {
        let (old, trash) = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            let old = guard.active_pack.replace(pack);
            guard.round_robin = [RoundRobinState::default(); 12];
            let trash = Self::take_retired_locked(&mut guard);
            (old, trash)
        };
        drop((old, trash));
    }

    fn take_retired_locked(state: &mut MixerState) -> Vec<Arc<PcmBuffer>> {
        let mut trash = Vec::new();
        if !state.retired_buffers.is_empty() {
            trash.append(&mut state.retired_buffers);
        }
        // Sweep any buffers left parked on inactive voices after a full-queue burst.
        for v in state
            .voices
            .iter_mut()
            .chain(state.demo_voices.iter_mut())
            .chain(std::iter::once(&mut state.preview_voice))
        {
            if !v.active {
                if let Some(b) = v.buffer.take() {
                    trash.push(b);
                }
                if let Some(b) = v.fade_buffer.take() {
                    trash.push(b);
                }
            }
        }
        trash
    }

    /// Drops retired PCM buffers outside the mixer lock on a non-RT thread.
    pub fn drain_retired(&self) {
        let trash = match self.state.lock() {
            Ok(mut guard) => Self::take_retired_locked(&mut guard),
            Err(_) => return,
        };
        drop(trash);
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

    pub fn set_reverb_mix(&self, mix: f64) {
        let clamped = if mix.is_finite() {
            mix.clamp(0.0, MAX_REVERB_MIX) as f32
        } else {
            0.0
        };
        if let Ok(mut guard) = self.state.lock() {
            guard.reverb_mix = clamped;
            if clamped <= 0.0001 {
                guard.reverb.clear();
            }
        }
    }

    pub fn reverb_mix(&self) -> f64 {
        self.state
            .lock()
            .map(|g| g.reverb_mix as f64)
            .unwrap_or(0.0)
    }

    /// Records a keystroke telemetry snapshot explicitly (e.g., with caller uptime timestamp).
    pub fn record_telemetry(
        &self,
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        velocity_multiplier: f64,
        timestamp_sec: f64,
    ) {
        if let Ok(mut guard) = self.state.lock() {
            guard.record_telemetry_locked(group, phase, tier, velocity_multiplier, timestamp_sec);
        }
    }

    /// Returns the most recent telemetry snapshot once at least one key has triggered.
    pub fn telemetry(&self) -> Option<TelemetrySnapshot> {
        let guard = self.state.lock().ok()?;
        guard.telemetry.map(|mut snap| {
            snap.active_voices = guard.active_voice_count();
            snap
        })
    }

    /// Returns `true` when no typing voice, preview voice, or reverb tail is active.
    pub fn is_idle(&self) -> bool {
        self.state.lock().map(|g| g.is_idle()).unwrap_or(false)
    }

    /// Triggers a representative test keystroke (`Alpha`, `Press`, `Hard`, `vk::G`) bypassing mute.
    pub fn trigger_test_stroke(&self, config: &AppConfig) {
        self.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Hard,
            vk::G,
            1.0,
            config,
            true,
        );
    }

    /// Triggers a keystroke sound on one of the 16 typing voices.
    /// Signature kept unchanged for `KlickrLinux` compatibility.
    #[allow(clippy::too_many_arguments)]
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
        self.trigger_key_with_time(
            group,
            phase,
            tier,
            vk_code,
            volume_multiplier,
            config,
            bypass_enabled,
            0.0,
        );
    }

    /// Triggers a keystroke sound and records telemetry with `timestamp_sec` under a single lock.
    #[allow(clippy::too_many_arguments)]
    pub fn trigger_key_with_time(
        &self,
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        vk_code: u16,
        volume_multiplier: f64,
        config: &AppConfig,
        bypass_enabled: bool,
        timestamp_sec: f64,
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

        let trash = {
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
            guard.record_telemetry_locked(group, phase, tier, volume_multiplier, timestamp_sec);
            Self::take_retired_locked(&mut guard)
        };
        drop(trash);
    }

    /// Plays a buffer on the isolated preview slot without disturbing the active pack or typing voices.
    pub fn trigger_preview(&self, buffer: Arc<PcmBuffer>, volume: f64) {
        if !volume.is_finite() || volume <= 0.001 {
            return;
        }
        let gain = volume.clamp(0.0, 1.0) as f32;
        let trash = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            guard.seq = guard.seq.wrapping_add(1);
            let seq = guard.seq;
            guard.preview_voice.start(buffer, 1.0, 0.0, gain, seq);
            Self::take_retired_locked(&mut guard)
        };
        drop(trash);
    }

    /// Clears the active typing pack (used when the last installed pack is deleted).
    pub fn clear_pack(&self) {
        let (old, trash) = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            let old = guard.active_pack.take();
            guard.round_robin = [RoundRobinState::default(); 12];
            let trash = Self::take_retired_locked(&mut guard);
            (old, trash)
        };
        drop((old, trash));
    }

    /// Cheap snapshot of the currently loaded typing pack (for zero-decode single-pack demos).
    pub fn active_pack(&self) -> Option<Arc<LoadedPack>> {
        self.state.lock().ok()?.active_pack.as_ref().map(Arc::clone)
    }

    /// Installs an isolated pack for multi-voice Text Demo / Tour playback without touching `active_pack`.
    pub fn set_demo_pack(&self, pack: Arc<LoadedPack>) {
        let (old, trash) = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            let old = guard.demo_pack.replace(pack);
            guard.demo_round_robin = [RoundRobinState::default(); 12];
            let trash = Self::take_retired_locked(&mut guard);
            (old, trash)
        };
        drop((old, trash));
    }

    /// Releases the isolated demo pack buffer immediately (freeing memory after stop/finish).
    pub fn clear_demo_pack(&self) {
        let (old, trash) = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            let old = guard.demo_pack.take();
            guard.demo_round_robin = [RoundRobinState::default(); 12];
            let trash = Self::take_retired_locked(&mut guard);
            (old, trash)
        };
        drop((old, trash));
    }

    /// Gracefully fades out all active demo voices (~2 ms) for click-free Stop/Skip transitions.
    pub fn fade_out_demo_voices(&self) {
        if let Ok(mut guard) = self.state.lock() {
            for voice in &mut guard.demo_voices {
                voice.fade_out();
            }
        }
    }

    /// Triggers a keystroke on the isolated demo voice pool.
    /// Bypasses `config.is_enabled` (mute) so demos always audition, while respecting
    /// `volume`, `release_enabled`, `release_volume`, `spatial_audio`, `spatial_width`,
    /// `pitch_variation`, `tone_balance`, and `reverb_mix`. Never mutates typing telemetry.
    pub fn trigger_demo_key(
        &self,
        group: KeyGroup,
        phase: KeyPhase,
        tier: VelocityTier,
        vk_code: u16,
        volume_multiplier: f64,
        config: &AppConfig,
    ) {
        if !config.volume.is_finite() || config.volume <= 0.001 {
            return;
        }
        if phase == KeyPhase::Release && !config.release_enabled {
            return;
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
        let pan = if config.spatial_audio && config.spatial_width.is_finite() {
            KeyGroup::pan_position(vk_code) * config.spatial_width.clamp(0.0, 1.0) as f32
        } else {
            0.0
        };

        let trash = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            let Some(pack) = guard.demo_pack.as_ref().map(Arc::clone) else {
                return;
            };
            let buffers = pack.buffers_for(group, phase);
            if buffers.is_empty() {
                return;
            }

            let buf_len = buffers.len();
            let roll = guard.next_u64();
            let rr_idx = MixerState::pick_round_robin_in(
                &mut guard.demo_round_robin,
                roll,
                group,
                phase,
                buf_len,
            );
            let buf = Arc::clone(&buffers[rr_idx]);
            let rate = guard.next_pitch_rate(tier, phase, config.pitch_variation);
            let voice_idx = MixerState::allocate_voice_index_in(&guard.demo_voices);
            guard.seq = guard.seq.wrapping_add(1);
            let seq = guard.seq;
            guard.demo_voices[voice_idx].start(buf, rate, pan, gain, seq);
            Self::take_retired_locked(&mut guard)
        };
        drop(trash);
    }

    /// Renders interleaved audio frames directly into `out`.
    /// Strictly zero heap allocations; bypasses DSP when idle and uses `try_lock`
    /// so the audio callback never blocks.
    pub fn render(&self, out: &mut [f32], channels: usize, sample_rate: u32) {
        if channels == 0 {
            return;
        }
        let Ok(mut guard) = self.state.try_lock() else {
            // Contended (a trigger/UI lock holder): decay the last rendered
            // frame across this buffer rather than cutting to silence.
            let mut held_l = f32::from_bits(self.last_out_l.load(Ordering::Relaxed));
            let mut held_r = f32::from_bits(self.last_out_r.load(Ordering::Relaxed));
            if !held_l.is_finite() {
                held_l = 0.0;
            }
            if !held_r.is_finite() {
                held_r = 0.0;
            }
            for frame in out.chunks_mut(channels) {
                held_l *= CONTENTION_DECAY;
                held_r *= CONTENTION_DECAY;
                if channels == 1 || frame.len() < 2 {
                    frame[0] = (held_l + held_r) * 0.5;
                } else {
                    frame[0] = held_l;
                    frame[1] = held_r;
                    for extra in &mut frame[2..] {
                        *extra = 0.0;
                    }
                }
            }
            self.last_out_l.store(held_l.to_bits(), Ordering::Relaxed);
            self.last_out_r.store(held_r.to_bits(), Ordering::Relaxed);
            return;
        };
        let state = &mut *guard;

        if state.is_idle() {
            state.lp_l = 0.0;
            state.lp_r = 0.0;
            self.last_out_l.store(0, Ordering::Relaxed);
            self.last_out_r.store(0, Ordering::Relaxed);
            out.fill(0.0);
            return;
        }

        state.reverb.configure_sample_rate(sample_rate);
        let sr = (sample_rate.max(1)) as f64;
        let alpha = 1.0 - (-2.0 * std::f32::consts::PI * TILT_CUTOFF_HZ / sr as f32).exp();
        let tone = state.tone_balance;
        let (low_gain, high_gain) = if tone < 0.0 {
            let amt = -tone;
            (1.0 + amt * 0.65, 1.0 - amt * 0.55)
        } else {
            (1.0 - tone * 0.55, 1.0 + tone * 0.65)
        };

        let reverb_mix = state.reverb_mix;
        let reverb_enabled = reverb_mix > 0.0001;
        if !reverb_enabled && state.reverb.tail_active {
            state.reverb.clear();
        }

        let mut lp_l = state.lp_l;
        let mut lp_r = state.lp_r;
        let mut last_frame = (0.0f32, 0.0f32);

        for frame in out.chunks_mut(channels) {
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            let state_ref = &mut *state;
            for voice in &mut state_ref.voices {
                if let Some((l, r)) = voice.next_sample(sr, &mut state_ref.retired_buffers) {
                    sum_l += l;
                    sum_r += r;
                }
            }
            for voice in &mut state_ref.demo_voices {
                if let Some((l, r)) = voice.next_sample(sr, &mut state_ref.retired_buffers) {
                    sum_l += l;
                    sum_r += r;
                }
            }
            if let Some((l, r)) = state_ref
                .preview_voice
                .next_sample(sr, &mut state_ref.retired_buffers)
            {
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
            let eq_l = lp_l * low_gain + (sum_l - lp_l) * high_gain;
            let eq_r = lp_r * low_gain + (sum_r - lp_r) * high_gain;

            let (mixed_l, mixed_r) = if reverb_enabled {
                let (wet_l, wet_r) = state.reverb.process_sample(eq_l, eq_r);
                let dry_scale = 1.0 - reverb_mix * 0.35;
                let wet_scale = reverb_mix * 1.15;
                (
                    eq_l * dry_scale + wet_l * wet_scale,
                    eq_r * dry_scale + wet_r * wet_scale,
                )
            } else {
                (eq_l, eq_r)
            };

            let out_l = mixed_l.tanh() * OUTPUT_CEILING;
            let out_r = mixed_r.tanh() * OUTPUT_CEILING;
            last_frame = (out_l, out_r);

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

        self.last_out_l
            .store(last_frame.0.to_bits(), Ordering::Relaxed);
        self.last_out_r
            .store(last_frame.1.to_bits(), Ordering::Relaxed);
        state.lp_l = if lp_l.is_finite() && lp_l.abs() >= 1e-7 {
            lp_l
        } else {
            0.0
        };
        state.lp_r = if lp_r.is_finite() && lp_r.abs() >= 1e-7 {
            lp_r
        } else {
            0.0
        };
    }

    pub fn active_voice_count(&self) -> usize {
        self.state
            .lock()
            .map(|g| g.active_voice_count())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        mixer.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Slam,
            vk::A,
            1.05,
            &cfg,
            false,
        );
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
        mixer.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Slam,
            vk::Q,
            1.05,
            &cfg,
            false,
        );
        let mut left_out = vec![0.0f32; 64];
        mixer.render(&mut left_out, 2, 48_000);
        assert!(
            left_out[0] > left_out[1],
            "left key should be louder on L channel"
        );

        // Flush, then right key (P -> pan +0.25).
        let mixer_r = Mixer::new();
        mixer_r.set_pack(make_single_pack("dc", make_dc_buffer(48_000, 256, 0.5)));
        mixer_r.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Slam,
            vk::P,
            1.05,
            &cfg,
            false,
        );
        let mut right_out = vec![0.0f32; 64];
        mixer_r.render(&mut right_out, 2, 48_000);
        assert!(
            right_out[1] > right_out[0],
            "right key should be louder on R channel"
        );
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
            m.trigger_key(
                KeyGroup::Alpha,
                KeyPhase::Press,
                VelocityTier::Slam,
                vk::G,
                1.05,
                &cfg,
                false,
            );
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
        mixer.set_pack(make_single_pack(
            "long",
            make_dc_buffer(48_000, 10_000, 0.1),
        ));
        let cfg = AppConfig {
            volume: 0.8,
            pitch_variation: false,
            ..AppConfig::default()
        };

        for _ in 0..24 {
            mixer.trigger_key(
                KeyGroup::Alpha,
                KeyPhase::Press,
                VelocityTier::Hard,
                vk::A,
                0.9,
                &cfg,
                false,
            );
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
        mixer.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Slam,
            vk::G,
            1.05,
            &cfg,
            false,
        );

        let mut out = vec![0.0f32; 600 * 2];
        mixer.render(&mut out, 2, 48_000);
        // 441 frames @ 44.1 kHz == 480 frames @ 48 kHz.
        let non_zero_frames = out
            .as_chunks::<2>()
            .0
            .iter()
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
        assert_eq!(
            mixer.active_voice_count(),
            0,
            "preview must not consume typing voices"
        );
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
            mixer.trigger_key(
                KeyGroup::Alpha,
                KeyPhase::Press,
                VelocityTier::Slam,
                vk::G,
                1.05,
                &cfg,
                false,
            );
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
    fn zero_voice_idle_bypass_zeroes_buffer_and_tracks_state() {
        let mixer = Mixer::new();
        assert!(mixer.is_idle());

        let mut out = vec![99.0f32; 128];
        mixer.render(&mut out, 2, 48_000);
        assert!(out.iter().all(|&s| s == 0.0));

        // Trigger a short 16-frame voice, verify !is_idle() until drained.
        mixer.set_pack(make_single_pack("short", make_dc_buffer(48_000, 16, 0.5)));
        let cfg = AppConfig {
            volume: 1.0,
            spatial_audio: false,
            pitch_variation: false,
            ..AppConfig::default()
        };
        mixer.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Hard,
            vk::G,
            1.0,
            &cfg,
            false,
        );
        assert!(!mixer.is_idle());

        let mut played = vec![0.0f32; 64 * 2];
        mixer.render(&mut played, 2, 48_000);
        assert!(played[0] > 0.1);
        assert!(
            mixer.is_idle(),
            "with reverb off, mixer returns idle once voice ends"
        );

        let mut dirty = vec![f32::NAN; 64];
        mixer.render(&mut dirty, 2, 48_000);
        assert!(dirty.iter().all(|&s| s == 0.0));
    }

    #[test]
    fn reverb_mix_clamping_rejects_invalid_and_bounds_range() {
        let mixer = Mixer::new();
        assert_eq!(mixer.reverb_mix(), 0.0);

        mixer.set_reverb_mix(-0.5);
        assert_eq!(mixer.reverb_mix(), 0.0);

        mixer.set_reverb_mix(0.9);
        assert!((mixer.reverb_mix() - 0.25).abs() < 1e-6);

        mixer.set_reverb_mix(0.14);
        assert!((mixer.reverb_mix() - 0.14).abs() < 1e-6);

        mixer.set_reverb_mix(f64::NAN);
        assert_eq!(mixer.reverb_mix(), 0.0);
    }

    #[test]
    fn reverb_produces_tail_energy_and_settles_back_to_idle() {
        let cfg = AppConfig {
            volume: 1.0,
            spatial_audio: false,
            pitch_variation: false,
            ..AppConfig::default()
        };
        let impulse = make_sine_buffer(48_000, 32, 1000.0, 0.8);

        // Dry reference has zero energy after the 32-frame impulse finishes.
        let dry_mixer = Mixer::new();
        dry_mixer.set_pack(make_single_pack("imp", Arc::clone(&impulse)));
        dry_mixer.set_reverb_mix(0.0);
        dry_mixer.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Slam,
            vk::G,
            1.0,
            &cfg,
            false,
        );
        let mut dry_head = vec![0.0f32; 256 * 2];
        dry_mixer.render(&mut dry_head, 2, 48_000);
        let mut dry_tail = vec![0.0f32; 2048 * 2];
        dry_mixer.render(&mut dry_tail, 2, 48_000);
        let dry_tail_energy: f32 = dry_tail.iter().map(|s| s * s).sum();
        assert_eq!(dry_tail_energy, 0.0);
        assert!(dry_mixer.is_idle());

        // Wet reverb carries audible tail energy after the dry burst ends, then settles to idle.
        let wet_mixer = Mixer::new();
        wet_mixer.set_pack(make_single_pack("imp", impulse));
        wet_mixer.set_reverb_mix(0.25);
        wet_mixer.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Slam,
            vk::G,
            1.0,
            &cfg,
            false,
        );
        let mut wet_head = vec![0.0f32; 256 * 2];
        wet_mixer.render(&mut wet_head, 2, 48_000);
        assert!(
            !wet_mixer.is_idle(),
            "reverb tail keeps mixer active after dry voice ends"
        );

        let mut wet_tail = vec![0.0f32; 2048 * 2];
        wet_mixer.render(&mut wet_tail, 2, 48_000);
        let wet_tail_energy: f32 = wet_tail.iter().map(|s| s * s).sum();
        assert!(
            wet_tail_energy > 1e-4,
            "expected audible reverb tail energy, got {wet_tail_energy}"
        );
        assert!(wet_tail.iter().all(|s| s.is_finite() && s.abs() < 1.0));

        // Render enough silent blocks for the small-room tail to settle below -100 dBFS.
        let mut drain = vec![0.0f32; 4096 * 2];
        for _ in 0..24 {
            wet_mixer.render(&mut drain, 2, 48_000);
        }
        assert!(
            wet_mixer.is_idle(),
            "reverb tail should settle cleanly to idle"
        );
    }

    #[test]
    fn telemetry_snapshot_tracks_triggers_test_stroke_and_explicit_records() {
        let mixer = Mixer::new();
        assert!(mixer.telemetry().is_none());

        mixer.set_pack(make_single_pack("t", make_dc_buffer(48_000, 32, 0.5)));
        let muted_cfg = AppConfig {
            is_enabled: false,
            volume: 0.8,
            pitch_variation: false,
            ..AppConfig::default()
        };

        // Test stroke bypasses mute and records telemetry.
        mixer.trigger_test_stroke(&muted_cfg);
        let snap1 = mixer.telemetry().expect("telemetry after test stroke");
        assert_eq!(snap1.seq, 1);
        assert_eq!(snap1.group, KeyGroup::Alpha);
        assert_eq!(snap1.phase, KeyPhase::Press);
        assert_eq!(snap1.tier, VelocityTier::Hard);
        assert_eq!(snap1.active_voices, 1);

        // Drain voice and confirm active_voices drops to 0.
        let mut out = vec![0.0f32; 64 * 2];
        mixer.render(&mut out, 2, 48_000);
        let snap_after_drain = mixer.telemetry().expect("telemetry remains available");
        assert_eq!(snap_after_drain.active_voices, 0);

        // Explicit record_telemetry preserves timestamp and advances seq.
        mixer.record_telemetry(
            KeyGroup::Space,
            KeyPhase::Release,
            VelocityTier::Slam,
            1.02,
            42.5,
        );
        let snap2 = mixer.telemetry().expect("telemetry after explicit record");
        assert!(snap2.seq > snap1.seq);
        assert_eq!(snap2.group, KeyGroup::Space);
        assert_eq!(snap2.phase, KeyPhase::Release);
        assert_eq!(snap2.tier, VelocityTier::Slam);
        assert!((snap2.velocity_multiplier - 1.02).abs() < 1e-6);
        assert!((snap2.timestamp_sec - 42.5).abs() < 1e-6);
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
        let pcm =
            PcmBuffer::load_wav(&wav_path).expect("should decode real holy-panda alpha_1.wav");
        assert_eq!(pcm.sample_rate, 44_100);
        assert!(pcm.frame_count() > 100);
        assert!(pcm
            .frames
            .iter()
            .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
    }

    #[test]
    fn trigger_key_with_time_stores_exact_timestamp_in_one_call() {
        let mixer = Mixer::new();
        mixer.set_pack(make_single_pack("ts", make_dc_buffer(48_000, 64, 0.4)));
        let cfg = AppConfig {
            volume: 0.9,
            pitch_variation: false,
            ..AppConfig::default()
        };

        mixer.trigger_key_with_time(
            KeyGroup::Space,
            KeyPhase::Press,
            VelocityTier::Hard,
            vk::SPACE,
            0.94,
            &cfg,
            false,
            123.456,
        );

        let snap = mixer
            .telemetry()
            .expect("telemetry recorded in single call");
        assert_eq!(snap.seq, 1);
        assert_eq!(snap.group, KeyGroup::Space);
        assert_eq!(snap.phase, KeyPhase::Press);
        assert_eq!(snap.tier, VelocityTier::Hard);
        assert_eq!(snap.active_voices, 1);
        assert!((snap.velocity_multiplier - 0.94).abs() < 1e-6);
        assert!((snap.timestamp_sec - 123.456).abs() < 1e-9);
    }

    #[test]
    fn stolen_voice_fades_out_instead_of_cutting() {
        let mut voice = Voice::default();
        let mut retired = Vec::with_capacity(4);
        voice.start(make_dc_buffer(48_000, 4096, 0.8), 1.0, 0.0, 1.0, 1);
        let (before_l, _) = voice
            .next_sample(48_000.0, &mut retired)
            .expect("first voice sample");
        assert!(before_l > 0.5);

        // Steal with a silent buffer: output must be the old voice decaying
        // smoothly to zero, not an instantaneous cut to silence.
        voice.start(make_dc_buffer(48_000, 4096, 0.0), 1.0, 0.0, 1.0, 2);
        let mut prev = before_l;
        let mut samples = 0usize;
        while let Some((l, _)) = voice.next_sample(48_000.0, &mut retired) {
            assert!(
                l <= prev + 1e-6,
                "fade must decay monotonically: {prev} -> {l}"
            );
            assert!(
                prev - l < 0.05,
                "fade step too abrupt (click): {prev} -> {l}"
            );
            prev = l;
            samples += 1;
            if samples > (STEAL_FADE_SAMPLES as usize) + 8 {
                break;
            }
        }
        assert!(prev.abs() < 0.02, "fade should reach ~silence, got {prev}");
    }

    #[test]
    fn render_retires_sole_arc_without_dropping_until_drained() {
        let mixer = Mixer::new();
        let buf = make_dc_buffer(48_000, 32, 0.25);
        let weak = Arc::downgrade(&buf);
        mixer.trigger_preview(buf, 0.8);
        let mut out = vec![0.0f32; 256 * 2];
        mixer.render(&mut out, 2, 48_000);
        assert!(mixer.is_idle());
        assert!(
            weak.upgrade().is_some(),
            "audio render must not drop last Arc<PcmBuffer>"
        );
        {
            let guard = mixer.state.lock().unwrap();
            assert_eq!(guard.retired_buffers.len(), 1);
        }
        mixer.drain_retired();
        assert!(weak.upgrade().is_none());
        let guard = mixer.state.lock().unwrap();
        assert_eq!(guard.retired_buffers.capacity(), RETIRED_BUFFER_CAPACITY);
    }

    #[test]
    fn render_parks_buffer_when_retired_capacity_full_and_stays_idle() {
        let mixer = Mixer::new();
        let buf = make_dc_buffer(48_000, 16, 0.3);
        let weak = Arc::downgrade(&buf);
        {
            let mut guard = mixer.state.lock().unwrap();
            let filler = make_dc_buffer(48_000, 4, 0.0);
            for _ in 0..RETIRED_BUFFER_CAPACITY {
                guard.retired_buffers.push(Arc::clone(&filler));
            }
            guard.preview_voice.start(buf, 1.0, 0.0, 0.8, 99);
        }
        let mut out = vec![0.0f32; 128 * 2];
        mixer.render(&mut out, 2, 48_000);
        assert!(mixer.is_idle());
        assert!(weak.upgrade().is_some());
        {
            let guard = mixer.state.lock().unwrap();
            assert_eq!(guard.retired_buffers.capacity(), RETIRED_BUFFER_CAPACITY);
        }
        mixer.drain_retired();
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn contended_render_decays_last_frame_instead_of_silence_cut() {
        let mixer = Mixer::new();
        mixer.set_pack(make_single_pack("dc", make_dc_buffer(48_000, 4096, 0.8)));
        let cfg = AppConfig {
            volume: 0.9,
            pitch_variation: false,
            ..AppConfig::default()
        };
        mixer.trigger_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Hard,
            vk::A,
            1.0,
            &cfg,
            false,
        );
        let mut out = [0.0f32; 64];
        mixer.render(&mut out, 2, 48_000);
        assert!(
            out[62].abs() > 0.1,
            "expected audible DC render, got {}",
            out[62]
        );

        // Hold the mixer lock (as a trigger/UI thread would) and render:
        // output decays from the last frame instead of cutting to zero.
        let _held = mixer.state.lock().expect("lock mixer state");
        let mut contended = [0.0f32; 64];
        mixer.render(&mut contended, 2, 48_000);
        assert!(contended[0].abs() > 0.05, "contention cut to silence");
        assert!(
            contended[62].abs() < contended[0].abs(),
            "held frame must decay: {} -> {}",
            contended[0],
            contended[62]
        );
        assert!(contended.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn demo_voices_are_isolated_respect_release_and_fade_cleanly() {
        let mixer = Mixer::new();
        let typing_pack = make_single_pack("typing", make_dc_buffer(48_000, 1024, 0.4));
        let demo_pack = make_single_pack("demo", make_dc_buffer(48_000, 1024, 0.8));
        mixer.set_pack(Arc::clone(&typing_pack));
        mixer.set_demo_pack(Arc::clone(&demo_pack));

        let cfg = AppConfig {
            is_enabled: false, // demo must bypass mute
            volume: 0.85,
            release_enabled: false, // demo must still respect release_enabled
            spatial_audio: true,
            spatial_width: 1.0,
            pitch_variation: false,
            ..AppConfig::default()
        };

        // Release stays silent when release_enabled is false.
        mixer.trigger_demo_key(
            KeyGroup::Alpha,
            KeyPhase::Release,
            VelocityTier::Medium,
            vk::A,
            0.8,
            &cfg,
        );
        let mut out = [0.0f32; 128];
        mixer.render(&mut out, 2, 48_000);
        assert!(out.iter().all(|s| s.abs() < 1e-6));

        // Press bypasses mute, pans left for 'A', and keeps typing voices/telemetry untouched.
        mixer.trigger_demo_key(
            KeyGroup::Alpha,
            KeyPhase::Press,
            VelocityTier::Hard,
            vk::A,
            1.0,
            &cfg,
        );
        assert_eq!(mixer.active_voice_count(), 0);
        assert!(mixer.telemetry().is_none());
        mixer.render(&mut out, 2, 48_000);
        assert!(out[0].abs() > out[1].abs(), "expected left pan for vk::A");

        // Fading out settles back to idle cleanly.
        mixer.fade_out_demo_voices();
        let mut tail = [0.0f32; 512];
        mixer.render(&mut tail, 2, 48_000);
        assert!(tail[510].abs() < 1e-5);
        assert!(mixer.state.lock().unwrap().is_idle());

        // Clearing demo pack frees its Arc without dropping active_pack.
        let weak_demo = Arc::downgrade(&demo_pack);
        drop(demo_pack);
        mixer.clear_demo_pack();
        assert!(weak_demo.upgrade().is_none());
        assert_eq!(mixer.active_pack_id().as_deref(), Some("typing"));
    }

    #[test]
    fn demo_voice_stealing_caps_at_demo_voice_count() {
        let mixer = Mixer::new();
        mixer.set_demo_pack(make_single_pack("demo", make_dc_buffer(48_000, 4096, 0.2)));
        let cfg = AppConfig {
            volume: 0.7,
            pitch_variation: false,
            ..AppConfig::default()
        };
        for _ in 0..(DEMO_VOICE_COUNT * 2) {
            mixer.trigger_demo_key(
                KeyGroup::Alpha,
                KeyPhase::Press,
                VelocityTier::Medium,
                vk::G,
                0.7,
                &cfg,
            );
        }
        let guard = mixer.state.lock().unwrap();
        let active = guard.demo_voices.iter().filter(|v| v.active).count();
        assert_eq!(active, DEMO_VOICE_COUNT);
    }

    #[test]
    fn loaded_pack_with_cancel_aborts_immediately() {
        let packs = crate::pack::load_all_packs();
        let first = packs.first().expect("at least one real pack");
        assert!(LoadedPack::from_pack_with_cancel(first, || true).is_none());
    }
}
