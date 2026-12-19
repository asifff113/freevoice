# T02: Eval lab, part 2: run every engine and score it

**Depends on:** T01. **Suggested AI:** Gemini or DeepSeek (a strong model to review the WER normalization).
**Files:** `bench/run.py`, `bench/report.py`, `bench/engines/*.py`, `bench/results/`

## Goal
One command scores every engine on the user's recordings and writes a scoreboard, so model choices are based on
data from the user's own voice.

## Engines (one adapter file each, same interface)
```python
class Engine:
    name: str
    def load(self) -> None: ...
    def transcribe(self, wav_path: str) -> str: ...
```
- `parakeet_v2.py` / `parakeet_v3.py`: via `sherpa-onnx` Python package with the same int8 ONNX files the app
  will use (this matters: we score exactly what ships).
- `whisper_turbo.py`: `faster-whisper`, model `large-v3-turbo`, CUDA if available.
- `qwen3_asr.py`, `canary_qwen.py`: via their official Hugging Face instructions, GPU. Optional, skip if they fail
  to install, but report the reason.
- `elevenlabs.py`: ElevenLabs Speech-to-Text API (Scribe), key from env var `ELEVENLABS_API_KEY`. Skip if unset.
- `manual.py`: reads hand-made results from `results/manual/<engine>/<id>.txt`. Used for **Windows Voice Typing**:
  the user plays/reads each prompt with Win+H open and pastes the output. `report.py --make-manual-template`
  creates the empty files.

## Scoring
- WER with `jiwer`, after normalization: lowercase, remove punctuation, normalize numbers ("25" = "twenty five"),
  common contractions ("don't" = "do not"). Also report **raw WER** (no normalization), because punctuation and
  casing matter for dictation.
- **Term accuracy:** for each tech term in the reference, was it spelled exactly right (case-insensitive)?
- Speed: total processing time, **real-time factor**, and median latency per clip.
- Per-file results to `results/<date>/<engine>.csv`; summary to `results/latest.md` (a table sorted by WER, plus
  the 20 worst errors per engine side by side with the reference).

## Acceptance criteria
- [x] `uv run run.py --engines parakeet_v2,whisper_turbo` works end to end
- [x] Engines that fail to install are skipped with a clear message; the run continues
- [x] `results/latest.md` shows WER, raw WER, term accuracy, RTF, median latency
- [x] Normalization has unit tests (`pytest`)

## Questions

## Done notes
Built by Opus 5.5, 2026-12-19.

**Files:** `bench/run.py`, `bench/report.py`, `bench/scoring.py`, `bench/dataset.py`, `bench/terms.txt` (60 terms),
`bench/engines/{__init__,download,sherpa_parakeet,whisper_turbo,elevenlabs,qwen3_asr,canary_qwen,manual}.py`,
`bench/tests/test_scoring.py`, `bench/tests/test_manual_and_report.py` (41 tests total, all passing).
New dependencies: sherpa-onnx, faster-whisper, jiwer, whisper-normalizer, requests. Optional `gpu` group
(cuBLAS + cuDNN for Whisper on the GPU).

**How scoring works**
- WER uses Whisper's English normalizer (the one the Open ASR leaderboard uses) plus extra rules for
  contractions ("don't" = "do not"), times ("7:45") and "p.m." = "PM". Corpus-level WER (total errors / total words).
- Raw WER: case-sensitive. Punctuation marks count as tokens, and dotted/hyphenated words stay whole
  ("Next.js", "sherpa-onnx"). This is the "what you see when dictating" number.
- Term accuracy: terms from `terms.txt`, exact spelling, case-insensitive, counted per occurrence.
- Latency: one untimed warm-up call per engine, then per-file wall time with the model loaded.
- **Fair comparison:** `latest.md` takes the newest result of every engine across runs, and scores all
  engines only on the recordings that **every** engine finished. Engines can therefore be run on different
  days and still be compared.

**Deviations from the ticket**
- Manual results are one sheet per engine (`results/manual/<name>.txt`, blocks with REF:/OUT:) instead of one
  file per id. This is much easier to fill in by dictating into one Notepad file. Windows Voice Typing results
  are a separate live take, not the same audio; the report says so.
- Results folder per run is `results/<date_time>/` (not just the date), so runs on the same day don't
  overwrite each other.
- `results/` and `models/` are git-ignored (transcripts of your speech; large models).

**Verified (18 synthetic TTS clips + the user's real recordings)**
- parakeet_v2 (sherpa-onnx int8, CPU, 4 threads): RTF 0.045, median 199 ms per ~5 s clip. 8 threads gave the
  same speed; 16 threads was 3× slower (hybrid P/E cores). **Keep 4 threads as the app default.**
- whisper_turbo (faster-whisper): ran on **CPU int8**, because CUDA failed (cuBLAS/cuDNN DLLs not installed).
  RTF 0.89, median 4.2 s per clip. The `gpu` group should fix this but is **not verified**.
- Skip messages checked for: elevenlabs (no key), qwen3_asr (no torch), manual (no sheet).
- Bug found and fixed: faster-whisper's own decoder (PyAV) crashes with the installed `av` version, so
  audio is now passed as samples.

**Not verified:** elevenlabs (needs an API key; model id `scribe_v2` taken from docs), qwen3_asr and canary_qwen
(written from official READMEs, need PyTorch + GPU setup), the Whisper GPU path.

**First real results (user's 110 recordings, 13.4 min, 2026-12-19).** Two recordings (ai_prompts_001/002) hold
free speech instead of the prompt and must be re-recorded; the report now flags such files. Excluding them (108 files):

| Engine | WER | Raw WER | Term accuracy | Median latency (CPU) |
|---|---|---|---|---|
| parakeet_v2 | 7.5% | 10.9% | 65.3% | 279 ms |
| whisper_turbo | 7.3% | 14.3% | 66.7% | 4776 ms |

Same accuracy, Parakeet is ~17× faster and has better punctuation/case. **Decision: keep Parakeet v2 as the default.**
The weak spot is tech terms (~65%): Opus→"Opa's", DeepSeek→"Deep Secret", Tauri→"tower", ElevenLabs→"11 laps".
This is the job of T06 hotwords and the T10 dictionary.

**Finding for T06/T09:** Parakeet at RTF ~0.045 means 15 s of speech takes ~0.7 s on CPU, which misses the 400 ms
target if transcribed after release. T09's segment-while-talking is therefore required, not optional, or T14
must move the encoder to the GPU.
