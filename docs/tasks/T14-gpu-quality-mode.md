# T14: GPU acceleration and "Quality mode"

**Depends on:** T06, T02 results. **Suggested AI:** Opus 4.8. **Files:** `app/src-tauri/src/engine/`

## Goal
Use the RTX 4070 when it helps, and offer a bigger, more accurate model only if the benchmark proves it's better
on the user's voice.

## Details
- Add an execution provider setting: CPU (default) / DirectML (any GPU, small download) / CUDA (NVIDIA, needs
  CUDA + cuDNN DLLs, large; download on demand, never bundled in the installer).
- Measure each on the bench set; keep CPU as default unless GPU is clearly faster end-to-end including warm-up.
- **Quality mode:** if T02 shows a model (e.g. Whisper large-v3-turbo, Qwen3-ASR, Canary-Qwen, Nemotron) beats
  the default by ≥ 1 WER point on the user's recordings, add it as a selectable engine. If it cannot run through
  sherpa-onnx/ONNX, write a design note in Questions first (a separate process is the fallback; no Python in the
  app).
- Option: "Quality mode for long dictations only" (> 20 s), default engine for short ones.

## Acceptance criteria
- [ ] Provider switch works without restart; falls back to CPU with a message if the GPU provider fails
- [ ] Bench table with speed and WER per provider/model in Done notes
- [ ] Installer size still ≤ 20 MB

## Questions

## Done notes
