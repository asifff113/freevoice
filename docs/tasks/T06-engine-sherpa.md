# T06: Speech engine (sherpa-onnx) and model manager

**Depends on:** T03 (and T02 results, to confirm the default model). **Suggested AI:** Opus 4.8 / Sonnet.
**Files:** `app/src-tauri/src/engine/`

## Goal
Implement `SttEngine` with sherpa-onnx for Parakeet TDT 0.6B v2 int8 (default), plus a model downloader.

## Details
- Use the `sherpa-onnx` Rust crate (offline recognizer, NeMo transducer config). If the crate cannot do
  something we need (e.g. hotwords for this model), write it in Questions before working around it.
- Models from the official sherpa-onnx releases / Hugging Face (`sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`).
  Store in `%LOCALAPPDATA%\FreeVoice\models\<id>\`. A `models.json` registry in the code lists id, display name,
  URL, size, SHA-256, language, needs_gpu.
- `download_model(id)`: streamed download with `reqwest`, resumable, emits `model_download_progress`,
  verifies SHA-256, extracts, then atomically renames the folder into place.
- First run with no model: Settings shows "Download speech model (650 MB)". No silent downloads.
- `load()` lazy on first dictation and also pre-warmed in the background 2 s after app start if a model exists.
  `unload()` after `unload_after_minutes` idle. Threads: `num_threads = 4` by default (setting).
- Hotwords: pass `EngineCtx.hotwords` using sherpa-onnx's hotword / contextual biasing when the model supports it;
  otherwise ignore (post-processing still fixes them).
- Also register `whisper-large-v3-turbo` (int8 ONNX) as a second engine option, same trait.
- Returns word timestamps when the model provides them.

## Acceptance criteria
- [ ] Download, verify, load, transcribe a test WAV, unload, all work
- [ ] 15 s clip transcribed in ≤ 300 ms on CPU on the dev machine (write the number in Done notes)
- [ ] Output on 10 bench recordings matches `bench` Parakeet output exactly (same model, same files)
- [ ] Hotwords visibly change output for at least one tech-term recording, or the reason they can't is documented

## Questions

## Done notes
