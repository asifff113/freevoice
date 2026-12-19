# T11: Overlay and Settings UI

**Depends on:** T08. **Suggested AI:** Gemini. **Files:** `app/src/` (React), small Rust command additions only.

## Goal
A calm, minimal UI: the overlay pill while dictating, and one Settings window.

## Overlay (240×56, bottom-center, never takes focus)
- Recording: red dot + live waveform/level bars from `mic_level`; turns amber on clipping, shows "Speak louder"
  when too quiet.
- Finishing: small spinner. Error: short message for 3 s.
- Fade in/out ≤ 120 ms. Respects Windows dark/light mode.

## Settings (tabs)
- **General:** hotkey picker (press the keys to set), hold/toggle, start with Windows, keep mic warm.
- **Microphone:** device list, "Test mic" with level result and playback.
- **Model:** installed models, download with progress bar, size, which is active, threads, unload after N min.
- **Dictionary:** editable table (from, to, nearby words), import/export JSON, "test it" box that runs the
  pipeline on typed text.
- **Output:** paste/type mode, trailing space, spoken commands on/off, remove fillers on/off.
- **AI cleanup:** off/local/cloud (T13 fills this in; show disabled for now).
- Save immediately on change (debounced). No external UI kit heavier than ~50 KB gzipped; plain CSS or
  Tailwind is fine.

## Acceptance criteria
- [ ] All settings round-trip and take effect without restarting
- [ ] Overlay never steals focus from the app you are typing in (test in Chrome and VS Code)
- [ ] Looks right in light and dark mode at 100% and 150% display scaling

## Questions

## Done notes
