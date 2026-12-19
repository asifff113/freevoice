# T12: History window and "learn this fix"

**Depends on:** T08, T10, T11. **Suggested AI:** Gemini (UI) + Sonnet (Rust).
**Files:** `app/src/history/`, `history.rs`, `postprocess/dictionary.rs` (add-entry API only)

## Goal
See past dictations, re-paste them, and teach the app from mistakes.

## Details
- List newest first: time, target app, final text, ms_total. Search box. Copy and Re-paste buttons.
- Setting "Keep audio for history" (off by default): stores the 16 kHz clip as FLAC next to the DB, deleted with
  the row.
- **Edit → Learn this fix:** user corrects the text; we diff words (raw vs corrected). For each replaced word or
  phrase, propose a dictionary entry ("clawed" → "Claude") the user can tick. If audio is kept, also offer
  "Add to benchmark", which copies WAV + corrected text into `bench/recordings/` style folder
  (`%APPDATA%\FreeVoice\bench_export\`).
- Clear history button.

## Acceptance criteria
- [ ] Re-paste works; search works on 500 rows instantly
- [ ] Learn-this-fix creates correct dictionary entries; next dictation uses them
- [ ] Audio export produces a valid WAV + TXT pair that `bench/run.py` can score

## Questions
- (2026-12-19, from the T10 vocabulary work) Settings now has "My words" (`vocabulary`): a term there is both
  an engine hotword and a join/case fix ("chat GPT" → "ChatGPT"). When "learn this fix" sees a single
  corrected term (split or wrongly cased, e.g. "Chat GPT" → "ChatGPT"), offering "add to My words" is
  probably better than a dictionary pair; a sound-alike ("Estra" → "Astra") still needs a pair.

## Done notes
