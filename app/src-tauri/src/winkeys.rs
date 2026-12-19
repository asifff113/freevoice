//! Small helpers around Win32 SendInput / GetAsyncKeyState, shared by the hotkey and the text inserter.

#[cfg(windows)]
mod imp {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
        KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY,
    };

    fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(vk),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn send(inputs: &[INPUT]) -> anyhow::Result<()> {
        let sent = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
        anyhow::ensure!(
            sent as usize == inputs.len(),
            "Windows accepted {sent} of {} key events (the target app may be running as administrator)",
            inputs.len()
        );
        Ok(())
    }

    /// Press and release `vk` while holding `modifiers` (e.g. Ctrl+V).
    pub fn send_chord(modifiers: &[u16], vk: u16) -> anyhow::Result<()> {
        let mut inputs = Vec::with_capacity(modifiers.len() * 2 + 2);
        for &m in modifiers {
            inputs.push(key_input(m, 0, KEYBD_EVENT_FLAGS(0)));
        }
        inputs.push(key_input(vk, 0, KEYBD_EVENT_FLAGS(0)));
        inputs.push(key_input(vk, 0, KEYEVENTF_KEYUP));
        for &m in modifiers.iter().rev() {
            inputs.push(key_input(m, 0, KEYEVENTF_KEYUP));
        }
        send(&inputs)
    }

    /// Type text as Unicode key events. "\n" becomes Enter.
    pub fn send_text(text: &str) -> anyhow::Result<()> {
        const VK_RETURN: u16 = 0x0D;
        let mut inputs = Vec::with_capacity(text.len() * 2);
        for ch in text.chars() {
            if ch == '\r' {
                continue;
            }
            if ch == '\n' {
                inputs.push(key_input(VK_RETURN, 0, KEYBD_EVENT_FLAGS(0)));
                inputs.push(key_input(VK_RETURN, 0, KEYEVENTF_KEYUP));
                continue;
            }
            let mut buf = [0u16; 2];
            for unit in ch.encode_utf16(&mut buf) {
                inputs.push(key_input(0, *unit, KEYEVENTF_UNICODE));
                inputs.push(key_input(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
            }
        }
        // Send in batches so very long texts don't overflow the input queue.
        for chunk in inputs.chunks(400) {
            send(chunk)?;
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(())
    }

    /// An unassigned key code, sent between Win down and Win up so the Start menu doesn't open.
    pub fn send_dummy_key() {
        const VK_UNASSIGNED: u16 = 0xE8;
        let _ = send(&[
            key_input(VK_UNASSIGNED, 0, KEYBD_EVENT_FLAGS(0)),
            key_input(VK_UNASSIGNED, 0, KEYEVENTF_KEYUP),
        ]);
    }

    pub fn is_key_down(vk: u16) -> bool {
        (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
    }
}

#[cfg(windows)]
pub use imp::*;

pub const VK_CONTROL: u16 = 0x11;
pub const VK_V: u16 = 0x56;

/// Modifier and hotkey keys we wait for before sending our own keys (otherwise Win+Ctrl+V happens).
pub const KEYS_TO_WAIT_FOR: [u16; 9] = [
    0x10, // Shift
    0x11, // Ctrl
    0x12, // Alt
    0x5B, // LWin
    0x5C, // RWin
    0x20, // Space
    0xA0, 0xA2, 0xA4, // left Shift / Ctrl / Alt
];

/// Is the user holding a modifier or Space right now? (Sending Ctrl+V then would combine with it.)
#[cfg(windows)]
pub fn keys_held() -> bool {
    KEYS_TO_WAIT_FOR.iter().any(|&k| is_key_down(k))
}

/// Wait (up to `max`) until the user has let go of modifier keys and Space. Returns false on timeout.
#[cfg(windows)]
pub fn wait_keys_released(max: std::time::Duration) -> bool {
    let start = std::time::Instant::now();
    loop {
        if !keys_held() {
            return true;
        }
        if start.elapsed() >= max {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}
