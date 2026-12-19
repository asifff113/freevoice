# Rules for AI coding agents (Claude, Gemini, DeepSeek, Puku, anything else)

Read this whole file before you write code. Then read `docs/ARCHITECTURE.md` and the ticket you were given.

## Work one ticket at a time
- You are given **one** ticket from `docs/tasks/`. Do only that ticket. Do not "also fix" things in other modules.
- When the ticket is done, tick its acceptance criteria in the ticket file and add a short `## Done notes` section:
  what you built, files touched, anything surprising, anything left undone.
- If the ticket is impossible as written, or the architecture seems wrong, **stop and write the problem in the
  ticket's `## Questions` section** instead of inventing a different design.

## Do not break the contracts
- The Rust traits and the Tauri command/event names in `docs/ARCHITECTURE.md` §5 are contracts between tickets.
  Different AIs implement different sides of them. Do not rename or change them unless your ticket says so.
  If a change is truly needed, update ARCHITECTURE.md in the same change and say so in Done notes.

## Stack (do not swap)
- App: **Tauri 2**, Rust (stable, edition 2021) backend, **React + TypeScript + Vite** frontend, `pnpm`.
- Speech engine: **sherpa-onnx** (Rust bindings) running ONNX models. VAD: **Silero VAD** (via sherpa-onnx).
- Audio: `cpal` for capture, `rubato` for resampling.
- Eval lab: **Python 3.12+ with `uv`**, in `bench/` only. Python never ships inside the app.
- Do not add Electron, a Python runtime, Node at runtime, or a web server to the app.

## Code quality
- `cargo fmt`, `cargo clippy -- -D warnings`, and `pnpm lint` must pass.
- Every Rust module that has logic gets unit tests (`cargo test`). Post-processing rules must have table-driven tests.
- No `unwrap()` / `expect()` in non-test Rust code except at startup with a clear message. Use `anyhow` in app
  code and `thiserror` for module error types.
- Never block the audio callback thread: no allocation, no locks held for long, no I/O. Push samples to a
  lock-free ring buffer (`ringbuf`) and process elsewhere.
- Log with `tracing`. Never log transcript text at INFO or above (privacy); use DEBUG.

## Performance budget (check before you finish)
- Hotkey release → text inserted: ≤ 400 ms for 15 s of speech on the dev machine (i9-13900HX, CPU path).
- Idle RAM (model unloaded) ≤ 150 MB. Release binary + installer ≤ 20 MB, models excluded.
- If your change makes any of these worse, say so in Done notes with numbers.

## Privacy
- No network calls unless the user turned on a cloud feature in Settings. No telemetry. No analytics.
- API keys are stored in Windows Credential Manager (`keyring` crate), never in plain JSON settings.

## GitHub sync & releases (mandatory for every AI, model, chat, and IDE)
- **Never leave finished work only on local disk.** Every completed ticket or doc update must be committed and pushed to `origin/main` (`git push origin main`) once all checks pass.
- **Every user-facing change under `app/` or `scripts/setup-models.ps1` must publish a new GitHub Release** so any user downloading FreeVoice gets the latest installer immediately:
  1. Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (0 failures), and `pnpm lint` all pass.
  2. Bump the version in sync across `app/package.json`, `app/src-tauri/Cargo.toml`, and `app/src-tauri/tauri.conf.json` (patch `0.1.x` for fixes/small features, minor `0.x.0` for milestones).
  3. Build the release NSIS installer (`cd app; pnpm tauri build`) and verify `FreeVoice_<ver>_x64-setup.exe` is ≤ 20 MB.
  4. Commit, tag `v<ver>`, and push branch + tag: `git push origin main --tags`.
  5. Publish the GitHub Release as `Latest` (`gh release create v<ver> ... --title "FreeVoice v<ver>" --latest`) attaching **both** `FreeVoice_<ver>_x64-setup.exe` and `scripts/setup-models.ps1`, with release notes and SHA-256 checksums.
- Docs-only or `bench/`-only changes must still be committed and pushed to `origin/main`, without bumping the installer version.
