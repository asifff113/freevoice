# T05: Microphone capture, resampling, level meter

**Depends on:** T03. **Suggested AI:** Opus 4.8 / Sonnet. **Files:** `app/src-tauri/src/audio/`

## Goal
Low-latency mic capture that delivers clean 16 kHz mono `f32` audio, without ever blocking the audio thread.

## Details
- `cpal` (WASAPI). `list_mics()` returns id + name; default = system default device. Survive the device being
  unplugged (emit `error`, fall back to the default device).
- **Pre-roll:** keep the stream open while the app runs (setting `keep_mic_warm`, default **on**) and keep the
  last 300 ms in a ring buffer, so the first word is never cut off when you start talking right as you press
  the key. If keep-warm is off, open the stream on key-down (accept ~100 ms startup).
  Note: keep-warm shows the Windows "mic in use" indicator; that is why it is a setting.
- Audio callback: convert to f32, push into `ringbuf` SPSC buffer. Nothing else.
- Worker thread: downmix to mono, resample to 16 kHz with `rubato` (sinc, good quality), hand chunks of 20 ms to
  the consumer (`crossbeam_channel`).
- Level meter: RMS in dBFS every 50 ms → `mic_level` event. Flag clipping (> -1 dBFS) and too-quiet (< -45 dBFS
  average while speaking).
- Gain normalization of the finished clip: peak normalize to -3 dBFS, max gain +20 dB.
- `test_mic()` command: records 3 s and returns the level stats.

## Acceptance criteria
- [ ] Records from default and a chosen mic; unplugging does not crash
- [ ] First word not cut off when speaking immediately on key press (keep-warm on)
- [ ] Saved debug WAV (DEBUG build only) sounds correct at 16 kHz
- [ ] Audio callback does no allocation and takes no locks (code review)
- [ ] Unit tests for downmix + resample length and normalization

## Questions

## Done notes
