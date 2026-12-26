//! Pure-Rust mapping from Linux `linux/input-event-codes.h` evdev key codes
//! to Windows Virtual-Key (`klickr::keygroup::vk::*`) constants.
//!
//! Keeping this mapping numeric lets unit tests run on macOS, Windows, and Linux
//! without requiring the Linux `evdev` crate outside Linux builds.

use klickr::keygroup::vk;

/// Standard Linux `EV_KEY` numeric codes from `<linux/input-event-codes.h>`.
pub mod code {
    pub const KEY_ESC: u16 = 1;
    pub const KEY_1: u16 = 2;
    pub const KEY_2: u16 = 3;
    pub const KEY_3: u16 = 4;
    pub const KEY_4: u16 = 5;
    pub const KEY_5: u16 = 6;
    pub const KEY_6: u16 = 7;
    pub const KEY_7: u16 = 8;
    pub const KEY_8: u16 = 9;
    pub const KEY_9: u16 = 10;
    pub const KEY_0: u16 = 11;
    pub const KEY_MINUS: u16 = 12;
    pub const KEY_EQUAL: u16 = 13;
    pub const KEY_BACKSPACE: u16 = 14;
    pub const KEY_TAB: u16 = 15;
    pub const KEY_Q: u16 = 16;
    pub const KEY_W: u16 = 17;
    pub const KEY_E: u16 = 18;
    pub const KEY_R: u16 = 19;
    pub const KEY_T: u16 = 20;
    pub const KEY_Y: u16 = 21;
    pub const KEY_U: u16 = 22;
    pub const KEY_I: u16 = 23;
    pub const KEY_O: u16 = 24;
    pub const KEY_P: u16 = 25;
    pub const KEY_LEFTBRACE: u16 = 26;
    pub const KEY_RIGHTBRACE: u16 = 27;
    pub const KEY_ENTER: u16 = 28;
    pub const KEY_LEFTCTRL: u16 = 29;
    pub const KEY_A: u16 = 30;
    pub const KEY_S: u16 = 31;
    pub const KEY_D: u16 = 32;
    pub const KEY_F: u16 = 33;
    pub const KEY_G: u16 = 34;
    pub const KEY_H: u16 = 35;
    pub const KEY_J: u16 = 36;
    pub const KEY_K: u16 = 37;
    pub const KEY_L: u16 = 38;
    pub const KEY_SEMICOLON: u16 = 39;
    pub const KEY_APOSTROPHE: u16 = 40;
    pub const KEY_GRAVE: u16 = 41;
    pub const KEY_LEFTSHIFT: u16 = 42;
    pub const KEY_BACKSLASH: u16 = 43;
    pub const KEY_Z: u16 = 44;
    pub const KEY_X: u16 = 45;
    pub const KEY_C: u16 = 46;
    pub const KEY_V: u16 = 47;
    pub const KEY_B: u16 = 48;
    pub const KEY_N: u16 = 49;
    pub const KEY_M: u16 = 50;
    pub const KEY_COMMA: u16 = 51;
    pub const KEY_DOT: u16 = 52;
    pub const KEY_SLASH: u16 = 53;
    pub const KEY_RIGHTSHIFT: u16 = 54;
    pub const KEY_KPASTERISK: u16 = 55;
    pub const KEY_LEFTALT: u16 = 56;
    pub const KEY_SPACE: u16 = 57;
    pub const KEY_CAPSLOCK: u16 = 58;
    pub const KEY_F1: u16 = 59;
    pub const KEY_F2: u16 = 60;
    pub const KEY_F3: u16 = 61;
    pub const KEY_F4: u16 = 62;
    pub const KEY_F5: u16 = 63;
    pub const KEY_F6: u16 = 64;
    pub const KEY_F7: u16 = 65;
    pub const KEY_F8: u16 = 66;
    pub const KEY_F9: u16 = 67;
    pub const KEY_F10: u16 = 68;
    pub const KEY_NUMLOCK: u16 = 69;
    pub const KEY_SCROLLLOCK: u16 = 70;
    pub const KEY_KP7: u16 = 71;
    pub const KEY_KP8: u16 = 72;
    pub const KEY_KP9: u16 = 73;
    pub const KEY_KPMINUS: u16 = 74;
    pub const KEY_KP4: u16 = 75;
    pub const KEY_KP5: u16 = 76;
    pub const KEY_KP6: u16 = 77;
    pub const KEY_KPPLUS: u16 = 78;
    pub const KEY_KP1: u16 = 79;
    pub const KEY_KP2: u16 = 80;
    pub const KEY_KP3: u16 = 81;
    pub const KEY_KP0: u16 = 82;
    pub const KEY_KPDOT: u16 = 83;
    pub const KEY_102ND: u16 = 86;
    pub const KEY_F11: u16 = 87;
    pub const KEY_F12: u16 = 88;
    pub const KEY_KPENTER: u16 = 96;
    pub const KEY_RIGHTCTRL: u16 = 97;
    pub const KEY_KPSLASH: u16 = 98;
    pub const KEY_SYSRQ: u16 = 99;
    pub const KEY_RIGHTALT: u16 = 100;
    pub const KEY_HOME: u16 = 102;
    pub const KEY_UP: u16 = 103;
    pub const KEY_PAGEUP: u16 = 104;
    pub const KEY_LEFT: u16 = 105;
    pub const KEY_RIGHT: u16 = 106;
    pub const KEY_END: u16 = 107;
    pub const KEY_DOWN: u16 = 108;
    pub const KEY_PAGEDOWN: u16 = 109;
    pub const KEY_INSERT: u16 = 110;
    pub const KEY_DELETE: u16 = 111;
    pub const KEY_PAUSE: u16 = 119;
    pub const KEY_LEFTMETA: u16 = 125;
    pub const KEY_RIGHTMETA: u16 = 126;
    pub const KEY_COMPOSE: u16 = 127;
}

// Numpad VK codes omitted from `klickr::keygroup::vk` (still inside `NUMPAD0..=DIVIDE` pan range).
const VK_NUMPAD1: u16 = 0x61;
const VK_NUMPAD2: u16 = 0x62;
const VK_NUMPAD3: u16 = 0x63;
const VK_NUMPAD4: u16 = 0x64;
const VK_NUMPAD5: u16 = 0x65;
const VK_NUMPAD6: u16 = 0x66;
const VK_NUMPAD7: u16 = 0x67;
const VK_NUMPAD8: u16 = 0x68;
const VK_NUMPAD9: u16 = 0x69;
const VK_MULTIPLY: u16 = 0x6A;
const VK_ADD: u16 = 0x6B;
const VK_SUBTRACT: u16 = 0x6D;
const VK_DECIMAL: u16 = 0x6E;
const VK_PAUSE: u16 = 0x13;
const VK_SNAPSHOT: u16 = 0x2C;
const VK_INSERT: u16 = 0x2D;
const VK_SCROLL: u16 = 0x91;
const VK_OEM_102: u16 = 0xE2;

/// Translates a Linux `EV_KEY` numeric code into the corresponding Windows `VK_*` code.
/// Returns `None` for mouse buttons, media keys, and non-keyboard event codes.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn evdev_to_vk(evdev_code: u16) -> Option<u16> {
    let mapped = match evdev_code {
        code::KEY_ESC => vk::ESCAPE,
        code::KEY_1 => vk::KEY_1,
        code::KEY_2 => vk::KEY_2,
        code::KEY_3 => vk::KEY_3,
        code::KEY_4 => vk::KEY_4,
        code::KEY_5 => vk::KEY_5,
        code::KEY_6 => vk::KEY_6,
        code::KEY_7 => vk::KEY_7,
        code::KEY_8 => vk::KEY_8,
        code::KEY_9 => vk::KEY_9,
        code::KEY_0 => vk::KEY_0,
        code::KEY_MINUS => vk::OEM_MINUS,
        code::KEY_EQUAL => vk::OEM_PLUS,
        code::KEY_BACKSPACE => vk::BACK,
        code::KEY_TAB => vk::TAB,

        code::KEY_Q => vk::Q,
        code::KEY_W => vk::W,
        code::KEY_E => vk::E,
        code::KEY_R => vk::R,
        code::KEY_T => vk::T,
        code::KEY_Y => vk::Y,
        code::KEY_U => vk::U,
        code::KEY_I => vk::I,
        code::KEY_O => vk::O,
        code::KEY_P => vk::P,
        code::KEY_LEFTBRACE => vk::OEM_4,
        code::KEY_RIGHTBRACE => vk::OEM_6,
        code::KEY_ENTER => vk::RETURN,
        code::KEY_LEFTCTRL => vk::LCONTROL,

        code::KEY_A => vk::A,
        code::KEY_S => vk::S,
        code::KEY_D => vk::D,
        code::KEY_F => vk::F,
        code::KEY_G => vk::G,
        code::KEY_H => vk::H,
        code::KEY_J => vk::J,
        code::KEY_K => vk::K,
        code::KEY_L => vk::L,
        code::KEY_SEMICOLON => vk::OEM_1,
        code::KEY_APOSTROPHE => vk::OEM_7,
        code::KEY_GRAVE => vk::OEM_3,
        code::KEY_LEFTSHIFT => vk::LSHIFT,
        code::KEY_BACKSLASH => vk::OEM_5,

        code::KEY_Z => vk::Z,
        code::KEY_X => vk::X,
        code::KEY_C => vk::C,
        code::KEY_V => vk::V,
        code::KEY_B => vk::B,
        code::KEY_N => vk::N,
        code::KEY_M => vk::M,
        code::KEY_COMMA => vk::OEM_COMMA,
        code::KEY_DOT => vk::OEM_PERIOD,
        code::KEY_SLASH => vk::OEM_2,
        code::KEY_RIGHTSHIFT => vk::RSHIFT,

        code::KEY_KPASTERISK => VK_MULTIPLY,
        code::KEY_LEFTALT => vk::LMENU,
        code::KEY_SPACE => vk::SPACE,
        code::KEY_CAPSLOCK => vk::CAPITAL,

        code::KEY_F1 => vk::F1,
        code::KEY_F2 => vk::F2,
        code::KEY_F3 => vk::F3,
        code::KEY_F4 => vk::F4,
        code::KEY_F5 => vk::F5,
        code::KEY_F6 => vk::F6,
        code::KEY_F7 => vk::F7,
        code::KEY_F8 => vk::F8,
        code::KEY_F9 => vk::F9,
        code::KEY_F10 => vk::F10,
        code::KEY_NUMLOCK => vk::NUMLOCK,
        code::KEY_SCROLLLOCK => VK_SCROLL,

        code::KEY_KP7 => VK_NUMPAD7,
        code::KEY_KP8 => VK_NUMPAD8,
        code::KEY_KP9 => VK_NUMPAD9,
        code::KEY_KPMINUS => VK_SUBTRACT,
        code::KEY_KP4 => VK_NUMPAD4,
        code::KEY_KP5 => VK_NUMPAD5,
        code::KEY_KP6 => VK_NUMPAD6,
        code::KEY_KPPLUS => VK_ADD,
        code::KEY_KP1 => VK_NUMPAD1,
        code::KEY_KP2 => VK_NUMPAD2,
        code::KEY_KP3 => VK_NUMPAD3,
        code::KEY_KP0 => vk::NUMPAD0,
        code::KEY_KPDOT => VK_DECIMAL,
        code::KEY_102ND => VK_OEM_102,

        code::KEY_F11 => vk::F11,
        code::KEY_F12 => vk::F12,

        code::KEY_KPENTER => vk::RETURN,
        code::KEY_RIGHTCTRL => vk::RCONTROL,
        code::KEY_KPSLASH => vk::DIVIDE,
        code::KEY_SYSRQ => VK_SNAPSHOT,
        code::KEY_RIGHTALT => vk::RMENU,
        code::KEY_HOME => vk::HOME,
        code::KEY_UP => vk::UP,
        code::KEY_PAGEUP => vk::PRIOR,
        code::KEY_LEFT => vk::LEFT,
        code::KEY_RIGHT => vk::RIGHT,
        code::KEY_END => vk::END,
        code::KEY_DOWN => vk::DOWN,
        code::KEY_PAGEDOWN => vk::NEXT,
        code::KEY_INSERT => VK_INSERT,
        code::KEY_DELETE => vk::DELETE,
        code::KEY_PAUSE => VK_PAUSE,
        code::KEY_LEFTMETA => vk::LWIN,
        code::KEY_RIGHTMETA => vk::RWIN,
        code::KEY_COMPOSE => vk::APPS,

        _ => return None,
    };
    Some(mapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use klickr::keygroup::KeyGroup;

    #[test]
    fn maps_core_alpha_and_special_keys() {
        assert_eq!(evdev_to_vk(code::KEY_ESC), Some(vk::ESCAPE));
        assert_eq!(evdev_to_vk(code::KEY_1), Some(vk::KEY_1));
        assert_eq!(evdev_to_vk(code::KEY_0), Some(vk::KEY_0));
        assert_eq!(evdev_to_vk(code::KEY_MINUS), Some(vk::OEM_MINUS));
        assert_eq!(evdev_to_vk(code::KEY_EQUAL), Some(vk::OEM_PLUS));
        assert_eq!(evdev_to_vk(code::KEY_BACKSPACE), Some(vk::BACK));
        assert_eq!(evdev_to_vk(code::KEY_TAB), Some(vk::TAB));
        assert_eq!(evdev_to_vk(code::KEY_Q), Some(vk::Q));
        assert_eq!(evdev_to_vk(code::KEY_P), Some(vk::P));
        assert_eq!(evdev_to_vk(code::KEY_A), Some(vk::A));
        assert_eq!(evdev_to_vk(code::KEY_L), Some(vk::L));
        assert_eq!(evdev_to_vk(code::KEY_Z), Some(vk::Z));
        assert_eq!(evdev_to_vk(code::KEY_M), Some(vk::M));
        assert_eq!(evdev_to_vk(code::KEY_SPACE), Some(vk::SPACE));
        assert_eq!(evdev_to_vk(code::KEY_ENTER), Some(vk::RETURN));
        assert_eq!(evdev_to_vk(code::KEY_KPENTER), Some(vk::RETURN));
        assert_eq!(evdev_to_vk(code::KEY_DELETE), Some(vk::DELETE));
        assert_eq!(evdev_to_vk(code::KEY_CAPSLOCK), Some(vk::CAPITAL));
    }

    #[test]
    fn maps_punctuation_modifiers_function_and_navigation_keys() {
        assert_eq!(evdev_to_vk(code::KEY_LEFTBRACE), Some(vk::OEM_4));
        assert_eq!(evdev_to_vk(code::KEY_RIGHTBRACE), Some(vk::OEM_6));
        assert_eq!(evdev_to_vk(code::KEY_SEMICOLON), Some(vk::OEM_1));
        assert_eq!(evdev_to_vk(code::KEY_APOSTROPHE), Some(vk::OEM_7));
        assert_eq!(evdev_to_vk(code::KEY_GRAVE), Some(vk::OEM_3));
        assert_eq!(evdev_to_vk(code::KEY_BACKSLASH), Some(vk::OEM_5));
        assert_eq!(evdev_to_vk(code::KEY_COMMA), Some(vk::OEM_COMMA));
        assert_eq!(evdev_to_vk(code::KEY_DOT), Some(vk::OEM_PERIOD));
        assert_eq!(evdev_to_vk(code::KEY_SLASH), Some(vk::OEM_2));

        assert_eq!(evdev_to_vk(code::KEY_LEFTCTRL), Some(vk::LCONTROL));
        assert_eq!(evdev_to_vk(code::KEY_RIGHTCTRL), Some(vk::RCONTROL));
        assert_eq!(evdev_to_vk(code::KEY_LEFTSHIFT), Some(vk::LSHIFT));
        assert_eq!(evdev_to_vk(code::KEY_RIGHTSHIFT), Some(vk::RSHIFT));
        assert_eq!(evdev_to_vk(code::KEY_LEFTALT), Some(vk::LMENU));
        assert_eq!(evdev_to_vk(code::KEY_RIGHTALT), Some(vk::RMENU));
        assert_eq!(evdev_to_vk(code::KEY_LEFTMETA), Some(vk::LWIN));
        assert_eq!(evdev_to_vk(code::KEY_RIGHTMETA), Some(vk::RWIN));
        assert_eq!(evdev_to_vk(code::KEY_COMPOSE), Some(vk::APPS));

        assert_eq!(evdev_to_vk(code::KEY_F1), Some(vk::F1));
        assert_eq!(evdev_to_vk(code::KEY_F10), Some(vk::F10));
        assert_eq!(evdev_to_vk(code::KEY_F11), Some(vk::F11));
        assert_eq!(evdev_to_vk(code::KEY_F12), Some(vk::F12));

        assert_eq!(evdev_to_vk(code::KEY_HOME), Some(vk::HOME));
        assert_eq!(evdev_to_vk(code::KEY_END), Some(vk::END));
        assert_eq!(evdev_to_vk(code::KEY_PAGEUP), Some(vk::PRIOR));
        assert_eq!(evdev_to_vk(code::KEY_PAGEDOWN), Some(vk::NEXT));
        assert_eq!(evdev_to_vk(code::KEY_LEFT), Some(vk::LEFT));
        assert_eq!(evdev_to_vk(code::KEY_RIGHT), Some(vk::RIGHT));
        assert_eq!(evdev_to_vk(code::KEY_UP), Some(vk::UP));
        assert_eq!(evdev_to_vk(code::KEY_DOWN), Some(vk::DOWN));
    }

    #[test]
    fn maps_numpad_and_integrates_with_keygroup_and_pan() {
        assert_eq!(evdev_to_vk(code::KEY_NUMLOCK), Some(vk::NUMLOCK));
        assert_eq!(evdev_to_vk(code::KEY_KP0), Some(vk::NUMPAD0));
        assert_eq!(evdev_to_vk(code::KEY_KP7), Some(VK_NUMPAD7));
        assert_eq!(evdev_to_vk(code::KEY_KP9), Some(VK_NUMPAD9));
        assert_eq!(evdev_to_vk(code::KEY_KPMINUS), Some(VK_SUBTRACT));
        assert_eq!(evdev_to_vk(code::KEY_KPPLUS), Some(VK_ADD));
        assert_eq!(evdev_to_vk(code::KEY_KPDOT), Some(VK_DECIMAL));
        assert_eq!(evdev_to_vk(code::KEY_KPSLASH), Some(vk::DIVIDE));
        assert_eq!(evdev_to_vk(code::KEY_KPASTERISK), Some(VK_MULTIPLY));

        // Ensure mapped numpad codes inherit right-hand stereo panning cleanly.
        for ev in [
            code::KEY_KP0,
            code::KEY_KP1,
            code::KEY_KP2,
            code::KEY_KP3,
            code::KEY_KP4,
            code::KEY_KP5,
            code::KEY_KP6,
            code::KEY_KP7,
            code::KEY_KP8,
            code::KEY_KP9,
            code::KEY_KPDOT,
            code::KEY_KPMINUS,
            code::KEY_KPPLUS,
            code::KEY_KPSLASH,
            code::KEY_KPASTERISK,
            code::KEY_NUMLOCK,
        ] {
            let vk_code = evdev_to_vk(ev).expect("numpad key must map");
            assert_eq!(KeyGroup::pan_position(vk_code), 0.32);
        }

        assert_eq!(
            KeyGroup::from_vk(evdev_to_vk(code::KEY_SPACE).unwrap()),
            KeyGroup::Space
        );
        assert_eq!(
            KeyGroup::from_vk(evdev_to_vk(code::KEY_ENTER).unwrap()),
            KeyGroup::Enter
        );
        assert_eq!(
            KeyGroup::from_vk(evdev_to_vk(code::KEY_KPENTER).unwrap()),
            KeyGroup::Enter
        );
        assert_eq!(
            KeyGroup::from_vk(evdev_to_vk(code::KEY_BACKSPACE).unwrap()),
            KeyGroup::Backspace
        );
        assert_eq!(
            KeyGroup::from_vk(evdev_to_vk(code::KEY_LEFTCTRL).unwrap()),
            KeyGroup::Modifier
        );
        assert_eq!(
            KeyGroup::from_vk(evdev_to_vk(code::KEY_UP).unwrap()),
            KeyGroup::Navigation
        );
        assert!(KeyGroup::pan_position(evdev_to_vk(code::KEY_Q).unwrap()) < 0.0);
        assert!(KeyGroup::pan_position(evdev_to_vk(code::KEY_P).unwrap()) > 0.0);
    }

    #[test]
    fn maps_iso_and_extended_system_keys() {
        assert_eq!(evdev_to_vk(code::KEY_102ND), Some(VK_OEM_102));
        assert_eq!(evdev_to_vk(code::KEY_INSERT), Some(VK_INSERT));
        assert_eq!(evdev_to_vk(code::KEY_SYSRQ), Some(VK_SNAPSHOT));
        assert_eq!(evdev_to_vk(code::KEY_SCROLLLOCK), Some(VK_SCROLL));
        assert_eq!(evdev_to_vk(code::KEY_PAUSE), Some(VK_PAUSE));

        for ev in [
            code::KEY_102ND,
            code::KEY_INSERT,
            code::KEY_SYSRQ,
            code::KEY_SCROLLLOCK,
            code::KEY_PAUSE,
        ] {
            let vk_code = evdev_to_vk(ev).expect("extended key must map");
            let pan = KeyGroup::pan_position(vk_code);
            assert!((-0.35..=0.35).contains(&pan));
        }
    }

    #[test]
    fn unmapped_non_keyboard_codes_return_none() {
        assert_eq!(evdev_to_vk(0), None);
        assert_eq!(evdev_to_vk(0x110), None); // BTN_LEFT
        assert_eq!(evdev_to_vk(0x111), None); // BTN_RIGHT
        assert_eq!(evdev_to_vk(116), None); // KEY_POWER
    }
}
