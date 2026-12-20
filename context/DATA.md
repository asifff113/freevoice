# Data: Personal Voice Evaluation Benchmark (`bench/`)

## Source

- **Where it came from:** Recorded locally by the project owner via `bench/record.py` (`2026-12-19`), reading prompts from `bench/prompts/` (`ai_prompts`, `tech_terms`, `everyday`) plus technical vocabulary targets in `bench/terms.txt`.
- **Where it is stored:** `bench/recordings/` (raw `.wav` + reference `.txt` pairs; git-ignored) and scored outputs in `bench/results/` (`latest.md` and timestamped run folders; git-ignored). Raw `.wav` recordings are read-only once captured.
- **Licence and privacy:** Private personal voice biometric data. **Never** commit `bench/recordings/` to Git, upload to public servers, or paste personal free-form transcripts into shared files unless explicitly approved.
- **Size:** **110 recordings** in the `2026-12-19_150350` baseline (`bench/results/latest.md`), covering **72 target technical term occurrences** from `bench/terms.txt`. One sample is one 16 kHz mono WAV utterance paired with its expected reference transcript `.txt`.

## Columns (`bench/results/YYYY-MM-DD_HHMMSS/scores.csv` & `latest.md`)

| Column | Type | Meaning and unit | Missing | Watch out for |
| --- | --- | --- | --- | --- |
| `id` | string | Prompt set + index (`ai_prompts_001`, `tech_terms_014`, `everyday_007`) | 0% | Two prompt IDs currently hold mismatched free speech (see Known problems) |
| `engine` | string | Engine adapter ID (`parakeet_v2`, `whisper_turbo`, etc.) | 0% | Check `RTF` alongside `WER`; CPU Whisper is 17x slower |
| `wer` | float | Normalized Word Error Rate (ratio / %; ignores case, punctuation, fillers, number format) | 0% | Values above 100% indicate audio/reference mismatch on short prompts |
| `raw_wer` | float | Dictation-ready WER where casing and punctuation count | 0% | Primary metric affected by `T10` `format.rs` and `commands.rs` |
| `term_acc` | float | Exact-spelling hit rate on terms in `bench/terms.txt` (%) | 0% | Target is **95% or higher** across all 72 occurrences |
| `rtf` / `ms` | float / int | Real-time factor (`proc_s / audio_s`) and per-clip decode latency in milliseconds | 0% | Measured with model warm; budget is RTF at most 0.05 on CPU |

## Known problems

- **Corrupted / mismatched takes (`ai_prompts_001`, `ai_prompts_002`):** Flagged automatically in `bench/results/latest.md` — both recordings contain ~60–100 words of unscripted free speech saved under 8–9 word prompt IDs, producing `875%–1444%` WER on every engine and inflating aggregate `parakeet_v2` WER to `20.4%` (whereas `everyday` is `5.8%` and `tech_terms` is `13.9%`).
- **Fix:** Re-record those two clips with `Set-Location bench; uv run record.py --only ai_prompts_001,ai_prompts_002` (or move the free-form WAVs into a separate hand-transcribed `freeform_*` set).

## Cleaning & scoring steps

1. `bench/record.py`: captures 16 kHz mono WAVs paired with prompt `.txt` files in `bench/recordings/`.
2. `bench/run.py`: runs each engine adapter in `bench/engines/` over all recordings and writes raw predictions + timings to `bench/results/YYYY-MM-DD_HHMMSS/`.
3. `bench/report.py`: computes normalized WER, Raw WER, term accuracy (`bench/scoring.py`), RTF, and median latency, writing `bench/results/latest.md`.

## Evaluation & anti-overfitting split rules

- **Rule:** Built-in vocabulary (`defaults.rs`) and phonetic/formatting algorithms (`phonetic.rs`, `format.rs`) must represent generalizable AI/developer terminology and deterministic linguistic rules — **never** write prompt-specific string hacks that memorize full sentences from `bench/prompts/`.
- **Leakage risks:** Context triggers (`require_nearby`) must use general domain words (`model`, `ai`, `rust`, `api`), not arbitrary words copied from a single benchmark sentence.
- **Regression check:** Re-run `bench/run.py` and `bench/report.py` after `T10` and `T09-v2` to verify zero WER or latency regressions.
