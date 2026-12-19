# T03: Tauri app scaffold, tray and settings skeleton

**Depends on:** T00. **Suggested AI:** Sonnet (Rust side) + Gemini (UI side), or one of them for both.
**Files:** everything under `app/`

## Goal
An empty but correctly structured Tauri 2 app that lives in the system tray, with the module folders and the
contracts from ARCHITECTURE.md §5 stubbed out, so later tickets can be built in parallel.

## Details
- `pnpm create tauri-app` with React + TypeScript + Vite, app name `FreeVoice`, identifier `com.freevoice.app`.
- Create every Rust module in ARCHITECTURE.md §3 with the exact trait/struct/function signatures from §5,
  bodies `todo!()` or a minimal fake (e.g. a `FakeEngine` returning "hello world").
- Tray icon with menu: Settings, History, Quit. No main window on startup (windows are opened from the tray).
- Windows: `settings` (600×700), `history` (700×600), `overlay` (240×56, transparent, no decorations,
  always on top, skip taskbar, not focusable, bottom-center of the primary screen, hidden by default).
- `settings.rs`: load/save `%APPDATA%\FreeVoice\settings.json` with defaults; `get_settings` / `save_settings`
  commands wired. Settings struct: hotkey, hotkey_mode (hold|toggle), mic_id, model_id, insert_mode,
  add_trailing_space, commands_on, remove_fillers, dictionary, llm (off by default), unload_after_minutes,
  start_with_windows.
- `tracing` logs to `%APPDATA%\FreeVoice\logs\` (daily rotation, keep 7).
- Single instance (`tauri-plugin-single-instance`).

## Acceptance criteria
- [x] `cargo tauri dev` starts with only a tray icon; tray menu opens Settings/History windows; Quit works
      (tray icon, left click → Settings and save confirmed by the user; History/Quit via right-click menu
      not yet confirmed by the user)
- [x] All modules and contracts from §5 exist and compile
- [x] Settings round-trip to JSON on disk
- [x] Release build `cargo tauri build` produces an installer; note its size in Done notes
- [x] fmt, clippy, lint pass

## Questions

## Done notes
Built by Opus 5.5, 2026-12-19.

**Rust (`app/src-tauri/src/`):** every module from ARCHITECTURE §3 exists. Contracts from §5 are in place:
`engine::{AudioClip, EngineCtx, Transcript, Word, SttEngine}` plus `FakeEngine` ("hello world");
`postprocess::{PostCtx, LlmConfig, run_pipeline (passthrough), run_llm}`; `output::inserter::{InsertMode, insert_text}`;
`controller::DictationState`. Commands for later tickets return `"not implemented yet (T0x)"`.
Extra files, not listed in §3:
- `ipc.rs`: commands, event names and payloads, `AppState`
- `logging.rs`
- `tray.rs`
- `windows.rs`

**Implemented for real:**
- `settings.rs`: defaults, validation, atomic save, and recovery from a broken file (it is renamed to
  `settings.json.bak`, and defaults are used).
- Logging: `%APPDATA%\FreeVoice\logs\freevoice.<date>.log`, daily rotation, 7 files kept, `FREEVOICE_LOG` env filter.
- Single instance: a second launch opens Settings.
- Tray: left click opens Settings; right click shows Settings / History / Quit.
- Closing the last window doesn't quit the app (only Quit does).

**Frontend:** one React bundle; the window label picks Settings / History / Overlay.
- `src/api.ts` has typed wrappers for every command and event. Keep it in sync with `settings.rs` and `ipc.rs`.
- Settings is a minimal form (the full UI is T11). History is a placeholder (T12).
- The overlay is a pill that follows `state_changed`.
- ESLint (typescript-eslint + react-hooks) was added; `pnpm lint` = `tsc --noEmit && eslint .`.

**Deviations from the ticket:**
- **Settings and History windows are created on demand and destroyed on close**, instead of being created
  hidden at startup. Each WebView2 window costs memory; only the overlay is created up front, hidden, so it
  can appear instantly.
- **Added the `show_window(label)` command** (Settings ⇄ History buttons). The user couldn't find History,
  because the tray right-click menu is easy to miss. It is async on purpose: creating a window from a sync
  command can deadlock on Windows. It was added to ARCHITECTURE §5.
- **`edition = "2021"`** (the template used 2024; AGENTS.md says 2021).
- **The crate is renamed `freevoice` / `freevoice_lib`.**
- **Bundle target is NSIS only, per-user install.** The opener plugin was removed.
- **Release profile `opt-level = "s"`**, plus LTO, strip, `panic = abort`.

**Numbers:**
| What | Value |
|---|---|
| Installer | **1.45 MB** (`FreeVoice_0.1.0_x64-setup.exe`) |
| Release exe | 4.1 MB |
| Main process RAM after start (debug build) | 43 MB |
| Start-up to tray | ~0.4 s |

The RAM figure doesn't count the WebView2 helper processes.

**Tests:** 10 Rust unit tests: settings round trip / partial file / broken file / validation / enum JSON
shape, fake engine, model registry, event payload shape, passthrough pipeline.

**Left for later tickets:**
- **Overlay focus (T11):** the overlay uses `focus: false`, which only skips focus when it's shown. It may
  still take focus when clicked; T11 must make it truly non-activating (WS_EX_NOACTIVATE).
- **App and tray icons (T11/T15):** still the Tauri default logo.
- **Start with Windows (T15):** the setting is saved but does nothing yet.
