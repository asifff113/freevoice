# T08: Controller: wire everything into a working MVP

**Depends on:** T04, T05, T06, T07. **Suggested AI:** Opus 4.8 (then review with Opus 5.5).
**Files:** `app/src-tauri/src/controller.rs`, `main.rs`, `history.rs`

## Goal
The first usable version: hold hotkey → speak → release → text appears.

## Details
- State machine `Idle → Recording → Finishing → Idle` (plus `Error`). Emits `state_changed`.
- On Pressed: start collecting audio (include pre-roll), show overlay.
- On Released: stop, normalize, trim silence at both ends (simple energy threshold for now; T09 replaces it with
  VAD), skip if < 0.3 s of speech, transcribe, run `postprocess::run_pipeline` (stub = passthrough is fine),
  insert, hide overlay.
- If a new Pressed arrives while Finishing, queue it (don't drop the user's speech).
- `history.rs`: SQLite at `%APPDATA%\FreeVoice\history.db`: id, created_at, raw_text, final_text, engine,
  audio_ms, ms_transcribe, ms_total, target_app (foreground window process name). Keep the newest 500.
- Timing: log `ms_total` = release → insert finished. Emit `transcript_ready`.
- Overlay (minimal for now): red dot while recording, spinner while finishing.

## Acceptance criteria
- [ ] Dictate 20 times in a row into different apps without a failure
- [ ] Median `ms_total` for ~10 s utterances written in Done notes (target ≤ 400 ms)
- [ ] Esc cancel works; very short presses insert nothing
- [ ] History rows are written

## Questions

## Done notes
