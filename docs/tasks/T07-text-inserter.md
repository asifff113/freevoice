# T07: Insert text into the active app

**Depends on:** T03. **Suggested AI:** Opus 4.8 / Sonnet. **Files:** `app/src-tauri/src/output/`

## Goal
`insert_text(text, mode)` puts text at the cursor of whatever app has focus, without losing the user's clipboard.

## Details
- **Paste mode (default):** read and keep the current clipboard (all formats you can: text, HTML, image; at least
  text), set our text, send `Ctrl+V` via `SendInput`, wait 150 ms (setting), restore the old clipboard.
  Mark our clipboard write with `ExcludeClipboardContentFromMonitorProcessing` so clipboard history (Win+V)
  doesn't fill with dictations.
- **Type mode:** `SendInput` with `KEYEVENTF_UNICODE`, one char at a time, `\n` as Enter. For apps that block
  paste (some terminals, remote desktop).
- Before sending keys, wait until the hotkey's keys are physically released (otherwise Ctrl+Win+V happens).
- Elevated windows (run as admin) can't receive input from a normal app: detect failure, put the text on the
  clipboard and emit `error { "Text copied, press Ctrl+V (target app is running as admin)" }`.
- Optional trailing space after the text (setting).

## Acceptance criteria
- [ ] Works in Notepad, Chrome (ChatGPT/Claude web), VS Code, Word, Windows Terminal, Slack/Discord
- [ ] The previous clipboard text is restored after paste
- [ ] Emoji, accented letters and multi-line text insert correctly in both modes
- [ ] Admin-window case handled as described

## Questions

## Done notes
