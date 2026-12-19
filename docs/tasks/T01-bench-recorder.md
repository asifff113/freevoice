# T01: Eval lab, part 1: record your own test set

**Depends on:** T00 (only Python + uv). **Suggested AI:** Gemini or DeepSeek.
**Files:** `bench/pyproject.toml`, `bench/record.py`, `bench/prompts/*.txt`, `bench/.gitignore`

## Goal
A tiny script that shows a sentence, records you reading it, and saves `recordings/<id>.wav` (16 kHz mono 16-bit)
plus `recordings/<id>.txt` (the exact reference text). This is the test set every engine gets scored on.

## Details
- `uv` project, deps: `sounddevice`, `soundfile`, `numpy`, `rich`.
- `prompts/` contains three files, one sentence or short paragraph per line:
  - `ai_prompts.txt`: 60 lines in the style the user really talks to AI tools, e.g.
    "Refactor the auth middleware so it uses the new session token and add unit tests for the expiry case."
    Mix short (5 words) and long (60+ words) items. Include code-ish speech: file names, "dot env", "npm run dev".
  - `tech_terms.txt`: 30 lines that each contain hard words: Claude, Opus, Sonnet, Gemini, DeepSeek, Tauri,
    Rust, pnpm, Vercel, GitHub, PowerShell, JSON, API, OAuth, Kubernetes, PostgreSQL, TypeScript, React,
    Next.js, WebView2, ONNX, Hugging Face, Parakeet, Whisper, ElevenLabs, localhost, async, regex.
  - `everyday.txt`: 20 normal sentences (emails, messages, notes), with numbers, dates and names.
- `record.py`: Enter to start, Enter to stop (or press R to redo, S to skip). Shows the level meter and warns on
  clipping or very low volume. Resumes where you left off. Option `--free` records free speech with no prompt;
  the user writes the reference text afterwards in the `.txt` file.
- Also save `recordings/meta.csv`: id, prompt file, duration, mic name, date.
- `recordings/` is git-ignored (it is your voice).

## Acceptance criteria
- [x] `uv run record.py` records and saves correct 16 kHz mono WAV + TXT pairs
- [ ] Redo, skip and resume work (logic done and partly tested; the interactive key loop needs one manual run by the user)
- [x] 110 prompt lines written in the three files
- [x] `recordings/` is in `.gitignore`

## Questions

## Done notes
Built by Opus 5.5, 2026-12-19.

**Files:** `bench/pyproject.toml`, `bench/.gitignore`, `bench/record.py` (CLI, mic, keyboard),
`bench/recorder_core.py` (pure helpers), `bench/prompts/{ai_prompts,tech_terms,everyday}.txt` (60/30/20),
`bench/tests/test_recorder_core.py` (16 tests, all passing).

**Behaviour:**
- Mic stream stays open for the whole session. 300 ms pre-roll and 300 ms post-roll, so the first and last
  words are never cut. Records at the device's native rate, converts to 16 kHz mono with `soxr` (HQ).
- Keys: Enter start/stop, Esc cancel, then Enter save / R redo / P play back / S skip / Q quit.
- Resume = prompts whose WAV exists are skipped. Skipped ids go to `recordings/skipped.txt`
  (`--retry-skipped` to revisit). `--only id1,id2` re-records specific ids and replaces their meta row.
- `--free` saves `free_nnn.wav` with an empty `.txt` and lists the files to fill in afterwards.
  **T02 must skip recordings whose .txt is empty.**
- After each take: duration, peak, speech level, plus warnings for clipping, too quiet, no speech, very short,
  and audio buffer overflows.
- `meta.csv` columns: id, prompt_file, duration_s, mic, date, peak_dbfs, speech_rms_dbfs, warnings.

**Deviations:** added the `soxr` dependency (resampling) and the `pytest` dev dependency, which the ticket
didn't list.

**Reference text convention (important for T02):** each prompt line is what the text should look like when
*typed* (".env", "pnpm", "3 PM", "$249.99"), not how it sounds. So WER measures the whole pipeline, including
later formatting work (T10), not only the raw model. Ids are line positions: only append new prompts at the
end of a file.

**Verified:** unit tests; a real 2 s capture from the Realtek mic (MME, 44.1 kHz) saved as a valid 16 kHz mono
PCM_16 WAV of 2.58 s (pre-roll + 2 s + post-roll); save, skip and meta writing with a fake mic.
The test capture peaked at -67 dBFS (nobody was speaking, or the mic gain is very low). If real speech also
shows "too quiet", raise the mic level in Windows Sound settings.

**Not verified:** the interactive keyboard loop (it needs a real console).
