# T15: Installer, auto-start, updates

**Depends on:** T11. **Suggested AI:** Sonnet. **Files:** `app/src-tauri/tauri.conf.json`, CI config

## Goal
A small installer anyone can run, that starts with Windows and can update itself.

## Details
- NSIS installer via Tauri bundler, per-user install (no admin needed). WebView2 bootstrapper mode
  `downloadBootstrapper`.
- Release profile: `lto = true`, `codegen-units = 1`, `opt-level = "s"` for the app crate (keep ONNX runtime as
  shipped), `strip = true`, `panic = "abort"`.
- Start with Windows: `tauri-plugin-autostart`, starts minimized to tray.
- Updates: `tauri-plugin-updater` with a signing key, update feed from GitHub Releases. Ask before updating.
- GitHub Actions workflow: build on `windows-latest`, run tests, upload installer, fail if installer > 20 MB.
- Uninstall removes the app; asks whether to also delete models and history.

## Acceptance criteria
- [ ] Clean Windows 11 VM: install, first-run model download, dictate, uninstall all work without admin
- [ ] Installer size in Done notes (≤ 20 MB)
- [ ] Update from version 0.1.0 to 0.1.1 works

## Questions

## Done notes
