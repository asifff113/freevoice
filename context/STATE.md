# Current state

**Updated:** 2026-12-22 by Claude Opus 4.6 (Lead) on branch `main`

## Next step

Pick the next ticket: **T17** (`docs/tasks/T17-fullstop-punctuation-control.md`, full-stop control; a broken partial attempt sits in `git stash` — do not apply blindly), or other tickets from `docs/tasks/`.

## In progress

- Nothing half-done in the working tree. Two stashes (`partial T17 WIP`, `partial T17 WIP 2`) hold a non-compiling earlier T17 attempt; leave them unless working on T17.

## Done and checked

- **v0.1.4 / T21 release latency** (`docs/tasks/T21-release-latency.md` Done notes): settle + trim + head decode + adaptive post-roll + paste speculation. Live r2t 861 → 400 ms median (37 clips), Paste 836 → 430 ms. POST_ROLL reduced to 200 ms, adaptive uses 80 ms when VAD reports silence ≥ 200 ms before release. Settings mojibake fixed. Checked by: `cargo fmt --check`, `cargo clippy`, `cargo test` (87 passed, 0 failed, 9 ignored), `pnpm lint`. **User voice-test pending.**
- **v0.1.3 / T09-v2 delivery modes**: `DeliveryMode` setting (**Live default**; PasteOnStop opt-in), `prev_text` for live chunks. Owner voice-tested on 2026-12-20.
- Bench WER, 37 clips (T21): Live post-processed 8.42%, PasteOnStop 6.95%. (110-clip baseline: Live 10.06%, Paste 7.68%.)
- v0.1.3, v0.1.2, v0.1.1, v0.1.0 published on GitHub Releases.
- Personal ASR baseline across 110 clips (`parakeet_v2`: 20.4% WER, 0.049 RTF, 279 ms median).

## Not verified

- Full 110-clip bench with T21 optimizations (OOM on STEP=1; 37-clip and 22-clip samples confirm improvement).
- User voice-testing v0.1.4 in both delivery modes.
- History/SQLite save before insert (Zero-Lost-Dictation) not implemented yet (T12).
- `bench/run.py` + `report.py` not re-run after T10/T09-v2; term accuracy (95% target) not measured.

## Problems right now

- `ai_prompts_001` and `ai_prompts_002` in `bench/recordings/` contain free-form speech instead of the prompt reference text. Re-record with `uv run record.py --only ai_prompts_001,ai_prompts_002`.

## Files needed

- `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`
- `docs/tasks/T21-release-latency.md` (Done notes, measurements)
- `docs/tasks/T17-fullstop-punctuation-control.md`
