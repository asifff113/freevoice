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
- [ ] `cargo tauri dev` starts with only a tray icon; tray menu opens Settings/History windows; Quit works
- [ ] All modules and contracts from §5 exist and compile
- [ ] Settings round-trip to JSON on disk
- [ ] Release build `cargo tauri build` produces an installer; note its size in Done notes
- [ ] fmt, clippy, lint pass

## Questions

## Done notes
