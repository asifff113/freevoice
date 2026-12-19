# T04: Push-to-talk hotkey (Windows low-level keyboard hook)

**Depends on:** T03. **Suggested AI:** Opus 4.8 / Sonnet. **Files:** `app/src-tauri/src/hotkey/`

## Goal
Reliable key-down and key-up detection for a global hotkey, including key combos, in every app.

## Details
- Install `WH_KEYBOARD_LL` with `SetWindowsHookExW` (`windows` crate) on a dedicated thread with its own message
  loop. The hook callback must return fast (< 1 ms): only update key state and send an event on a channel.
- Supported hotkeys: a single key (e.g. `F8`, `RightAlt`, `CapsLock`) or a combo (`Ctrl+Win`, `Ctrl+Shift+Space`).
  Default: `Ctrl+Win`.
- Events out: `HotkeyEvent::Pressed`, `HotkeyEvent::Released`. Mode logic:
  - **hold**: Pressed → start, Released → stop.
  - **toggle**: tap → start, tap → stop. In hold mode a **double-tap** locks recording on until the next tap.
  - Ignore key auto-repeat. Ignore presses shorter than 150 ms in hold mode (accidental taps).
- When the hotkey is a single normal key, swallow it (don't pass it to the app). For modifier combos, don't
  swallow the modifiers, but make sure the Start menu does **not** open after `Ctrl+Win` (send a dummy key
  e.g. VK 0xFF before Win key-up, the usual trick).
- `Esc` while recording = cancel (no text inserted).
- Function `set_hotkey(spec: &str) -> Result<()>` to change it at runtime from Settings.

## Acceptance criteria
- [ ] Hold/release, toggle and double-tap lock work in Notepad, Chrome, VS Code, Windows Terminal
- [ ] Start menu does not pop up after using `Ctrl+Win`
- [ ] Esc cancels
- [ ] Unit tests for the mode state machine (pure, no Windows calls)

## Questions

## Done notes
