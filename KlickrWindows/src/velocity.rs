use serde::{Deserialize, Serialize};

use crate::keygroup::KeyGroup;

/// 4-tier mechanical keystroke velocity model matching macOS Klickr.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VelocityTier {
    Soft,
    Medium,
    Hard,
    Slam,
}

impl VelocityTier {
    pub const ALL: [VelocityTier; 4] = [
        VelocityTier::Soft,
        VelocityTier::Medium,
        VelocityTier::Hard,
        VelocityTier::Slam,
    ];

    /// 1-based step index (`1..=4`) matching the 4-bar velocity meter.
    pub fn index(self) -> usize {
        match self {
            VelocityTier::Soft => 1,
            VelocityTier::Medium => 2,
            VelocityTier::Hard => 3,
            VelocityTier::Slam => 4,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            VelocityTier::Soft => "Soft",
            VelocityTier::Medium => "Medium",
            VelocityTier::Hard => "Hard",
            VelocityTier::Slam => "Slam",
        }
    }

    /// Accent multiplier applied cleanly inside the mixer (no 0.1 floor).
    pub fn accent(self) -> f32 {
        match self {
            VelocityTier::Soft => 0.78,
            VelocityTier::Medium => 0.88,
            VelocityTier::Hard => 0.94,
            VelocityTier::Slam => 1.00,
        }
    }
}

/// Velocity estimation mode for Windows.
///
/// Note: Windows laptops rarely expose an ~800 Hz chassis accelerometer to
/// user-space apps (unlike Apple Silicon MacBooks via `AppleSPUHIDDevice`), so
/// `Cadence` (EWMA adaptive typing speed + key-mass weighting) is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VelocityMode {
    #[default]
    Cadence,
    Fixed,
}

impl VelocityMode {
    pub fn display_name(self) -> &'static str {
        match self {
            VelocityMode::Cadence => "Adaptive Cadence",
            VelocityMode::Fixed => "Fixed Medium",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VelocityResult {
    pub tier: VelocityTier,
    /// Dynamic gain multiplier (roughly `0.42..=1.08`), normalized against `1.05` in the DSP mixer.
    pub volume_multiplier: f64,
}

/// Stateful EWMA adaptive cadence velocity classifier with boot-gap first-press protection.
#[derive(Debug)]
pub struct VelocityClassifier {
    last_keystroke_sec: Option<f64>,
    ewma_interval_sec: f64,
    rng_state: u64,
}

impl Default for VelocityClassifier {
    fn default() -> Self {
        Self::new(0x9E37_79B9_7F4A_7C15)
    }
}

impl VelocityClassifier {
    pub fn new(seed: u64) -> Self {
        let seeded = seed.wrapping_add(0x6A09_E667_F3BC_C909);
        Self {
            last_keystroke_sec: None,
            ewma_interval_sec: 0.18,
            rng_state: if seeded == 0 {
                0xD1B5_4A32_D192_ED03
            } else {
                seeded
            },
        }
    }

    pub fn reset(&mut self) {
        self.last_keystroke_sec = None;
        self.ewma_interval_sec = 0.18;
    }

    pub fn ewma_interval(&self) -> f64 {
        self.ewma_interval_sec
    }

    /// Classifies a keystroke at monotonic timestamp `timestamp_sec`.
    pub fn classify(
        &mut self,
        timestamp_sec: f64,
        key_group: KeyGroup,
        mode: VelocityMode,
        sensitivity: f64,
    ) -> VelocityResult {
        let jitter = self.next_jitter();
        self.classify_with_jitter(timestamp_sec, key_group, mode, sensitivity, jitter)
    }

    /// Deterministic classification helper with explicit `jitter` (clamped to `-0.06..=0.06`).
    pub fn classify_with_jitter(
        &mut self,
        timestamp_sec: f64,
        key_group: KeyGroup,
        mode: VelocityMode,
        sensitivity: f64,
        jitter: f64,
    ) -> VelocityResult {
        let interval = self.record_keystroke_and_ewma(timestamp_sec);

        match mode {
            VelocityMode::Fixed => VelocityResult {
                tier: VelocityTier::Medium,
                volume_multiplier: 0.72,
            },
            VelocityMode::Cadence => {
                let clamped_sens = if sensitivity.is_finite() {
                    sensitivity.clamp(0.4, 2.0)
                } else {
                    1.0
                };
                let clamped_jitter = if jitter.is_finite() {
                    jitter.clamp(-0.06, 0.06)
                } else {
                    0.0
                };

                // Map typing speed: slow ~0.35s -> 0.62, normal ~0.18s -> 0.88, fast ~0.07s -> 1.18.
                let speed_ratio = clamp01((0.35 - interval) / 0.28);
                let cadence_energy = 0.62 + (speed_ratio * 0.56);

                let key_mass_bias = match key_group {
                    KeyGroup::Space | KeyGroup::Enter => 0.18,
                    KeyGroup::Backspace => 0.08,
                    KeyGroup::Alpha | KeyGroup::Navigation => 0.0,
                    KeyGroup::Modifier => -0.14,
                };

                let sensitivity_scale = 0.5 + (0.5 * clamped_sens);
                let score = (cadence_energy + key_mass_bias + clamped_jitter) * sensitivity_scale;

                let (tier, multiplier) = if score < 0.72 {
                    let progress = clamp01(score / 0.72);
                    (VelocityTier::Soft, 0.42 + progress * 0.14)
                } else if score < 0.98 {
                    let progress = clamp01((score - 0.72) / 0.26);
                    (VelocityTier::Medium, 0.64 + progress * 0.16)
                } else if score < 1.18 {
                    let progress = clamp01((score - 0.98) / 0.20);
                    (VelocityTier::Hard, 0.85 + progress * 0.13)
                } else {
                    let progress = clamp01((score - 1.18) / 0.25);
                    (VelocityTier::Slam, 0.99 + progress * 0.09)
                };

                VelocityResult {
                    tier,
                    volume_multiplier: multiplier,
                }
            }
        }
    }

    fn record_keystroke_and_ewma(&mut self, timestamp_sec: f64) -> f64 {
        let Some(prev) = self.last_keystroke_sec else {
            // First press after boot/reset guards against huge uptime deltas.
            self.last_keystroke_sec = Some(timestamp_sec);
            self.ewma_interval_sec = 0.18;
            return self.ewma_interval_sec;
        };

        let delta = timestamp_sec - prev;
        self.last_keystroke_sec = Some(timestamp_sec);

        if !delta.is_finite() || delta > 1.0 || delta < 0.0 {
            // Returning after an idle pause (or clock jump / NaN) resets gently.
            self.ewma_interval_sec = 0.20;
        } else if delta > 0.01 {
            self.ewma_interval_sec = (0.70 * self.ewma_interval_sec) + (0.30 * delta);
        }
        self.ewma_interval_sec
    }

    fn next_jitter(&mut self) -> f64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        let unit = (x as f64) / (u64::MAX as f64); // 0.0..=1.0
        (unit * 0.12) - 0.06
    }
}

/// Computes final playback gain with a clean linear 0% mute (no 0.1 floor).
pub fn compute_gain(
    master_volume: f64,
    tier: VelocityTier,
    volume_multiplier: f64,
    release_volume: f64,
    is_release: bool,
) -> f32 {
    if !master_volume.is_finite() || master_volume <= 0.001 {
        return 0.0;
    }
    let release_scale = if is_release {
        if !release_volume.is_finite() || release_volume <= 0.001 {
            return 0.0;
        }
        release_volume.clamp(0.0, 1.0) as f32
    } else {
        1.0
    };
    let base = master_volume.clamp(0.0, 1.0) as f32;
    let vel_scale = if volume_multiplier.is_finite() {
        (volume_multiplier.clamp(0.0, 1.08) as f32) / 1.05
    } else {
        0.0
    };
    (base * tier.accent() * vel_scale * release_scale).clamp(0.0, 1.0)
}

fn clamp01(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    value.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_mode_always_returns_medium_constant() {
        let mut clf = VelocityClassifier::new(42);
        let r = clf.classify_with_jitter(10.0, KeyGroup::Space, VelocityMode::Fixed, 2.0, 0.06);
        assert_eq!(r.tier, VelocityTier::Medium);
        assert!((r.volume_multiplier - 0.72).abs() < 1e-6);
    }

    #[test]
    fn boot_gap_first_press_starts_at_baseline_and_fast_burst_climbs() {
        let mut clf = VelocityClassifier::new(1);
        let first =
            clf.classify_with_jitter(99_999.0, KeyGroup::Alpha, VelocityMode::Cadence, 1.0, 0.0);
        assert!((clf.ewma_interval() - 0.18).abs() < 1e-6);
        assert_eq!(first.tier, VelocityTier::Medium);

        // Simulate rapid burst at ~65ms intervals.
        let mut t = 99_999.0;
        let mut last = first;
        for _ in 0..12 {
            t += 0.065;
            last = clf.classify_with_jitter(t, KeyGroup::Alpha, VelocityMode::Cadence, 1.0, 0.0);
        }
        assert!(last.tier == VelocityTier::Hard || last.tier == VelocityTier::Slam);
        assert!(last.volume_multiplier > first.volume_multiplier);

        // Long pause gently resets EWMA to 0.20 instead of sticking fast.
        let after_pause =
            clf.classify_with_jitter(t + 10.0, KeyGroup::Alpha, VelocityMode::Cadence, 1.0, 0.0);
        assert!((clf.ewma_interval() - 0.20).abs() < 1e-6);
        assert_eq!(after_pause.tier, VelocityTier::Medium);
    }

    #[test]
    fn key_mass_and_sensitivity_scale_velocity_honestly() {
        let mut space_clf = VelocityClassifier::new(1);
        let mut mod_clf = VelocityClassifier::new(1);

        let space =
            space_clf.classify_with_jitter(1.0, KeyGroup::Space, VelocityMode::Cadence, 1.0, 0.0);
        let modifier =
            mod_clf.classify_with_jitter(1.0, KeyGroup::Modifier, VelocityMode::Cadence, 1.0, 0.0);
        assert!(space.volume_multiplier > modifier.volume_multiplier);

        let mut low_sens = VelocityClassifier::new(1);
        let mut high_sens = VelocityClassifier::new(1);
        let low =
            low_sens.classify_with_jitter(1.0, KeyGroup::Alpha, VelocityMode::Cadence, 0.1, 0.0);
        let high =
            high_sens.classify_with_jitter(1.0, KeyGroup::Alpha, VelocityMode::Cadence, 9.0, 0.0);
        assert!(high.volume_multiplier > low.volume_multiplier);
    }

    #[test]
    fn compute_gain_allows_true_zero_mute() {
        assert_eq!(compute_gain(0.0, VelocityTier::Slam, 1.05, 1.0, false), 0.0);
        assert_eq!(
            compute_gain(0.0005, VelocityTier::Slam, 1.05, 1.0, false),
            0.0
        );
        assert_eq!(compute_gain(0.8, VelocityTier::Medium, 0.8, 0.0, true), 0.0);
        assert!(compute_gain(0.05, VelocityTier::Soft, 0.42, 1.0, false) < 0.05);
        assert!(compute_gain(1.0, VelocityTier::Slam, 1.05, 1.0, false) > 0.99);
    }

    #[test]
    fn nan_timestamp_resets_ewma_instead_of_freezing() {
        let mut clf = VelocityClassifier::new(7);
        let _ = clf.classify_with_jitter(1.0, KeyGroup::Alpha, VelocityMode::Cadence, 1.0, 0.0);
        let _ = clf.classify_with_jitter(1.06, KeyGroup::Alpha, VelocityMode::Cadence, 1.0, 0.0);
        assert!(clf.ewma_interval() < 0.18);
        let _ =
            clf.classify_with_jitter(f64::NAN, KeyGroup::Alpha, VelocityMode::Cadence, 1.0, 0.0);
        assert!((clf.ewma_interval() - 0.20).abs() < 1e-6);
    }

    #[test]
    fn velocity_tier_indices_and_all_order_match() {
        assert_eq!(VelocityTier::ALL.len(), 4);
        assert_eq!(VelocityTier::Soft.index(), 1);
        assert_eq!(VelocityTier::Medium.index(), 2);
        assert_eq!(VelocityTier::Hard.index(), 3);
        assert_eq!(VelocityTier::Slam.index(), 4);
    }
}
