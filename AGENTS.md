# Instructions for AI agents (Claude, Gemini, Carbon, Helium, Hydrogen, DeepSeek, Puku, any IDE)

For every AI that works here, from any provider or IDE. Rules live here; goals live in `context/PROJECT.md`, live progress in `context/STATE.md`, decisions/dead ends in `context/DECISIONS.md`, benchmark dataset notes in `context/DATA.md`, and system contracts in `docs/ARCHITECTURE.md`.

## Every session

1. Read `context/PROJECT.md`, `context/STATE.md`, `context/DECISIONS.md`, and `docs/ARCHITECTURE.md` (plus your assigned ticket in `docs/tasks/`) before writing code.
2. Do not propose anything ruled out in `context/DECISIONS.md` unless its "Revisit if" condition is now true.
3. If the owner asks for something specific, do that. Start on the next step in `context/STATE.md` when the owner says **"Resume"**.

## Multi-AI workflow commands

### "Resume"
1. Run `git status` and `git log -5 --oneline`, then `git fetch` and `git pull --ff-only`. If there are unexpected uncommitted changes, the pull fails, or another branch has newer work, stop and report. Never discard or overwrite work to make a pull succeed.
2. Compare `context/STATE.md` with actual files and `docs/tasks/`. If they disagree, trust the files and report what differs.
3. Report in three lines or fewer: where we are, the exact next step, and anything unclear.
4. Start on the next step (as Lead, or by delegating `Helper: ...` tasks to lower-cost builder models), unless something unclear would change it.

### "Checkpoint"
Do this when asked, and automatically after each finished ticket (unless you are a Helper):
1. Tick acceptance criteria and add `## Done notes` in the completed `docs/tasks/T*.md` ticket.
2. Update `context/STATE.md` and log any new decision or dead end in `context/DECISIONS.md`.
3. Follow **GitHub sync & releases** below (`checkpoint:` commit + push for docs/`context/`/`bench/` changes; versioned release commit + tag + GitHub Release when `app/` or `scripts/setup-models.ps1` changed). Never force-push.

### "Wrap up"
1. Run a Checkpoint, rewriting `context/STATE.md` cleanly from scratch for an AI that has not seen this chat (keep `context/STATE.md` under 60 lines).
2. Mark items under **Done and checked** only if actually run/verified (stating how); put anything unverified under **Not verified**.
3. Run `python context/handoff.py` and report any warnings.
4. State plainly whether the latest version is only in this folder or pushed to `origin/main` (and GitHub Releases).

### "Create GitHub repo"
This repository already uses `https://github.com/asifff113/freevoice.git` (`origin`). If asked, stop and report the existing remote instead of re-initializing, unless the owner explicitly asks for a new mirror/fork.

### "Helper: ..." (followed by a single ticket or subtask)
Used when a Lead agent (e.g. Gemini Carbon High or Opus 4.8) delegates bounded implementation/testing work to a faster model (e.g. Gemini Helium, Gemini Hydrogen, DeepSeek Flash, Puku Model) or parallel IDE agent:
1. Work **only** on that single ticket/subtask and its listed files. In parallel runs, use an isolated branch/workspace and never commit directly to `main`.
2. Read `context/*` and `docs/ARCHITECTURE.md`, **never edit `context/*`** (only the Lead owns `context/`), and do not publish GitHub Releases unless the Lead explicitly instructs you to.
3. Run all relevant checks (`cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `pnpm lint`) and end with a concise report: files touched, checks run, decisions/dead ends, and anything not verified.

### If you can't edit files (chat-only AI)
Output the complete updated `context/STATE.md` as one block plus only new entries for `context/DECISIONS.md`. Ask for any project file you need instead of guessing its contents.

## Ticket & architecture rules

### Work one ticket at a time
- Implement **one** ticket from `docs/tasks/` at a time. Do not "also fix" unrelated modules.
- When done, tick acceptance criteria and add `## Done notes` (what was built, files touched, surprises, anything left undone).
- If a ticket is impossible as written or the architecture seems wrong, **stop and write the issue in the ticket's `## Questions` section** instead of inventing a different design.

### Do not break the contracts
- Rust traits and Tauri command/event names in `docs/ARCHITECTURE.md` §5 are contracts across tickets, models, and IDEs. Do not rename or alter them unless your ticket specifies it (and update `docs/ARCHITECTURE.md` in the same change).

### Stack (do not swap)
- App: **Tauri 2**, Rust (stable, edition 2021) backend, **React + TypeScript + Vite** frontend (`pnpm`).
- Speech engine: **sherpa-onnx** (Rust bindings) running ONNX models. VAD: **Silero VAD** (via sherpa-onnx).
- Audio: `cpal` for capture, `rubato` / sherpa resampler for 16 kHz mono resampling, lock-free `ringbuf`.
- Eval lab: **Python 3.12+ with `uv`**, in `bench/` only. Python never ships inside the app.
- Never add Electron, a Python runtime, Node at runtime, or a web server to the app.

### Code quality
- `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint` must pass with zero warnings.
- Every Rust module with logic gets unit tests; post-processing rules must have table-driven tests.
- No `unwrap()` / `expect()` in non-test Rust code except at startup with a clear message. Use `anyhow` in app code and `thiserror` for module error types.
- Never block the audio callback thread: no allocation, no long locks, no I/O; push samples to `ringbuf`.
- Log with `tracing`. Never log transcript text at INFO or above (privacy); use DEBUG.

### Performance budget
- Hotkey release to text inserted: at most **400 ms** for 15 s of speech on the dev machine (i9-13900HX, CPU path).
- Idle RAM (model unloaded): at most **150 MB**. Release binary + NSIS installer: at most **20 MB** (models excluded).
- Report exact numbers in `## Done notes` if any metric regresses.

## Commands

- Install models (once): `powershell -ExecutionPolicy Bypass -File scripts\setup-models.ps1`
- Install frontend deps: `Set-Location app; pnpm install`
- Run dev app: `Set-Location app; pnpm tauri dev`
- Test & lint (must pass): `Set-Location app\src-tauri; cargo fmt --check; cargo clippy -- -D warnings; cargo test; Set-Location ..; pnpm lint`
- Build NSIS installer: `Set-Location app; pnpm tauri build`
- Eval lab benchmark: `Set-Location bench; uv run python run.py; uv run python report.py`
- Pack chat handoff: `python context/handoff.py`

## Where things are

- `context/`: portable multi-AI memory (`PROJECT.md`, `STATE.md`, `DECISIONS.md`, `DATA.md`, `handoff.py`)
- `docs/`: `ARCHITECTURE.md` (§5 contracts), `ROADMAP.md`, and per-ticket specs in `docs/tasks/T*.md`
- `app/src-tauri/src/`: Rust backend (`dictation.rs`, `audio/`, `vad/`, `engine/`, `postprocess/`, `output/`, `hotkey/`, `history.rs`, `settings.rs`, `ipc.rs`)
- `app/src/`: React + TypeScript UI (`windows/Overlay.tsx`, `windows/Settings.tsx`, `windows/History.tsx`, `api.ts`)
- `scripts/setup-models.ps1`: downloads Parakeet TDT 0.6B v2 int8 + Silero VAD into `%LOCALAPPDATA%\FreeVoice\models`
- `bench/`: local Python (`uv`) evaluation lab for personal voice WER, term accuracy, and RTF

## Needed but not included

- Speech & VAD ONNX models (~650 MB in `%LOCALAPPDATA%\FreeVoice\models`): download via `scripts\setup-models.ps1`
- Personal benchmark recordings (`bench/recordings/*.wav` and `.txt`, git-ignored): local to owner's PC or recorded via `uv run record.py`
- Optional cloud LLM / ElevenLabs API keys: stored in Windows Credential Manager (`keyring`) or local `.env` for `bench/` only, never in repo

## Privacy & hard rules

- Offline by default: no network calls unless the user triggers model download or enables an opt-in cloud feature. No telemetry or analytics.
- Never store API keys, tokens, or private transcripts in plain JSON settings or `context/*`; app keys use Windows Credential Manager (`keyring`).
- Never edit `bench/recordings/` raw WAV files once recorded (except re-recording mismatched prompt IDs via `record.py`).
- Never invent a source, benchmark number, date, or test result; write `"not verified"` until measured.
- Ask before deleting files, adding heavy dependencies, or changing scope.

## GitHub sync & releases (mandatory for Lead on every completed ticket)

- **Never leave finished work only on local disk.** Commit and push every completed ticket or doc/context update to `origin/main` once all checks pass.
- **Every user-facing change under `app/` or `scripts/setup-models.ps1` must publish a new GitHub Release:**
  1. Verify `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (0 failures), and `pnpm lint` all pass.
  2. Bump version in sync across `app/package.json`, `app/src-tauri/Cargo.toml`, and `app/src-tauri/tauri.conf.json` (patch `0.1.x` for fixes/small features, minor `0.x.0` for milestones).
  3. Build NSIS installer (`Set-Location app; pnpm tauri build`) and verify `FreeVoice_X.Y.Z_x64-setup.exe` is at most 20 MB.
  4. Commit, tag `vX.Y.Z`, and push branch + tag: `git push origin main --tags`.
  5. Publish Latest GitHub Release (`gh release create vX.Y.Z ... --title "FreeVoice vX.Y.Z" --latest`) attaching **both** `FreeVoice_X.Y.Z_x64-setup.exe` and `scripts/setup-models.ps1`, with release notes and SHA-256 checksums.
- Docs-only, `context/`-only, or `bench/`-only checkpoints must still be committed and pushed to `origin/main`, without bumping the installer version.

## How I like answers

- Concise, direct, answer-first, plain language, with clickable file links and measured numbers over guesses.
