//! Platform-independent state machine for `Win` key three-way dispatch:
//! 1. Single tap (< 550ms, no chord) -> Suppress native Start Menu & toggle cursor Start Menu.
//! 2. Hold (> 550ms, no chord) -> Open 180Hz rotatable Radial Taskbar; release `Win` commits selection.
//! 3. `Win + <Key>` or `Win + <Click>` -> Cancel hold timer & pass through natively (`Win+E/L/D/Shift+S`).

pub const RADIAL_HOLD_MS: u32 = 550;
pub const VK_LWIN: u16 = 0x5B;
pub const VK_RWIN: u16 = 0x5C;

/// Decision returned by `WinKeyStateMachine::on_key_event` for the low-level keyboard hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinKeyDecision {
    /// Forward the key event unchanged to `CallNextHookEx`.
    PassThrough,
    /// `Win` just went down cleanly: pass KEYDOWN through AND arm the 550ms hold timer.
    ArmHoldTimer,
    /// A chord key was pressed while `Win` is held: cancel the 550ms hold timer & pass through.
    CancelHoldTimer,
    /// Pure single-tap `Win` release (< 550ms): inject dummy key, pass KEYUP through, toggle Start Menu.
    SuppressStartAndTriggerMenu,
    /// `Win` released after Radial Taskbar opened (> 550ms): inject dummy key, pass KEYUP through, commit Radial selection.
    CommitRadialAndSuppressStart,
}

#[derive(Debug, Default)]
pub struct WinKeyStateMachine {
    win_down: bool,
    active_vk: Option<u16>,
    combo_used: bool,
    radial_active: bool,
}

impl WinKeyStateMachine {
    pub const fn new() -> Self {
        Self {
            win_down: false,
            active_vk: None,
            combo_used: false,
            radial_active: false,
        }
    }

    #[inline]
    pub const fn is_win_down(&self) -> bool {
        self.win_down
    }

    #[inline]
    pub const fn is_radial_active(&self) -> bool {
        self.radial_active
    }

    #[inline]
    pub const fn is_win_vk(vk: u16) -> bool {
        vk == VK_LWIN || vk == VK_RWIN
    }

    /// Called when the 550ms hold timer expires. Returns `true` if the Radial Taskbar should open.
    pub fn on_hold_timeout(&mut self) -> bool {
        if self.win_down && !self.combo_used && !self.radial_active {
            self.radial_active = true;
            true
        } else {
            false
        }
    }

    /// Cancels an active Radial session (e.g. when user presses `Esc` while holding `Win`).
    pub fn cancel_radial(&mut self) {
        if self.win_down {
            self.radial_active = false;
            self.combo_used = true; // Prevent releasing Win from opening Start Menu
        }
    }

    /// Processes a low-level keyboard event.
    /// `is_injected` MUST be true when `LLKHF_INJECTED` is set or `dwExtraInfo` matches our tag.
    pub fn on_key_event(&mut self, vk: u16, is_down: bool, is_injected: bool) -> WinKeyDecision {
        self.on_key_with_modifier(vk, is_down, is_injected, false)
    }

    // 先按下的修饰键也参与本次组合，松开修饰键后不重启计时。
    pub fn on_key_with_modifier(&mut self, vk: u16, is_down: bool, is_injected: bool, modified: bool) -> WinKeyDecision {
        if is_injected {
            return WinKeyDecision::PassThrough;
        }

        if Self::is_win_vk(vk) {
            if is_down {
                if !self.win_down {
                    self.win_down = true;
                    self.active_vk = Some(vk);
                    self.combo_used = modified;
                    self.radial_active = false;
                    return if modified {
                        WinKeyDecision::CancelHoldTimer
                    } else {
                        WinKeyDecision::ArmHoldTimer
                    };
                }
                // Key-repeat while holding Win does not invalidate tap or hold.
                return WinKeyDecision::PassThrough;
            } else {
                // Key up
                if self.win_down && self.active_vk == Some(vk) {
                    let was_radial = self.radial_active;
                    let was_pure_tap = !self.combo_used && !was_radial;
                    self.win_down = false;
                    self.active_vk = None;
                    self.combo_used = false;
                    self.radial_active = false;
                    if was_radial {
                        return WinKeyDecision::CommitRadialAndSuppressStart;
                    }
                    if was_pure_tap {
                        return WinKeyDecision::SuppressStartAndTriggerMenu;
                    }
                    return WinKeyDecision::CancelHoldTimer;
                } else if self.win_down {
                    self.win_down = false;
                    self.active_vk = None;
                    self.combo_used = false;
                    self.radial_active = false;
                    return WinKeyDecision::CancelHoldTimer;
                }
                return WinKeyDecision::PassThrough;
            }
        }

        // Any non-Win key pressed while Win is held ALWAYS marks a native chord
        // (e.g. Win+Shift+S, Win+E, Win+L, Win+D, Win+Tab, Win+Arrow) and immediately
        // dismisses Radial even if the hold timer had already fired.
        if is_down && self.win_down {
            if self.radial_active || !self.combo_used {
                self.combo_used = true;
                self.radial_active = false;
                return WinKeyDecision::CancelHoldTimer;
            }
        }

        WinKeyDecision::PassThrough
    }

    /// Marks the current Win hold as a chord if the user clicks a mouse button before Radial opens.
    pub fn on_mouse_button_down(&mut self) -> bool {
        if self.win_down && !self.radial_active && !self.combo_used {
            self.combo_used = true;
            true
        } else {
            false
        }
    }

    /// Resets internal state (e.g., on focus/session change or unlock).
    pub fn reset(&mut self) {
        self.win_down = false;
        self.active_vk = None;
        self.combo_used = false;
        self.radial_active = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_win_tap_triggers_menu_and_ignores_repeats() {
        let mut sm = WinKeyStateMachine::new();
        assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::ArmHoldTimer);
        assert!(sm.is_win_down());
        assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::PassThrough);
        assert_eq!(
            sm.on_key_event(VK_LWIN, false, false),
            WinKeyDecision::SuppressStartAndTriggerMenu
        );
        assert!(!sm.is_win_down());
    }

    #[test]
    fn win_hold_opens_radial_and_release_commits() {
        let mut sm = WinKeyStateMachine::new();
        assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::ArmHoldTimer);
        assert!(sm.on_hold_timeout());
        assert!(sm.is_radial_active());
        // Second timeout is idempotent
        assert!(!sm.on_hold_timeout());
        assert_eq!(
            sm.on_key_event(VK_LWIN, false, false),
            WinKeyDecision::CommitRadialAndSuppressStart
        );
        assert!(!sm.is_radial_active());
    }

    #[test]
    fn win_shortcuts_pass_through_without_triggering_menu_or_radial() {
        let mut sm = WinKeyStateMachine::new();
        // Win + E cancels hold timer
        assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::ArmHoldTimer);
        assert_eq!(sm.on_key_event(b'E' as u16, true, false), WinKeyDecision::CancelHoldTimer);
        assert!(!sm.on_hold_timeout());
        assert_eq!(sm.on_key_event(b'E' as u16, false, false), WinKeyDecision::PassThrough);
        assert_eq!(sm.on_key_event(VK_LWIN, false, false), WinKeyDecision::CancelHoldTimer);

        // Win + Shift + S
        assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::ArmHoldTimer);
        assert_eq!(sm.on_key_event(0xA0, true, false), WinKeyDecision::CancelHoldTimer);
        assert_eq!(sm.on_key_event(b'S' as u16, true, false), WinKeyDecision::PassThrough);
        assert_eq!(sm.on_key_event(b'S' as u16, false, false), WinKeyDecision::PassThrough);
        assert_eq!(sm.on_key_event(0xA0, false, false), WinKeyDecision::PassThrough);
        assert_eq!(sm.on_key_event(VK_LWIN, false, false), WinKeyDecision::CancelHoldTimer);
    }

    #[test]
    fn win_plus_mouse_click_does_not_trigger_menu() {
        let mut sm = WinKeyStateMachine::new();
        assert_eq!(sm.on_key_event(VK_RWIN, true, false), WinKeyDecision::ArmHoldTimer);
        assert!(sm.on_mouse_button_down());
        assert!(!sm.on_hold_timeout());
        assert_eq!(sm.on_key_event(VK_RWIN, false, false), WinKeyDecision::CancelHoldTimer);
    }

    #[test]
    fn radial_escape_cancels_without_opening_start_menu() {
        let mut sm = WinKeyStateMachine::new();
        assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::ArmHoldTimer);
        assert!(sm.on_hold_timeout());
        sm.cancel_radial();
        assert!(!sm.is_radial_active());
        assert_eq!(sm.on_key_event(VK_LWIN, false, false), WinKeyDecision::CancelHoldTimer);
    }

    #[test]
    fn modifier_before_win_blocks_tap_hold_and_repeat() {
        for win in [VK_LWIN, VK_RWIN] {
            let mut sm = WinKeyStateMachine::new();
            assert_eq!(sm.on_key_with_modifier(win, true, false, true), WinKeyDecision::CancelHoldTimer);
            assert_eq!(sm.on_key_event(win, true, false), WinKeyDecision::PassThrough);
            assert!(!sm.on_hold_timeout());
            assert_eq!(sm.on_key_event(win, false, false), WinKeyDecision::CancelHoldTimer);
        }
    }

    #[test]
    fn late_chords_never_select_a_window_or_open_start() {
        for vk in [0xA0, 0x25, 0x27, 0x2C, 0x45, 0x49, 0x53] {
            let mut sm = WinKeyStateMachine::new();
            sm.on_key_event(VK_LWIN, true, false);
            assert!(sm.on_hold_timeout());
            assert_eq!(sm.on_key_event(vk, true, false), WinKeyDecision::CancelHoldTimer);
            assert!(!sm.is_radial_active());
            assert_eq!(sm.on_key_event(VK_LWIN, false, false), WinKeyDecision::CancelHoldTimer);
            assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::ArmHoldTimer);
        }
    }

    #[test]
    fn capture_cancels_pending_win_before_deadline() {
        let mut sm = WinKeyStateMachine::new();
        sm.on_key_event(VK_RWIN, true, false);
        sm.cancel_radial();
        assert!(!sm.on_hold_timeout());
        assert_eq!(sm.on_key_event(VK_RWIN, false, false), WinKeyDecision::CancelHoldTimer);
    }

    #[test]
    fn injected_keys_are_ignored() {
        let mut sm = WinKeyStateMachine::new();
        assert_eq!(sm.on_key_event(VK_LWIN, true, false), WinKeyDecision::ArmHoldTimer);
        assert_eq!(sm.on_key_event(0xE8, true, true), WinKeyDecision::PassThrough);
        assert_eq!(sm.on_key_event(0xE8, false, true), WinKeyDecision::PassThrough);
        assert_eq!(
            sm.on_key_event(VK_LWIN, false, false),
            WinKeyDecision::SuppressStartAndTriggerMenu
        );
    }
}
