use std::collections::HashSet;

use serde::{Deserialize, Serialize};

/// Keystroke phase: press (downstroke) or release (upstroke).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyPhase {
    Press,
    Release,
}

impl KeyPhase {
    pub fn display_name(self) -> &'static str {
        match self {
            KeyPhase::Press => "Press",
            KeyPhase::Release => "Release",
        }
    }
}

/// Logical key acoustic group matching Klickr's Schema v2 sound pack manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyGroup {
    Alpha,
    Modifier,
    Space,
    Enter,
    Backspace,
    Navigation,
}

impl KeyGroup {
    pub const ALL: [KeyGroup; 6] = [
        KeyGroup::Alpha,
        KeyGroup::Modifier,
        KeyGroup::Space,
        KeyGroup::Enter,
        KeyGroup::Backspace,
        KeyGroup::Navigation,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            KeyGroup::Alpha => "alpha",
            KeyGroup::Modifier => "modifier",
            KeyGroup::Space => "space",
            KeyGroup::Enter => "enter",
            KeyGroup::Backspace => "backspace",
            KeyGroup::Navigation => "navigation",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            KeyGroup::Alpha => "Alpha",
            KeyGroup::Modifier => "Modifier",
            KeyGroup::Space => "Space",
            KeyGroup::Enter => "Enter",
            KeyGroup::Backspace => "Backspace",
            KeyGroup::Navigation => "Navigation",
        }
    }

    /// Maps a Windows Virtual-Key code (`VK_*`) to its acoustic `KeyGroup`.
    pub fn from_vk(vk_code: u16) -> KeyGroup {
        match vk_code {
            vk::SPACE => KeyGroup::Space,

            vk::RETURN => KeyGroup::Enter,

            vk::BACK | vk::DELETE => KeyGroup::Backspace,

            vk::SHIFT
            | vk::CONTROL
            | vk::MENU
            | vk::LSHIFT
            | vk::RSHIFT
            | vk::LCONTROL
            | vk::RCONTROL
            | vk::LMENU
            | vk::RMENU
            | vk::LWIN
            | vk::RWIN
            | vk::CAPITAL
            | vk::APPS => KeyGroup::Modifier,

            vk::TAB
            | vk::ESCAPE
            | vk::PRIOR
            | vk::NEXT
            | vk::END
            | vk::HOME
            | vk::LEFT
            | vk::UP
            | vk::RIGHT
            | vk::DOWN
            | vk::INSERT => KeyGroup::Navigation,

            _ => KeyGroup::Alpha,
        }
    }

    /// Ergonomic QWERTY horizontal stereo pan position in `-0.35..=0.35`.
    /// Left-hand keys pan negative, center keys (G/H/Space/B/Y/6/F6) sit at 0.0,
    /// and right-hand keys (including Enter and Backspace) pan positive.
    pub fn pan_position(vk_code: u16) -> f32 {
        match vk_code {
            // Center column
            vk::SPACE | vk::G | vk::H | vk::B | vk::Y | vk::KEY_6 | vk::F6 => 0.0,

            // Number row (left -> right)
            vk::OEM_3 => -0.35, // ` ~
            vk::KEY_1 => -0.32,
            vk::KEY_2 => -0.26,
            vk::KEY_3 => -0.19,
            vk::KEY_4 => -0.13,
            vk::KEY_5 => -0.06,
            vk::KEY_7 => 0.06,
            vk::KEY_8 => 0.13,
            vk::KEY_9 => 0.19,
            vk::KEY_0 => 0.25,
            vk::OEM_MINUS => 0.30,
            vk::OEM_PLUS => 0.33,
            vk::BACK => 0.35,

            // QWERTY row (left -> right)
            vk::TAB => -0.35,
            vk::Q => -0.29,
            vk::W => -0.23,
            vk::E => -0.17,
            vk::R => -0.11,
            vk::T => -0.05,
            vk::U => 0.06,
            vk::I => 0.13,
            vk::O => 0.19,
            vk::P => 0.25,
            vk::OEM_4 => 0.30, // [ {
            vk::OEM_6 => 0.33, // ] }
            vk::OEM_5 => 0.35, // \ |

            // Home row (left -> right)
            vk::CAPITAL => -0.35,
            vk::A => -0.29,
            vk::S => -0.22,
            vk::D => -0.15,
            vk::F => -0.08,
            vk::J => 0.08,
            vk::K => 0.15,
            vk::L => 0.22,
            vk::OEM_1 => 0.28, // ; :
            vk::OEM_7 => 0.32, // ' "
            vk::RETURN => 0.35,

            // Bottom letter row (left -> right)
            vk::LSHIFT => -0.35,
            vk::Z => -0.25,
            vk::X => -0.18,
            vk::C => -0.11,
            vk::V => -0.05,
            vk::N => 0.06,
            vk::M => 0.13,
            vk::OEM_COMMA => 0.19,
            vk::OEM_PERIOD => 0.25,
            vk::OEM_2 => 0.30, // / ?
            vk::RSHIFT => 0.35,

            // Bottom modifier row
            vk::LCONTROL => -0.32,
            vk::LWIN => -0.25,
            vk::LMENU => -0.17,
            vk::RMENU => 0.17,
            vk::RWIN => 0.25,
            vk::APPS => 0.28,
            vk::RCONTROL => 0.32,

            // Escape & function row
            vk::ESCAPE => -0.35,
            vk::F1 => -0.30,
            vk::F2 => -0.24,
            vk::F3 => -0.18,
            vk::F4 => -0.12,
            vk::F5 => -0.06,
            vk::F7 => 0.06,
            vk::F8 => 0.12,
            vk::F9 => 0.18,
            vk::F10 => 0.24,
            vk::F11 => 0.30,
            vk::F12 => 0.34,

            // Navigation & arrow cluster
            vk::LEFT => 0.24,
            vk::INSERT => 0.28,
            vk::HOME => 0.28,
            vk::DELETE => 0.28,
            vk::DOWN => 0.29,
            vk::UP => 0.29,
            vk::END => 0.30,
            vk::PRIOR => 0.33, // Page Up
            vk::NEXT => 0.34,  // Page Down
            vk::RIGHT => 0.34,
            vk::OEM_102 => -0.33, // ISO <>| key next to Left Shift

            // Numpad
            vk::NUMPAD0..=vk::DIVIDE | vk::NUMLOCK => 0.32,

            _ => 0.0,
        }
    }
}

/// Windows Virtual-Key (`VK_*`) constants defined in pure Rust for cross-platform testing.
pub mod vk {
    pub const BACK: u16 = 0x08;
    pub const TAB: u16 = 0x09;
    pub const RETURN: u16 = 0x0D;
    pub const SHIFT: u16 = 0x10;
    pub const CONTROL: u16 = 0x11;
    pub const MENU: u16 = 0x12; // Alt
    pub const CAPITAL: u16 = 0x14; // Caps Lock
    pub const ESCAPE: u16 = 0x1B;
    pub const SPACE: u16 = 0x20;
    pub const PRIOR: u16 = 0x21; // Page Up
    pub const NEXT: u16 = 0x22; // Page Down
    pub const END: u16 = 0x23;
    pub const HOME: u16 = 0x24;
    pub const LEFT: u16 = 0x25;
    pub const UP: u16 = 0x26;
    pub const RIGHT: u16 = 0x27;
    pub const DOWN: u16 = 0x28;
    pub const INSERT: u16 = 0x2D;
    pub const DELETE: u16 = 0x2E;

    pub const KEY_0: u16 = 0x30;
    pub const KEY_1: u16 = 0x31;
    pub const KEY_2: u16 = 0x32;
    pub const KEY_3: u16 = 0x33;
    pub const KEY_4: u16 = 0x34;
    pub const KEY_5: u16 = 0x35;
    pub const KEY_6: u16 = 0x36;
    pub const KEY_7: u16 = 0x37;
    pub const KEY_8: u16 = 0x38;
    pub const KEY_9: u16 = 0x39;

    pub const A: u16 = 0x41;
    pub const B: u16 = 0x42;
    pub const C: u16 = 0x43;
    pub const D: u16 = 0x44;
    pub const E: u16 = 0x45;
    pub const F: u16 = 0x46;
    pub const G: u16 = 0x47;
    pub const H: u16 = 0x48;
    pub const I: u16 = 0x49;
    pub const J: u16 = 0x4A;
    pub const K: u16 = 0x4B;
    pub const L: u16 = 0x4C;
    pub const M: u16 = 0x4D;
    pub const N: u16 = 0x4E;
    pub const O: u16 = 0x4F;
    pub const P: u16 = 0x50;
    pub const Q: u16 = 0x51;
    pub const R: u16 = 0x52;
    pub const S: u16 = 0x53;
    pub const T: u16 = 0x54;
    pub const U: u16 = 0x55;
    pub const V: u16 = 0x56;
    pub const W: u16 = 0x57;
    pub const X: u16 = 0x58;
    pub const Y: u16 = 0x59;
    pub const Z: u16 = 0x5A;

    pub const LWIN: u16 = 0x5B;
    pub const RWIN: u16 = 0x5C;
    pub const APPS: u16 = 0x5D;

    pub const NUMPAD0: u16 = 0x60;
    pub const DIVIDE: u16 = 0x6F;

    pub const F1: u16 = 0x70;
    pub const F2: u16 = 0x71;
    pub const F3: u16 = 0x72;
    pub const F4: u16 = 0x73;
    pub const F5: u16 = 0x74;
    pub const F6: u16 = 0x75;
    pub const F7: u16 = 0x76;
    pub const F8: u16 = 0x77;
    pub const F9: u16 = 0x78;
    pub const F10: u16 = 0x79;
    pub const F11: u16 = 0x7A;
    pub const F12: u16 = 0x7B;

    pub const NUMLOCK: u16 = 0x90;

    pub const LSHIFT: u16 = 0xA0;
    pub const RSHIFT: u16 = 0xA1;
    pub const LCONTROL: u16 = 0xA2;
    pub const RCONTROL: u16 = 0xA3;
    pub const LMENU: u16 = 0xA4;
    pub const RMENU: u16 = 0xA5;

    pub const OEM_1: u16 = 0xBA;
    pub const OEM_PLUS: u16 = 0xBB;
    pub const OEM_COMMA: u16 = 0xBC;
    pub const OEM_MINUS: u16 = 0xBD;
    pub const OEM_PERIOD: u16 = 0xBE;
    pub const OEM_2: u16 = 0xBF;
    pub const OEM_3: u16 = 0xC0;
    pub const OEM_4: u16 = 0xDB;
    pub const OEM_5: u16 = 0xDC;
    pub const OEM_6: u16 = 0xDD;
    pub const OEM_7: u16 = 0xDE;
    pub const OEM_102: u16 = 0xE2;
}

/// Decision produced by `KeyStateTracker` for a raw press or release event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEventDecision {
    pub phase: KeyPhase,
    pub group: KeyGroup,
    pub should_play: bool,
    pub is_repeat: bool,
}

/// Tracks currently held Windows virtual keys to suppress auto-repeat,
/// disambiguate left/right modifiers, treat Caps Lock as a discrete press,
/// and avoid orphaned release sounds after pause/mute/app-exclusion transitions.
#[derive(Debug, Default)]
pub struct KeyStateTracker {
    pressed_keys: HashSet<u16>,
}

impl KeyStateTracker {
    pub fn new() -> Self {
        Self {
            pressed_keys: HashSet::new(),
        }
    }

    /// Clears all pressed-key state (call on pause, mute, mic-active, or excluded app).
    pub fn reset(&mut self) {
        self.pressed_keys.clear();
    }

    pub fn has_pressed_keys(&self) -> bool {
        !self.pressed_keys.is_empty()
    }

    pub fn is_pressed(&self, vk_code: u16) -> bool {
        self.pressed_keys.contains(&vk_code)
    }

    pub fn handle_key_down(
        &mut self,
        vk_code: u16,
        play_modifier_keys: bool,
        play_key_repeat: bool,
    ) -> Option<KeyEventDecision> {
        let group = KeyGroup::from_vk(vk_code);
        let allowed = group != KeyGroup::Modifier || play_modifier_keys;

        // Caps Lock toggles on each physical tap; treat each non-repeated downstroke as a discrete press.
        if vk_code == vk::CAPITAL {
            let already_pressed = self.pressed_keys.contains(&vk_code);
            if already_pressed && !play_key_repeat {
                return None;
            }
            self.pressed_keys.insert(vk_code);
            return Some(KeyEventDecision {
                phase: KeyPhase::Press,
                group,
                should_play: allowed,
                is_repeat: already_pressed,
            });
        }

        let already_pressed = self.pressed_keys.contains(&vk_code);
        if already_pressed {
            if !play_key_repeat {
                return None;
            }
            return Some(KeyEventDecision {
                phase: KeyPhase::Press,
                group,
                should_play: allowed,
                is_repeat: true,
            });
        }

        self.pressed_keys.insert(vk_code);
        Some(KeyEventDecision {
            phase: KeyPhase::Press,
            group,
            should_play: allowed,
            is_repeat: false,
        })
    }

    pub fn handle_key_up(
        &mut self,
        vk_code: u16,
        play_modifier_keys: bool,
        release_enabled: bool,
    ) -> Option<KeyEventDecision> {
        if !self.pressed_keys.remove(&vk_code) {
            return None;
        }
        let group = KeyGroup::from_vk(vk_code);
        // Caps Lock is modeled as a discrete press click on Windows (matching macOS behavior).
        if vk_code == vk::CAPITAL {
            return None;
        }
        let allowed = group != KeyGroup::Modifier || play_modifier_keys;
        Some(KeyEventDecision {
            phase: KeyPhase::Release,
            group,
            should_play: allowed && release_enabled,
            is_repeat: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vk_codes_map_to_expected_key_groups() {
        assert_eq!(KeyGroup::from_vk(vk::SPACE), KeyGroup::Space);
        assert_eq!(KeyGroup::from_vk(vk::RETURN), KeyGroup::Enter);
        assert_eq!(KeyGroup::from_vk(vk::BACK), KeyGroup::Backspace);
        assert_eq!(KeyGroup::from_vk(vk::DELETE), KeyGroup::Backspace);
        assert_eq!(KeyGroup::from_vk(vk::LSHIFT), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::RSHIFT), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::LCONTROL), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::RCONTROL), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::LMENU), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::RMENU), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::LWIN), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::RWIN), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::CAPITAL), KeyGroup::Modifier);
        assert_eq!(KeyGroup::from_vk(vk::TAB), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::ESCAPE), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::HOME), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::END), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::PRIOR), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::NEXT), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::LEFT), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::RIGHT), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::UP), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::DOWN), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::A), KeyGroup::Alpha);
        assert_eq!(KeyGroup::from_vk(vk::KEY_5), KeyGroup::Alpha);
        assert_eq!(KeyGroup::from_vk(vk::OEM_1), KeyGroup::Alpha);
    }

    #[test]
    fn pan_positions_stay_within_ergonomic_bounds() {
        for code in 0u16..=0xFF {
            let pan = KeyGroup::pan_position(code);
            assert!(
                (-0.35..=0.35).contains(&pan),
                "VK 0x{:02X} pan {} out of range",
                code,
                pan
            );
        }
        assert!(KeyGroup::pan_position(vk::Q) < 0.0);
        assert!(KeyGroup::pan_position(vk::LSHIFT) < 0.0);
        assert_eq!(KeyGroup::pan_position(vk::SPACE), 0.0);
        assert_eq!(KeyGroup::pan_position(vk::G), 0.0);
        assert!(KeyGroup::pan_position(vk::P) > 0.0);
        assert!(KeyGroup::pan_position(vk::RETURN) > 0.0);
        assert!(KeyGroup::pan_position(vk::BACK) > 0.0);
        assert!(KeyGroup::pan_position(vk::RSHIFT) > 0.0);
    }

    #[test]
    fn tracker_suppresses_repeat_unless_enabled() {
        let mut tracker = KeyStateTracker::new();
        let first = tracker.handle_key_down(vk::A, true, false).unwrap();
        assert_eq!(first.phase, KeyPhase::Press);
        assert!(!first.is_repeat);
        assert!(first.should_play);

        assert!(tracker.handle_key_down(vk::A, true, false).is_none());

        let repeat = tracker.handle_key_down(vk::A, true, true).unwrap();
        assert!(repeat.is_repeat);
        assert!(repeat.should_play);

        let up = tracker.handle_key_up(vk::A, true, true).unwrap();
        assert_eq!(up.phase, KeyPhase::Release);
        assert!(up.should_play);

        // Orphaned key-up is ignored.
        assert!(tracker.handle_key_up(vk::A, true, true).is_none());
    }

    #[test]
    fn tracker_disambiguates_left_and_right_modifiers() {
        let mut tracker = KeyStateTracker::new();
        assert!(tracker.handle_key_down(vk::LSHIFT, true, false).is_some());
        assert!(tracker.handle_key_down(vk::RSHIFT, true, false).is_some());
        assert!(tracker.is_pressed(vk::LSHIFT));
        assert!(tracker.is_pressed(vk::RSHIFT));

        assert!(tracker.handle_key_up(vk::LSHIFT, true, true).is_some());
        assert!(!tracker.is_pressed(vk::LSHIFT));
        assert!(tracker.is_pressed(vk::RSHIFT));

        // Disabled modifiers still track down/up without playing.
        let mod_down = tracker.handle_key_down(vk::LCONTROL, false, false).unwrap();
        assert!(!mod_down.should_play);
        let mod_up = tracker.handle_key_up(vk::LCONTROL, false, true).unwrap();
        assert!(!mod_up.should_play);
    }

    #[test]
    fn caps_lock_is_discrete_press_without_release_sound() {
        let mut tracker = KeyStateTracker::new();
        let down = tracker.handle_key_down(vk::CAPITAL, true, false).unwrap();
        assert_eq!(down.phase, KeyPhase::Press);
        assert!(down.should_play);
        assert!(tracker.handle_key_up(vk::CAPITAL, true, true).is_none());

        let down_again = tracker.handle_key_down(vk::CAPITAL, true, false).unwrap();
        assert_eq!(down_again.phase, KeyPhase::Press);
        assert!(!down_again.is_repeat);
    }

    #[test]
    fn reset_clears_held_keys_and_prevents_stale_release() {
        let mut tracker = KeyStateTracker::new();
        assert!(tracker.handle_key_down(vk::E, true, false).is_some());
        tracker.reset();
        assert!(!tracker.is_pressed(vk::E));
        assert!(tracker.handle_key_up(vk::E, true, true).is_none());
    }

    #[test]
    fn display_names_and_iso_insert_keys_are_consistent() {
        assert_eq!(KeyGroup::Alpha.display_name(), "Alpha");
        assert_eq!(KeyGroup::Navigation.display_name(), "Navigation");
        assert_eq!(KeyPhase::Press.display_name(), "Press");
        assert_eq!(KeyPhase::Release.display_name(), "Release");
        assert_eq!(KeyGroup::from_vk(vk::INSERT), KeyGroup::Navigation);
        assert_eq!(KeyGroup::from_vk(vk::OEM_102), KeyGroup::Alpha);
        assert!(KeyGroup::pan_position(vk::OEM_102) < 0.0);
        assert!(KeyGroup::pan_position(vk::INSERT) > 0.0);
    }
}
