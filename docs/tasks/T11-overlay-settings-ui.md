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

### Voice-wave pill (2026-12-19, Opus; user request after testing)
- The overlay no longer shows transcript text (words are typed into the window live, see T09). It is a small
  pill (172×42) bottom-centre above the taskbar with a scrolling voice wave: 28 thin rounded bars, symmetric
  about the centre line, tapering toward the ends, blue → violet gradient on a dark translucent background.
  Silence is a flat row of dots. Finishing: the bars shimmer and the pill pulses. Error: the pill widens to
  show the short error text (the only text left).
- Drawn on a canvas (devicePixelRatio aware) from `mic_level` (now one per 32 ms of audio). Levels go into a
  small queue and the bars scroll at a fixed 32 ms step, so bursts after a decode don't make the wave jump;
  light smoothing; the animation loop only runs while recording/finishing.
- Overlay window 680×120 → 320×56 (tauri.conf.json); `html` is now transparent for the overlay too
  (`document.documentElement.dataset.window`), so no rectangle shows around the pill. `overlay.rs`
  no-activate / click-through behaviour unchanged.
- Files: `app/src/windows/Overlay.tsx`, `app/src/styles.css`, `app/src/main.tsx`, `app/src-tauri/tauri.conf.json`,
  doc comment in `overlay.rs`.
- After the user's test ("the wave blocks the view"): pill 100×26 with an 80×16 wave of 20 bars, background
  alpha 0.62, `OVERLAY_BOTTOM_GAP` 96 → 52 px (just above a 48 px taskbar, `windows.rs`).
- Not done from this ticket's spec: clipping/"speak louder" hints, light-mode variant (the pill is dark in both),
  150% scaling check. Not yet seen in the live app by me (the user tests it).
