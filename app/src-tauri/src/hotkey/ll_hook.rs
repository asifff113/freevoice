//! Windows low-level keyboard hook (WH_KEYBOARD_LL): reports hotkey down / up and Esc (T04).
//!
//! `ComboTracker` holds all the key logic and is unit-tested; the hook procedure only feeds it.
//! Rules: the hook must return within a few ms (Windows silently removes slow hooks), so it only updates
//! state and sends an event on a channel.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crossbeam_channel::Sender;

use super::spec::{HotkeySpec, Mods};
use super::HotkeyEvent;

/// Set by the controller while recording, so the hook knows to treat Esc as "cancel".
pub static RECORDING: AtomicBool = AtomicBool::new(false);

/// Counts the key presses the user made themselves (not injected by a program) while recording.
/// A change means the user typed, pressed Enter or clicked around: the dictation must start a
/// fresh sentence, so a buffered "." must not be flushed at the start of the next one (T17).
pub static USER_KEY_SEQ: AtomicU64 = AtomicU64::new(0);

const VK_ESCAPE: u32 = 0x1B;
const VK_LSHIFT: u32 = 0xA0;
const VK_RSHIFT: u32 = 0xA1;
const VK_LCONTROL: u32 = 0xA2;
const VK_RCONTROL: u32 = 0xA3;
const VK_LMENU: u32 = 0xA4;
const VK_RMENU: u32 = 0xA5;
const VK_LWIN: u32 = 0x5B;
const VK_RWIN: u32 = 0x5C;
const VK_SHIFT: u32 = 0x10;
const VK_CONTROL: u32 = 0x11;
const VK_MENU: u32 = 0x12;

/// Modifier keys never end a sentence on their own.
fn is_modifier_key(vk: u32) -> bool {
    matches!(
        vk,
        VK_SHIFT
            | VK_CONTROL
            | VK_MENU
            | VK_LSHIFT
            | VK_RSHIFT
            | VK_LCONTROL
            | VK_RCONTROL
            | VK_LMENU
            | VK_RMENU
            | VK_LWIN
            | VK_RWIN
    )
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct KeyOutcome {
    /// Hide this key from Windows and other apps.
    pub swallow: bool,
    pub event: Option<HotkeyEvent>,
    /// Send a dummy key before letting this Win key-up through, so the Start menu stays closed.
    pub suppress_start_menu: bool,
}

#[derive(Debug, Default)]
struct ModState {
    lshift: bool,
    rshift: bool,
    lctrl: bool,
    rctrl: bool,
    lalt: bool,
    ralt: bool,
    lwin: bool,
    rwin: bool,
}

impl ModState {
    /// Update for a key event. Returns true if `vk` is a modifier.
    fn update(&mut self, vk: u32, down: bool) -> bool {
        let slot = match vk {
            VK_LSHIFT | VK_SHIFT => &mut self.lshift,
            VK_RSHIFT => &mut self.rshift,
            VK_LCONTROL | VK_CONTROL => &mut self.lctrl,
            VK_RCONTROL => &mut self.rctrl,
            VK_LMENU | VK_MENU => &mut self.lalt,
            VK_RMENU => &mut self.ralt,
            VK_LWIN => &mut self.lwin,
            VK_RWIN => &mut self.rwin,
            _ => return false,
        };
        *slot = down;
        true
    }

    fn mods(&self) -> Mods {
        Mods {
            ctrl: self.lctrl || self.rctrl,
            shift: self.lshift || self.rshift,
            alt: self.lalt || self.ralt,
            win: self.lwin || self.rwin,
        }
    }
}

fn contains(have: Mods, need: Mods) -> bool {
    (!need.ctrl || have.ctrl)
        && (!need.shift || have.shift)
        && (!need.alt || have.alt)
        && (!need.win || have.win)
}

#[derive(Debug)]
pub struct ComboTracker {
    spec: HotkeySpec,
    mods: ModState,
    combo_active: bool,
    key_swallowed: bool,
    win_used: bool,
    esc_swallowed: bool,
}

impl ComboTracker {
    pub fn new(spec: HotkeySpec) -> Self {
        Self {
            spec,
            mods: ModState::default(),
            combo_active: false,
            key_swallowed: false,
            win_used: false,
            esc_swallowed: false,
        }
    }

    pub fn set_spec(&mut self, spec: HotkeySpec) {
        self.spec = spec;
        self.combo_active = false;
        self.key_swallowed = false;
    }

    pub fn on_key(&mut self, vk: u32, down: bool, recording: bool) -> KeyOutcome {
        let is_mod = self.mods.update(vk, down);
        let mods = self.mods.mods();
        let mut out = KeyOutcome::default();

        // Esc cancels a recording. Swallow its down and up so the app behind doesn't also react.
        if vk == VK_ESCAPE {
            if down && (recording || self.esc_swallowed) {
                if !self.esc_swallowed {
                    out.event = Some(HotkeyEvent::Cancel);
                }
                self.esc_swallowed = true;
                out.swallow = true;
            } else if !down && self.esc_swallowed {
                self.esc_swallowed = false;
                out.swallow = true;
            }
            return out;
        }

        match self.spec.key {
            Some(key) if vk == key => {
                if down {
                    if self.key_swallowed {
                        out.swallow = true; // auto-repeat while held
                    } else if mods == self.spec.mods {
                        self.combo_active = true;
                        self.key_swallowed = true;
                        self.win_used |= self.spec.mods.win;
                        out.swallow = true;
                        out.event = Some(HotkeyEvent::Pressed);
                    }
                } else if self.key_swallowed {
                    self.key_swallowed = false;
                    out.swallow = true;
                    if self.combo_active {
                        self.combo_active = false;
                        out.event = Some(HotkeyEvent::Released);
                    }
                }
            }
            Some(_) => {
                if is_mod && !down && self.combo_active && !contains(mods, self.spec.mods) {
                    self.combo_active = false;
                    out.event = Some(HotkeyEvent::Released);
                }
            }
            None => {
                if is_mod {
                    if down && !self.combo_active && mods == self.spec.mods {
                        self.combo_active = true;
                        self.win_used |= self.spec.mods.win;
                        out.event = Some(HotkeyEvent::Pressed);
                    } else if !down && self.combo_active && !contains(mods, self.spec.mods) {
                        self.combo_active = false;
                        out.event = Some(HotkeyEvent::Released);
                    }
                }
            }
        }

        if is_mod && !down && (vk == VK_LWIN || vk == VK_RWIN) && self.win_used && !mods.win {
            self.win_used = false;
            out.suppress_start_menu = true;
        }
        out
    }
}

// ---------------------------------------------------------------- Windows glue

static TRACKER: Mutex<Option<ComboTracker>> = Mutex::new(None);
static SENDER: OnceLock<Sender<HotkeyEvent>> = OnceLock::new();

/// Change the hotkey while running.
pub fn set_spec(spec: HotkeySpec) {
    if let Some(t) = TRACKER.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        t.set_spec(spec);
    }
}

#[cfg(windows)]
pub fn start(spec: HotkeySpec, tx: Sender<HotkeyEvent>) -> anyhow::Result<()> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, SetWindowsHookExW, UnhookWindowsHookEx, MSG, WH_KEYBOARD_LL,
    };

    *TRACKER.lock().unwrap_or_else(|p| p.into_inner()) = Some(ComboTracker::new(spec));
    SENDER
        .set(tx)
        .map_err(|_| anyhow::anyhow!("hotkey hook already started"))?;

    let (ready_tx, ready_rx) = crossbeam_channel::bounded::<Result<(), String>>(1);
    std::thread::Builder::new()
        .name("hotkey-hook".into())
        .spawn(move || {
            let module = unsafe { GetModuleHandleW(None) }.ok();
            let hook = unsafe {
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module.map(Into::into), 0)
            };
            let hook = match hook {
                Ok(h) => {
                    let _ = ready_tx.send(Ok(()));
                    h
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
            };
            // Low-level hooks are called on this thread, inside the message loop.
            let mut msg = MSG::default();
            while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {}
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        })?;
    ready_rx
        .recv()?
        .map_err(|e| anyhow::anyhow!("cannot install keyboard hook: {e}"))?;
    tracing::info!("hotkey hook installed: {spec}");
    Ok(())
}

#[cfg(windows)]
unsafe extern "system" fn hook_proc(
    code: i32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::LRESULT;
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, WM_KEYDOWN, WM_SYSKEYDOWN,
    };

    if code == HC_ACTION as i32 {
        let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        // Ignore keys sent by programs (including our own Ctrl+V and dummy key).
        if (kb.flags.0 & LLKHF_INJECTED.0) == 0 {
            let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let recording = RECORDING.load(Ordering::Relaxed);
            let outcome = TRACKER
                .lock()
                .ok()
                .and_then(|mut t| t.as_mut().map(|t| t.on_key(kb.vkCode, down, recording)));
            if let Some(o) = outcome {
                // A key the user pressed themselves (not the hotkey, not Esc) means the user
                // typed, pressed Enter or clicked into another field: the next spoken words
                // start a new sentence and must not get a stale "." in front (T17).
                if down && recording && !o.swallow && !is_modifier_key(kb.vkCode) {
                    USER_KEY_SEQ.fetch_add(1, Ordering::Relaxed);
                }
                if let (Some(ev), Some(tx)) = (o.event, SENDER.get()) {
                    let _ = tx.send(ev);
                }
                if o.suppress_start_menu {
                    crate::winkeys::send_dummy_key();
                }
                if o.swallow {
                    return LRESULT(1);
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::spec::VK_SPACE;

    fn tracker(s: &str) -> ComboTracker {
        ComboTracker::new(HotkeySpec::parse(s).unwrap())
    }

    #[test]
    fn win_space_press_release_and_start_menu() {
        let mut t = tracker("Win+Space");
        assert_eq!(t.on_key(VK_LWIN, true, false), KeyOutcome::default());
        let o = t.on_key(VK_SPACE, true, false);
        assert!(o.swallow);
        assert_eq!(o.event, Some(HotkeyEvent::Pressed));
        // auto-repeat: swallowed, no new event
        assert_eq!(
            t.on_key(VK_SPACE, true, false),
            KeyOutcome {
                swallow: true,
                ..Default::default()
            }
        );
        let o = t.on_key(VK_SPACE, false, true);
        assert!(o.swallow);
        assert_eq!(o.event, Some(HotkeyEvent::Released));
        let o = t.on_key(VK_LWIN, false, false);
        assert!(o.suppress_start_menu && !o.swallow && o.event.is_none());
    }

    #[test]
    fn releasing_win_first_releases_combo() {
        let mut t = tracker("Win+Space");
        t.on_key(VK_LWIN, true, false);
        t.on_key(VK_SPACE, true, false);
        let o = t.on_key(VK_LWIN, false, true);
        assert_eq!(o.event, Some(HotkeyEvent::Released));
        assert!(o.suppress_start_menu);
        // Space up afterwards is still swallowed (its down was), no second event
        let o = t.on_key(VK_SPACE, false, false);
        assert!(o.swallow && o.event.is_none());
    }

    #[test]
    fn plain_space_and_other_win_combos_pass_through() {
        let mut t = tracker("Win+Space");
        assert_eq!(t.on_key(VK_SPACE, true, false), KeyOutcome::default());
        assert_eq!(t.on_key(VK_SPACE, false, false), KeyOutcome::default());
        // Win+E is not ours, and Win alone must still open the Start menu
        t.on_key(VK_LWIN, true, false);
        assert_eq!(t.on_key(0x45, true, false), KeyOutcome::default());
        t.on_key(0x45, false, false);
        assert!(!t.on_key(VK_LWIN, false, false).suppress_start_menu);
        // Ctrl+Win+Space is not ours either (extra modifier)
        t.on_key(VK_LCONTROL, true, false);
        t.on_key(VK_LWIN, true, false);
        assert_eq!(t.on_key(VK_SPACE, true, false), KeyOutcome::default());
    }

    #[test]
    fn esc_cancels_only_while_recording() {
        let mut t = tracker("Win+Space");
        assert_eq!(t.on_key(VK_ESCAPE, true, false), KeyOutcome::default());
        t.on_key(VK_ESCAPE, false, false);
        let o = t.on_key(VK_ESCAPE, true, true);
        assert_eq!(o.event, Some(HotkeyEvent::Cancel));
        assert!(o.swallow);
        assert!(t.on_key(VK_ESCAPE, false, false).swallow);
    }

    #[test]
    fn modifier_only_combo() {
        let mut t = tracker("Ctrl+Win");
        assert!(t.on_key(VK_LCONTROL, true, false).event.is_none());
        assert_eq!(
            t.on_key(VK_LWIN, true, false).event,
            Some(HotkeyEvent::Pressed)
        );
        let o = t.on_key(VK_LWIN, false, true);
        assert_eq!(o.event, Some(HotkeyEvent::Released));
        assert!(o.suppress_start_menu);
    }

    #[test]
    fn function_key_alone() {
        let mut t = tracker("F8");
        let o = t.on_key(0x77, true, false);
        assert!(o.swallow && o.event == Some(HotkeyEvent::Pressed));
        assert_eq!(
            t.on_key(0x77, false, true).event,
            Some(HotkeyEvent::Released)
        );
    }
}
