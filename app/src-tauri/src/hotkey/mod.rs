//! Global push-to-talk hotkey (T04).
//!
//! - `spec`: parse "Win+Space", "Ctrl+Shift+F8", "Ctrl+Win" ...
//! - `ll_hook`: the Windows low-level keyboard hook that reports combo down / up / Esc.
//! - `PttMachine` (here): turns those into Start / Stop / Cancel, per mode. Pure and unit-tested.

pub mod ll_hook;
pub mod spec;

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyMode {
    /// Hold to talk, release to stop. A quick tap records hands-free until the next press.
    #[default]
    Hold,
    /// Tap to start, tap to stop.
    Toggle,
}

/// What the hotkey thread reports to the controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed,
    Released,
    Cancel,
}

/// What the controller should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PttCommand {
    Start,
    Stop,
    /// Stop and throw the audio away (Esc).
    Cancel,
}

/// Hold mode: a press shorter than this is a "tap" and locks recording on (hands-free) until the next
/// press. A longer press is push-to-talk: releasing it stops.
pub const TAP_MAX: Duration = Duration::from_millis(300);

#[derive(Debug)]
pub struct PttMachine {
    mode: HotkeyMode,
    recording: bool,
    locked: bool,
    pressed_at: Option<Instant>,
}

impl PttMachine {
    pub fn new(mode: HotkeyMode) -> Self {
        Self {
            mode,
            recording: false,
            locked: false,
            pressed_at: None,
        }
    }

    pub fn set_mode(&mut self, mode: HotkeyMode) {
        self.mode = mode;
    }

    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// The recording ended by itself (error, time limit): resync.
    pub fn reset(&mut self) {
        self.recording = false;
        self.locked = false;
        self.pressed_at = None;
    }

    pub fn on_event(&mut self, ev: HotkeyEvent, now: Instant) -> Option<PttCommand> {
        match ev {
            HotkeyEvent::Cancel => {
                if self.recording {
                    self.reset();
                    Some(PttCommand::Cancel)
                } else {
                    None
                }
            }
            HotkeyEvent::Pressed => {
                if self.recording {
                    if self.mode == HotkeyMode::Toggle || self.locked {
                        self.reset();
                        return Some(PttCommand::Stop);
                    }
                    return None; // key repeat while held
                }
                self.recording = true;
                self.locked = self.mode == HotkeyMode::Toggle;
                self.pressed_at = Some(now);
                Some(PttCommand::Start)
            }
            HotkeyEvent::Released => {
                if !self.recording || self.locked {
                    return None;
                }
                let held = self
                    .pressed_at
                    .map_or(Duration::ZERO, |t| now.duration_since(t));
                if held < TAP_MAX {
                    self.locked = true; // tap: keep recording hands-free
                    None
                } else {
                    self.reset();
                    Some(PttCommand::Stop)
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::HotkeyEvent::{Pressed, Released};
    use super::PttCommand::{Start, Stop};
    use super::*;

    fn ms(base: Instant, n: u64) -> Instant {
        base + Duration::from_millis(n)
    }

    #[test]
    fn hold_press_and_release() {
        let t = Instant::now();
        let mut m = PttMachine::new(HotkeyMode::Hold);
        assert_eq!(m.on_event(Pressed, t), Some(Start));
        assert_eq!(m.on_event(Pressed, ms(t, 100)), None); // key repeat
        assert_eq!(m.on_event(Released, ms(t, 2000)), Some(Stop));
        assert!(!m.is_recording());
    }

    #[test]
    fn hold_tap_goes_hands_free_until_next_press() {
        let t = Instant::now();
        let mut m = PttMachine::new(HotkeyMode::Hold);
        assert_eq!(m.on_event(Pressed, t), Some(Start));
        assert_eq!(m.on_event(Released, ms(t, 120)), None); // tap
        assert!(m.is_recording());
        assert_eq!(m.on_event(Pressed, ms(t, 9000)), Some(Stop));
        assert_eq!(m.on_event(Released, ms(t, 9100)), None);
        // next long press is push-to-talk again
        assert_eq!(m.on_event(Pressed, ms(t, 10_000)), Some(Start));
        assert_eq!(m.on_event(Released, ms(t, 12_000)), Some(Stop));
    }

    #[test]
    fn toggle_mode() {
        let t = Instant::now();
        let mut m = PttMachine::new(HotkeyMode::Toggle);
        assert_eq!(m.on_event(Pressed, t), Some(Start));
        assert_eq!(m.on_event(Released, ms(t, 2000)), None);
        assert_eq!(m.on_event(Pressed, ms(t, 5000)), Some(Stop));
        assert_eq!(m.on_event(Released, ms(t, 5050)), None);
    }

    #[test]
    fn esc_cancels_only_while_recording() {
        let t = Instant::now();
        let mut m = PttMachine::new(HotkeyMode::Hold);
        assert_eq!(m.on_event(HotkeyEvent::Cancel, t), None);
        m.on_event(Pressed, t);
        assert_eq!(
            m.on_event(HotkeyEvent::Cancel, ms(t, 10)),
            Some(PttCommand::Cancel)
        );
        assert!(!m.is_recording());
        // releasing the hotkey after Esc does nothing
        assert_eq!(m.on_event(Released, ms(t, 500)), None);
    }
}
