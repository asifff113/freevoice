# T11: Polished Settings UI (Hotkey Recorder, Mic Tester & Pipeline Preview)

**Depends on:** T10, T09-v2.
**Assigned Builder Model:** **Puku Model** (in Puku AI) or **Gemini Helium**.
**Files:**
- `app/src/windows/Settings.tsx`
- `app/src/windows/Overlay.tsx`
- `app/src/api.ts`
- `app/src/styles.css`
- `app/src-tauri/src/ipc.rs` (only adding optional pure preview command `preview_pipeline(text)` if needed, without breaking any existing §5 commands)

## What Already Exists (Do Not Break)
- `Overlay.tsx` already implements the 100×26 translucent voice-wave canvas pill above the taskbar (`WS_EX_NOACTIVATE`, click-through). Keep its compact size and smooth 32 ms wave scrolling intact.
- `Settings.tsx` currently has a single-column form with Hotkey, Mode, Auto-stop after silence (`T16`), Insert mode, Delivery mode (`T09-v2`), My words + Built-in pack (`T10`), Replacements, Speech model, Threads, Unload minutes, Keep mic warm, and Start with Windows.
- `list_mics` and `test_mic` Tauri commands **already exist in Rust** (`ipc.rs` / `api.ts`) but are not wired into `Settings.tsx` yet!

## Goal
Turn `Settings.tsx` into a clean, fast, zero-bloat tabbed interface (plain CSS, no heavy UI library, dark & light mode aware) so every existing backend capability is accessible without editing JSON or typing key names by hand.

## Specification

### 1. Clean Tabbed Layout in `Settings.tsx`
Organize settings into four crisp tabs (with automatic debounced save or explicit status pill `"Saved ✓"`):
1. **General & Hotkey:**
   - **Interactive Hotkey Recorder:** button `"Click and press keys…"` that captures key combinations (`Win`, `Ctrl`, `Shift`, `Alt` + key, or modifier-only / function key) and formats them cleanly (`"Win+Space"`, `"Ctrl+Shift+Space"`, `"F8"`), plus manual fallback edit.
   - Hotkey Mode (`Hold` vs `Toggle`), Auto-stop after silence (`1 / 2 / 3 / 5 min / Off`), Start with Windows.
2. **Microphone:**
   - Device `<select>` populated from `api.listMics()` (`null` = `"System default microphone"` + each `MicInfo`), Keep microphone ready (`keep_mic_warm`).
   - **"Test Microphone (3 s)"** button calling `api.testMic()`, displaying peak dBFS, speech RMS dBFS, and clear green/amber badges for `"Good level"`, `"Too quiet — raise mic volume"`, or `"Clipping — lower mic volume"`.
3. **Vocabulary & Output:**
   - Delivery Mode (`Paste when finished (recommended)` vs `Live while speaking`), Insert Mode (`Paste` vs `Type`), Trailing space, Spoken commands, Remove fillers, Built-in AI & developer vocabulary (`default_pack_on`).
   - **My Words** & **Replacements** editors (preserving any `require_nearby` rules).
   - **"Test Pipeline" box** (optional `preview_pipeline` command or client preview): type raw ASR text like `"Four point eight and deep sick flush"` and see the cleaned output live!
4. **Model & Performance:**
   - Installed models list (`api.listModels()`) with installed status badge, CPU threads (`1–32`), and Unload after idle minutes (`0 = keep loaded`).

### 2. Overlay Subtle Clipping Hint (`Overlay.tsx`)
- Keep the 100×26 pill dimensions and non-activating behavior unchanged; when incoming `mic_level.rms > -1.5` dBFS (clipping), tint the wave gradient warm amber so the user sees clipping peripherally without stealing focus.

## Acceptance criteria
- [ ] All settings (including `mic_id`, `auto_stop_silence_secs`, `delivery_mode`, `default_pack_on`, `vocabulary`, `dictionary`) round-trip and take effect without restarting
- [ ] Interactive hotkey recorder formats key combos into valid `HotkeySpec` strings accepted by Rust validation
- [ ] Microphone dropdown and 3-second `"Test Microphone"` diagnostics work end to end
- [ ] Overlay remains `100×26`, never steals focus, and respects light/dark mode in Settings at 100% and 150% DPI scaling
- [ ] `pnpm lint` (`tsc --noEmit && eslint .`) and `cargo test` pass with zero warnings

## Questions

## Done notes

### 2026-12-19 (Phase 1 — already in repo): Voice-wave pill (`Overlay.tsx`)
- Built 100×26 bottom-center translucent canvas voice-wave pill (`20` bars, 32 ms step queue, non-activating `WS_EX_NOACTIVATE` + click-through).
