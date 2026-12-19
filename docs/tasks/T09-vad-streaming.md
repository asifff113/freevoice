# T09: VAD and segment-while-talking

**Depends on:** T08. **Suggested AI:** Opus 4.8. **Files:** `app/src-tauri/src/vad/`, `controller.rs`

## Goal
Long dictations feel instant: transcribe finished segments in the background while the user is still talking.

## Details
- Silero VAD (sherpa-onnx) on the 16 kHz stream during recording.
- A segment ends at a pause ≥ 300 ms (setting) or is force-cut at 25 s at the quietest 100 ms of the last 3 s.
  Keep 150 ms of padding on each side.
- Each finished segment goes to a single background transcription worker (in order). On release, only the last
  segment is left to transcribe. Join with single spaces; pass the previous segment's text as `prev_text`.
- Drop segments with no speech (stops "Thank you." style hallucinations on silence, mainly for Whisper).
- Compare: on the bench set, VAD-segmented transcription must not be worse than whole-clip transcription
  (WER within +0.3 points). Add a mode to `bench/run.py` or a Rust test binary to check this.

## Acceptance criteria
- [ ] 60 s dictation: release → text ≤ 500 ms
- [ ] WER on bench set not worse than whole-clip by more than 0.3 points (numbers in Done notes)
- [ ] Silence-only recording inserts nothing

## Questions

## Done notes
