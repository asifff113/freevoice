# Current state

**Updated:** 2026-12-20 by Puku (DeepSeek-Flash) on branch `main`

## Next step

Publish `v0.1.2` (T10 post-processing) and start **Wave 2 (`T09-v2`)**: implement `docs/tasks/T09-v2-delivery-modes.md` (`PasteOnStop` default with Beam-4 hotwords, 250 ms `POST_ROLL`, `Live` `prev_text`), then ship `v0.1.3`.

## In progress

- `T10` (`docs/tasks/T10-postprocess.md`): implemented and all checks passing (`cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --lib` 70 passed / 0 failed, `pnpm lint`). Acceptance criteria ticked and `## Done notes` written. Version bumped to `0.1.2`.
- Partial `T17` edits (`dictation.rs`, `hotkey/ll_hook.rs`, `vad/silero.rs`) did not compile and were moved out of the working tree to a stash: `partial T17 WIP (out of T10 scope)`. Apply after `T09-v2` or hand to a builder with `docs/tasks/T17-fullstop-punctuation-control.md`.

## Done and checked

- `T10` post-processing pipeline: `defaults.rs` (~116 terms + sound-alike/context rules), `dictionary::apply_context`, `phonetic.rs` (vowel-invariant skeleton matcher), `commands.rs` (spoken commands + literal-prose guards), `format.rs` (fillers, stutters, decimals/units, spacing, `prev_text` casing), `default_pack_on` setting. Checked by: `cargo test --lib ` (70 passed, 0 failed), `pnpm lint`.
- `v0.1.1` silence auto-stop (`T16`), `Live` punctuation/breath decode fixes, GitHub Release (`83b441b`). Checked by: `gh release list`.
- `v0.1.0` tray app, `Win+Space` hook, `cpal` capture, Silero VAD, Parakeet TDT 0.6B v2 Beam-2 hotwords, waveform overlay (`6.43 MB` NSIS installer). Checked by: `12181eb`.
- Personal ASR baseline across 110 clips (`parakeet_v2`: 20.4% WER, 0.049 RTF, 279 ms median). Checked by: `bench/results/latest.md`.

## Not verified

- Post-`T10` `bench/run.py` + `bench/report.py` re-run: WER / term accuracy (`bench/terms.txt`, 95% target) not measured in this session.
- `T10` release-build `< 2 ms` pipeline benchmark (debug test passes; release path asserted in test but `cargo test --release` not run).
- `T17` (`docs/tasks/T17-fullstop-punctuation-control.md`) not implemented; earlier partial attempt is stashed.

## Problems right now

- `ai_prompts_001` and `ai_prompts_002` in `bench/recordings/` contain free-form speech instead of the prompt reference text (over 800% WER). Re-record with `uv run record.py --only ai_prompts_001,ai_prompts_002`.

## Files needed

- `docs/ARCHITECTURE.md`
- `docs/ROADMAP.md`
- `docs/tasks/T09-v2-delivery-modes.md`
- `docs/tasks/T17-fullstop-punctuation-control.md`
