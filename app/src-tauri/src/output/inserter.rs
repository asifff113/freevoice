//! Clipboard paste (default) or SendInput typing. Contract: docs/ARCHITECTURE.md §5 (T07).
//!
//! Paste: wait until the user has let go of the hotkey, save the clipboard text, put ours on the clipboard
//! (hidden from Windows clipboard history), press Ctrl+V, then put the old text back.

use std::time::Duration;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InsertMode {
    /// Save clipboard, paste with Ctrl+V, restore clipboard.
    #[default]
    Paste,
    /// Type characters with SendInput (for apps that block paste).
    Type,
}

/// How long the target app gets to read the clipboard before we restore the old content.
const PASTE_SETTLE: Duration = Duration::from_millis(250);
const MAX_KEY_WAIT: Duration = Duration::from_secs(2);

#[cfg(windows)]
pub fn insert_text(text: &str, mode: InsertMode) -> anyhow::Result<()> {
    use crate::winkeys;

    if text.is_empty() {
        return Ok(());
    }
    if !winkeys::wait_keys_released(MAX_KEY_WAIT) {
        tracing::warn!("modifier keys still held after 2 s; inserting anyway");
    }
    insert_now(text, mode)
}

/// Insert without waiting for keys to be released (the caller checked `winkeys::keys_held`).
#[cfg(windows)]
pub fn insert_now(text: &str, mode: InsertMode) -> anyhow::Result<()> {
    use crate::winkeys;

    if text.is_empty() {
        return Ok(());
    }
    anyhow::ensure!(
        !super::target::foreground_blocks_typing(),
        "the focused window runs as administrator"
    );
    match mode {
        InsertMode::Type => winkeys::send_text(text),
        InsertMode::Paste => paste(text),
    }
}

/// Put text on the clipboard and leave it there. It is kept out of the clipboard Windows can sync
/// to other devices.
#[cfg(windows)]
pub fn copy_text(text: &str) -> anyhow::Result<()> {
    use arboard::{Clipboard, SetExtWindows};

    Clipboard::new()
        .and_then(|mut cb| cb.set().exclude_from_cloud().text(text.to_string()))
        .map_err(|e| anyhow::anyhow!("cannot set clipboard: {e}"))
}

/// Press Ctrl+V in the focused window; the clipboard stays as it is.
#[cfg(windows)]
pub fn paste_clipboard() -> anyhow::Result<()> {
    use crate::winkeys;

    anyhow::ensure!(
        !super::target::foreground_blocks_typing(),
        "the focused window runs as administrator"
    );
    winkeys::wait_keys_released(MAX_KEY_WAIT);
    winkeys::send_chord(&[winkeys::VK_CONTROL], winkeys::VK_V)
}

#[cfg(windows)]
fn paste(text: &str) -> anyhow::Result<()> {
    use arboard::{Clipboard, SetExtWindows};

    use crate::winkeys;

    let mut cb = Clipboard::new().map_err(|e| anyhow::anyhow!("clipboard unavailable: {e}"))?;
    // Only text is saved and restored; images or files on the clipboard are lost (noted in T07).
    let saved = cb.get_text().ok();
    cb.set()
        .exclude_from_history()
        .exclude_from_cloud()
        .text(text.to_string())
        .map_err(|e| anyhow::anyhow!("cannot set clipboard: {e}"))?;
    winkeys::send_chord(&[winkeys::VK_CONTROL], winkeys::VK_V)?;
    std::thread::sleep(PASTE_SETTLE);
    if let Some(old) = saved {
        let _ = cb.set().exclude_from_history().text(old);
    } else {
        let _ = cb.clear();
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn copy_text(_text: &str) -> anyhow::Result<()> {
    anyhow::bail!("the clipboard is only implemented on Windows")
}

#[cfg(not(windows))]
pub fn paste_clipboard() -> anyhow::Result<()> {
    anyhow::bail!("text insertion is only implemented on Windows")
}

#[cfg(not(windows))]
pub fn insert_now(_text: &str, _mode: InsertMode) -> anyhow::Result<()> {
    anyhow::bail!("text insertion is only implemented on Windows")
}

#[cfg(not(windows))]
pub fn insert_text(_text: &str, _mode: InsertMode) -> anyhow::Result<()> {
    anyhow::bail!("text insertion is only implemented on Windows")
}
