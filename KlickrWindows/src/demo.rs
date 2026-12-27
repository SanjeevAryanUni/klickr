//! Pure, deterministic text-to-keystroke demo scheduler for auditioning sound packs.
//!
//! Converts a user-supplied phrase (e.g. `"hello"`) into a flat, timestamp-sorted
//! sequence of press/release events with realistic inter-key cadence, rollover overlap,
//! and velocity variation so users can audition one pack or compare all packs honestly.

use crate::keygroup::{vk, KeyGroup, KeyPhase};
use crate::velocity::{VelocityClassifier, VelocityMode, VelocityTier};

/// Hard cap on demo phrase length so pack tours always stay brisk and bounded.
pub const MAX_DEMO_CHARS: usize = 96;

/// Built-in quick phrases offered in the Typing Demo Studio.
pub const DEMO_PRESETS: &[(&str, &str)] = &[
    ("hello", "hello"),
    ("quick fox", "the quick brown fox"),
    ("click clack", "click, clack!"),
    ("klickr", "klickr 2.4"),
];

/// A single scheduled press or release event in a demo phrase.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DemoEvent {
    pub offset_ms: u64,
    pub char_index: usize,
    pub vk_code: u16,
    pub group: KeyGroup,
    pub phase: KeyPhase,
    pub tier: VelocityTier,
    pub velocity_multiplier: f64,
}

/// Normalizes a raw phrase (collapsing `\r\n` to `\n` and capping at `MAX_DEMO_CHARS` chars).
pub fn normalize_phrase(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    let mut count = 0usize;
    while let Some(ch) = chars.next() {
        if count >= MAX_DEMO_CHARS {
            break;
        }
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
            count += 1;
        } else {
            out.push(ch);
            count += 1;
        }
    }
    out
}

/// Maps a single display character to its physical `(KeyGroup, vk_code)` without
/// synthesizing fake Shift modifier events (avoiding accidental double-tap audio on
/// packs whose modifier samples fall back to alpha keys).
pub fn char_to_demo_key(ch: char) -> (KeyGroup, u16) {
    let vk_code = match ch {
        'a'..='z' => vk::A + (ch as u8 - b'a') as u16,
        'A'..='Z' => vk::A + (ch as u8 - b'A') as u16,
        '0'..='9' => vk::KEY_0 + (ch as u8 - b'0') as u16,
        ' ' => vk::SPACE,
        '\n' | '\r' => vk::RETURN,
        '\t' => vk::TAB,
        '\x08' => vk::BACK,
        ';' | ':' => vk::OEM_1,
        '=' | '+' => vk::OEM_PLUS,
        ',' | '<' => vk::OEM_COMMA,
        '-' | '_' => vk::OEM_MINUS,
        '.' | '>' => vk::OEM_PERIOD,
        '/' | '?' => vk::OEM_2,
        '`' | '~' => vk::OEM_3,
        '[' | '{' => vk::OEM_4,
        '\\' | '|' => vk::OEM_5,
        ']' | '}' => vk::OEM_6,
        '\'' | '"' => vk::OEM_7,
        '!' => vk::KEY_1,
        '@' => vk::KEY_2,
        '#' => vk::KEY_3,
        '$' => vk::KEY_4,
        '%' => vk::KEY_5,
        '^' => vk::KEY_6,
        '&' => vk::KEY_7,
        '*' => vk::KEY_8,
        '(' => vk::KEY_9,
        ')' => vk::KEY_0,
        _ => vk::G,
    };
    (KeyGroup::from_vk(vk_code), vk_code)
}

/// Returns a display label for a character inside the UI keycap tape.
pub fn demo_keycap_label(ch: char) -> String {
    match ch {
        ' ' => "␣".to_string(),
        '\n' => "↵".to_string(),
        '\t' => "⇥".to_string(),
        '\x08' => "⌫".to_string(),
        other => other.to_string(),
    }
}

/// Produces a deterministic, `offset_ms`-sorted press/release timeline for `phrase`.
///
/// Key presses can overlap the preceding key's release slightly to emulate natural
/// typing rollover, and releases reuse the matching press velocity.
pub fn schedule_phrase(
    phrase: &str,
    velocity_mode: VelocityMode,
    sensitivity: f64,
    seed: u64,
) -> Vec<DemoEvent> {
    let normalized = normalize_phrase(phrase);
    if normalized.is_empty() {
        return Vec::new();
    }

    let mut rng = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut next_unit = || -> f64 {
        let mut x = rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        if x == 0 {
            x = 0xD1B5_4A32_D192_ED03;
        }
        rng = x;
        (x as f64) / (u64::MAX as f64)
    };

    let mut classifier = VelocityClassifier::new(seed);
    let mut events = Vec::with_capacity(normalized.chars().count() * 2);
    let mut cursor_ms: u64 = 0;

    for (char_index, ch) in normalized.chars().enumerate() {
        let (group, vk_code) = char_to_demo_key(ch);
        let press_ms = cursor_ms;
        let jitter = (next_unit() - 0.5) * 0.12;
        let vel = classifier.classify_with_jitter(
            press_ms as f64 / 1000.0,
            group,
            velocity_mode,
            sensitivity,
            jitter,
        );

        let hold_ms = match group {
            KeyGroup::Space | KeyGroup::Enter => 72 + (next_unit() * 26.0) as u64,
            _ => 56 + (next_unit() * 34.0) as u64,
        };
        let release_ms = press_ms + hold_ms;

        events.push(DemoEvent {
            offset_ms: press_ms,
            char_index,
            vk_code,
            group,
            phase: KeyPhase::Press,
            tier: vel.tier,
            velocity_multiplier: vel.volume_multiplier,
        });
        events.push(DemoEvent {
            offset_ms: release_ms,
            char_index,
            vk_code,
            group,
            phase: KeyPhase::Release,
            tier: vel.tier,
            velocity_multiplier: vel.volume_multiplier,
        });

        // Advance to next press; slight overlap with hold_ms creates realistic rollover.
        let step_ms = match ch {
            '\n' => 270 + (next_unit() * 55.0) as u64,
            '.' | '!' | '?' => 225 + (next_unit() * 45.0) as u64,
            ',' | ';' | ':' => 185 + (next_unit() * 35.0) as u64,
            ' ' => 155 + (next_unit() * 35.0) as u64,
            _ => {
                // Fast bursts of letters sit around 92-130ms, slightly overlapping 56-90ms holds.
                78 + (next_unit() * 48.0) as u64
            }
        };
        cursor_ms = cursor_ms.saturating_add(step_ms);
    }

    events.sort_by_key(|ev| {
        (
            ev.offset_ms,
            if ev.phase == KeyPhase::Release { 0 } else { 1 },
            ev.char_index,
        )
    });
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_to_demo_key_maps_core_keys_and_punctuation() {
        assert_eq!(char_to_demo_key('h'), (KeyGroup::Alpha, vk::H));
        assert_eq!(char_to_demo_key('H'), (KeyGroup::Alpha, vk::H));
        assert_eq!(char_to_demo_key('5'), (KeyGroup::Alpha, vk::KEY_5));
        assert_eq!(char_to_demo_key(' '), (KeyGroup::Space, vk::SPACE));
        assert_eq!(char_to_demo_key('\n'), (KeyGroup::Enter, vk::RETURN));
        assert_eq!(char_to_demo_key('\t'), (KeyGroup::Navigation, vk::TAB));
        assert_eq!(char_to_demo_key('\x08'), (KeyGroup::Backspace, vk::BACK));
        assert_eq!(char_to_demo_key('!'), (KeyGroup::Alpha, vk::KEY_1));
        assert_eq!(char_to_demo_key('?'), (KeyGroup::Alpha, vk::OEM_2));
        assert_eq!(char_to_demo_key('é'), (KeyGroup::Alpha, vk::G));

        // Left vs right keys keep stereo pan separation.
        assert!(KeyGroup::pan_position(char_to_demo_key('a').1) < 0.0);
        assert!(KeyGroup::pan_position(char_to_demo_key('l').1) > 0.0);
    }

    #[test]
    fn normalize_collapses_crlf_and_caps_length() {
        assert_eq!(normalize_phrase("a\r\nb\rc"), "a\nb\nc");
        let long = "x".repeat(MAX_DEMO_CHARS + 40);
        assert_eq!(normalize_phrase(&long).chars().count(), MAX_DEMO_CHARS);
    }

    #[test]
    fn schedule_phrase_is_sorted_deterministic_and_reuses_press_velocity() {
        let a = schedule_phrase("hello", VelocityMode::Cadence, 1.0, 42);
        let b = schedule_phrase("hello", VelocityMode::Cadence, 1.0, 42);
        assert_eq!(a, b);
        assert_eq!(a.len(), 10);

        for pair in a.windows(2) {
            assert!(pair[0].offset_ms <= pair[1].offset_ms);
        }
        for i in 0..5 {
            let press = a
                .iter()
                .find(|e| e.char_index == i && e.phase == KeyPhase::Press)
                .expect("press event");
            let release = a
                .iter()
                .find(|e| e.char_index == i && e.phase == KeyPhase::Release)
                .expect("release event");
            assert!(release.offset_ms > press.offset_ms);
            assert_eq!(press.tier, release.tier);
            assert_eq!(press.velocity_multiplier, release.velocity_multiplier);
        }

        // Empty phrase emits nothing.
        assert!(schedule_phrase("", VelocityMode::Fixed, 1.0, 1).is_empty());
    }

    #[test]
    fn fixed_mode_keeps_constant_medium_velocity() {
        let events = schedule_phrase("hello world!", VelocityMode::Fixed, 1.6, 7);
        for ev in events {
            assert_eq!(ev.tier, VelocityTier::Medium);
            assert!((ev.velocity_multiplier - 0.72).abs() < 1e-6);
        }
    }

    #[test]
    fn cadence_phrase_exhibits_rollover_and_punctuation_pause() {
        let events = schedule_phrase("hi. ok", VelocityMode::Cadence, 1.0, 19);
        let press_of = |idx| {
            events
                .iter()
                .find(|e| e.char_index == idx && e.phase == KeyPhase::Press)
                .unwrap()
                .offset_ms
        };
        let period_gap = press_of(3) - press_of(2);
        let letter_gap = press_of(1) - press_of(0);
        assert!(
            period_gap > letter_gap + 60,
            "period_gap={period_gap} should exceed letter_gap={letter_gap} by breath pause"
        );
    }
}
