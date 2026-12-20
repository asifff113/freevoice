# Current state

**Updated:** 2026-12-20 by Claude Opus 5.5 (Lead) on branch `main`

## Next step

Pick the next ticket: **T17** (`docs/tasks/T17-fullstop-punctuation-control.md`, full-stop control; a broken partial attempt sits in `git stash` — do not apply blindly) or a **release → text latency** ticket (both modes are over the 400 ms budget, see below).

## In progress

- Nothing half-done in the working tree. Two stashes (`partial T17 WIP`, `partial T17 WIP 2`) hold a non-compiling earlier T17 attempt; leave them unless working on T17.

## Done and checked

- **v0.1.3 / T09-v2 delivery modes** (`docs/tasks/T09-v2-delivery-modes.md` Done notes): `DeliveryMode` setting (**Live default**, owner's choice; PasteOnStop opt-in, beam 4 with hotwords, pipeline once on stop), `POST_ROLL` 250 ms, `prev_text` for live chunks. Checked by: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (82 passed, 0 failed, 6 ignored), `pnpm lint`, `cargo test --release real_audio -- --ignored`, bench below. Owner voice-tested v0.1.3 on 2026-12-20 (Settings shows Live by default; dictated in Notepad in both modes) and reported "Tested, works".
- Bench WER, 110 clips (`FV_APP=1 cargo test --release --lib live_vs_whole -- --ignored --nocapture`): Live post-processed 10.06%, PasteOnStop post-processed 7.68%, whole-clip raw 8.43%.
- v0.1.2 (custom vocabulary, live-typing fixes) and v0.1.1 / v0.1.0 are published on GitHub Releases. Checked by: `gh release list`.
- Personal ASR baseline across 110 clips (`parakeet_v2`: 20.4% WER, 0.049 RTF, 279 ms median). Checked by: `bench/results/latest.md`.

## Not verified

- v0.1.3 details the owner's "works" did not cover explicitly: in-app release → text `total_ms`, Esc in PasteOnStop leaving zero characters, Beam-4 on "Puku"-type words.
- Release → text budget: decode at stop alone measured Live median 416 / p90 522 ms, PasteOnStop median 524 / p90 715 ms (22 clips, idle CPU), plus 250 ms post-roll: over the 400 ms target in both modes.
- History/SQLite save before insert (Zero-Lost-Dictation) is not implemented yet (`transcript_ready` has `id: 0`; T12).
- `bench/run.py` + `report.py` not re-run after T10/T09-v2; term accuracy (95% target) not measured.

## Problems right now

- `ai_prompts_001` and `ai_prompts_002` in `bench/recordings/` contain free-form speech instead of the prompt reference text. Re-record with `uv run record.py --only ai_prompts_001,ai_prompts_002`.
- Settings window shows "Loadingâ€¦" (mojibake in `app/src/windows/Settings.tsx`) while loading.

## Files needed

- `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`
- `docs/tasks/T09-v2-delivery-modes.md` (Done notes, measurements)
- `docs/tasks/T17-fullstop-punctuation-control.md`
