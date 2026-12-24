# Current state

**Updated:** 2026-12-24 by Claude Opus 5.6 (Lead) on branch `main`

## Next step

Owner voice-tests v0.1.7 (dictate, History, Fix a word, dictate again; Esc in the middle). Then pick the next ticket: **T17** (`docs/tasks/T17-fullstop-punctuation-control.md`, full-stop control; a broken partial attempt sits in `git stash` — do not apply blindly), or other tickets from `docs/tasks/`.

## In progress

- Nothing half-done in the working tree. Two stashes (`partial T17 WIP`, `partial T17 WIP 2`) hold a non-compiling earlier T17 attempt; leave them unless working on T17.

## Done and checked

- **v0.1.7 / T12 history + learning**: every dictation saved to `history.db` while speaking and before insertion; "Fix a word" with confirmation. Checked: fmt, clippy, test (107/0/11), lint, real_audio, built app driven with a separate data folder. Live release -> decoded 367 ms (376 ms before, 22 clips), save 0.14 ms, app idle 48 MB (203 MB with WebView2), installer 7.03 MiB.
- **v0.1.6 / T22**: "g file" -> "zip file" sound-alike (the owner's "zip"), live typing holds a one-letter opener. Checked: fmt, clippy, test (88/0/9), lint. Owner confirmed "zip file" by voice on 2026-12-24.
- **v0.1.5 / T21 release latency** (`docs/tasks/T21-release-latency.md` Done notes): settle + trim + head decode + adaptive post-roll. Live r2t 665 → 457 ms median (110 clips), Paste 721 → 518 ms. POST_ROLL stays at 250 ms (trailing-audio experiment: 61/110 clips lose words at 200 ms). Adaptive path uses 80 ms when VAD reports silence ≥ 200 ms before release. WER unchanged: Live 10.06%, Paste 7.68% (110-clip `live_vs_whole`). Lag improved: 0.60 s (was 0.81 s). v0.1.5 corrects v0.1.4 (which shipped POST_ROLL=200 ms and claimed 400 ms met). **400 ms not met** — needs faster decode (T14 GPU, 6 threads, or diagnosing 2× slowdown). Checked: fmt, clippy, test (87/0/9), lint, real_audio. **User voice-test pending.**
- **v0.1.3 / T09-v2 delivery modes**: `DeliveryMode` setting (**Live default**; PasteOnStop opt-in), `prev_text` for live chunks. Owner voice-tested on 2026-12-20.
- v0.1.7, v0.1.6, v0.1.5, v0.1.4, v0.1.3, v0.1.2, v0.1.1, v0.1.0 published on GitHub Releases.
- Personal ASR baseline across 110 clips (`parakeet_v2`: 20.4% WER, 0.049 RTF, 279 ms median).

## Not verified

- User voice-testing v0.1.5 in both delivery modes (especially trailing-word survival).
- Adaptive post-roll (80 ms path) only testable in live voice use, not bench clips.
- Paste-mode speculative decodes in bench sim only, not wired into production `tick()`.
- T12 by voice: saving during a dictation, Esc, unplugged mic, a learned fix on the next dictation, clipboard fallback with a real admin window, "Paste again".
- `bench/run.py` + `report.py` not re-run after T10/T09-v2; term accuracy (95% target) not measured.

## Problems right now

- `ai_prompts_001` and `ai_prompts_002` in `bench/recordings/` contain free-form speech instead of the prompt reference text. Re-record with `uv run record.py --only ai_prompts_001,ai_prompts_002`.
- ORT thread spinning: a 4-thread decode keeps ~10 cores busy (990% CPU). Not configurable via sherpa-onnx API.
- Machine decode speed is ~100 ms/s (was ~50 ms/s on 2026-12-19). Cause unknown (thermal? power plan? background?).

## Files needed

- `docs/ARCHITECTURE.md`, `docs/ROADMAP.md`
- `docs/tasks/T21-release-latency.md` (Done notes, measurements)
- `docs/tasks/T17-fullstop-punctuation-control.md`
