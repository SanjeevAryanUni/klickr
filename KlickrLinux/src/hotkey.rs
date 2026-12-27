//! Pure-Rust `Ctrl+Shift+M` mute-toggle hotkey detector with zero keylogging.
//!
//! Only tracks whether Left/Right Ctrl and Left/Right Shift are currently held
//! so that pressing `M` (non-repeat key-down) toggles mute cleanly on Wayland.

use klickr::keygroup::vk;

#[derive(Debug, Default)]
pub struct MuteHotkeyTracker {
    left_ctrl: bool,
    right_ctrl: bool,
    left_shift: bool,
    right_shift: bool,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl MuteHotkeyTracker {
    pub fn new() -> Self {
        Self::default()
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.left_ctrl = false;
        self.right_ctrl = false;
        self.left_shift = false;
        self.right_shift = false;
    }

    #[allow(dead_code)]
    pub fn set_modifiers(
        &mut self,
        left_ctrl: bool,
        right_ctrl: bool,
        left_shift: bool,
        right_shift: bool,
    ) {
        self.left_ctrl = left_ctrl;
        self.right_ctrl = right_ctrl;
        self.left_shift = left_shift;
        self.right_shift = right_shift;
    }

    /// Processes a mapped Windows `VK_*` key event.
    /// Returns `true` exactly once when `Ctrl+Shift+M` is freshly pressed.
    pub fn process(&mut self, vk_code: u16, is_down: bool, is_repeat: bool) -> bool {
        match vk_code {
            vk::LCONTROL => {
                if !is_repeat {
                    self.left_ctrl = is_down;
                }
                false
            }
            vk::RCONTROL => {
                if !is_repeat {
                    self.right_ctrl = is_down;
                }
                false
            }
            vk::LSHIFT => {
                if !is_repeat {
                    self.left_shift = is_down;
                }
                false
            }
            vk::RSHIFT => {
                if !is_repeat {
                    self.right_shift = is_down;
                }
                false
            }
            vk::M => is_down && !is_repeat && self.has_ctrl() && self.has_shift(),
            _ => false,
        }
    }

    fn has_ctrl(&self) -> bool {
        self.left_ctrl || self.right_ctrl
    }

    fn has_shift(&self) -> bool {
        self.left_shift || self.right_shift
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_once_on_ctrl_shift_m_press_and_ignores_repeat_and_release() {
        let mut hk = MuteHotkeyTracker::new();
        assert!(!hk.process(vk::LCONTROL, true, false));
        assert!(!hk.process(vk::LSHIFT, true, false));
        assert!(hk.process(vk::M, true, false));
        // Held auto-repeat and release must not toggle again.
        assert!(!hk.process(vk::M, true, true));
        assert!(!hk.process(vk::M, false, false));
        // Fresh press while still held triggers again.
        assert!(hk.process(vk::M, true, false));
    }

    #[test]
    fn disambiguates_left_and_right_modifiers() {
        let mut hk = MuteHotkeyTracker::new();
        hk.process(vk::LCONTROL, true, false);
        hk.process(vk::RCONTROL, true, false);
        hk.process(vk::RSHIFT, true, false);

        // Releasing left Ctrl leaves right Ctrl held.
        hk.process(vk::LCONTROL, false, false);
        assert!(hk.process(vk::M, true, false));

        // Releasing right Ctrl clears Ctrl requirement.
        hk.process(vk::RCONTROL, false, false);
        assert!(!hk.process(vk::M, true, false));
    }

    #[test]
    fn requires_both_ctrl_and_shift_and_ignores_reversed_order() {
        let mut hk = MuteHotkeyTracker::new();
        // M alone
        assert!(!hk.process(vk::M, true, false));
        hk.process(vk::M, false, false);

        // Ctrl+M only
        hk.process(vk::LCONTROL, true, false);
        assert!(!hk.process(vk::M, true, false));
        hk.process(vk::M, false, false);
        hk.process(vk::LCONTROL, false, false);

        // Shift+M only
        hk.process(vk::LSHIFT, true, false);
        assert!(!hk.process(vk::M, true, false));
        hk.process(vk::M, false, false);
        hk.process(vk::LSHIFT, false, false);

        // Pressing M first then Ctrl+Shift should not retroactively trigger.
        assert!(!hk.process(vk::M, true, false));
        assert!(!hk.process(vk::LCONTROL, true, false));
        assert!(!hk.process(vk::LSHIFT, true, false));
    }

    #[test]
    fn reset_clears_held_modifiers() {
        let mut hk = MuteHotkeyTracker::new();
        hk.process(vk::LCONTROL, true, false);
        hk.process(vk::LSHIFT, true, false);
        hk.reset();
        assert!(!hk.process(vk::M, true, false));
    }
}
