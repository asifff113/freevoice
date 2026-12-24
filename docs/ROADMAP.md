# Roadmap & Multi-Model Delegation Plan (v2 Architecture)

## Current State & Execution Waves

`v0.1.0` shipped the working Tauri tray shell, `Win+Space` low-level hook, lock-free mic capture, Silero VAD,
Parakeet TDT 0.6B v2 with dynamic Beam-2 hotwords, live typing, waveform pill, and autostart. `T16` (silence
auto-stop) and the 2 `Live` punctuation/breath bugfixes are implemented and passing tests locally (`v0.1.1`).

Project memory across all AIs and IDEs lives in `AGENTS.md` and `context/` (`PROJECT.md`, `STATE.md`, `DECISIONS.md`,
`DATA.md`, `handoff.py`).

| Wave | Ticket | You Get | Antigravity Subagent (`Helper:`) | External IDE Alternative |
|---|---|---|---|---|
| **Wave 0** | `v0.1.1` (`T16` + fixes + `context/`) | Hands-free silence auto-stop (`120 s` default), both `Live` alignment/breath fixes, `ai-project-kit` memory, `v0.1.1` NSIS release | **Carbon High (Lead)** builds & publishes release | Any CLI/IDE agent |
| **Wave 1** | `T10` (`docs/tasks/T10-postprocess.md`) | Built-in Vibe-Coding Pack (~120 AI/dev hotwords), Accent-Tolerant Phonetic Matcher (`"deep sick flush" → "DeepSeek Flash"`), `require_nearby` context rules (`"Pokemon" → "Puku"`), spoken commands, filler/stutter removal, `"Four point eight" → "4.8"`, mid-sentence false-capital fix | **Helium (High)** implementation + **Hydrogen (High)** 60+ table tests & `< 2 ms` bench | **DeepSeek Flash** (Puku AI) |
| **Wave 2** | `T09-v2` (`docs/tasks/T09-v2-delivery-modes.md`) | Selectable **Precision Paste-on-Stop** (~2× lower WER, Beam-4 hotwords, `< 300 ms` on stop) + **Live Stream** (`prev_text` tracking) in Settings, `POST_ROLL` `80 → 250 ms` | **Helium (High)** implementation + **Carbon High** state-machine audit | **Opus 4.8** (Puku AI) |
| **Wave 2B** | `T17` (`docs/tasks/T17-fullstop-punctuation-control.md`) | **Eliminate Unnecessary & Leading Full Stops:** mid-session orphan dot/comma guard (`"is . Free"`), thinking-pause period bias fix, hands-free keypress/`HWND` reset (never `.` at sentence start), Silero VAD `600 ms` pause threshold, `TrailingPeriodMode` (`Auto` / `Always` / `Never`) | **Helium (High)** implementation + **Carbon High** `Live` audit | **Opus 4.8** (Puku AI) |
| **Wave 3A** (done, v0.1.7) | `T12` (`docs/tasks/T12-history-learning.md`) | SQLite History (`rusqlite` bundled), Zero-Lost-Dictation pre-insert save + foreground `.exe` capture + clipboard fallback, `repaste`, and smart word-diff `learn_fix` (`history.rs` + `History.tsx`) | **Helium (High)** SQLite/UI + **Hydrogen (High)** `extract_fixes` diff test matrix | **DeepSeek Flash** + **Puku Model** |
| **Wave 3B** | `T11` (`docs/tasks/T11-overlay-settings-ui.md`) | Polished 4-tab Settings UI: interactive hotkey recorder, Mic dropdown & 3 s live test meter, Delivery Mode & Vibe Pack toggles, live pipeline preview box, `Overlay.tsx` clipping tint | **Helium (High)** React/TS UI (parallelizable with `T12` on separate branch/share) | **Puku Model** (Puku AI) |
| **Wave 4A** | `T13` (`docs/tasks/T13-llm-cleanup.md`) | Optional **Vibe-Prompt Polish** (local Ollama on RTX 4070 or Claude API via Windows Credential Manager) with vocabulary injection & timeout fallback | **Helium (High)** `llm.rs` + **Hydrogen (High)** mock/timeout tests | **DeepSeek Flash** + **Opus 4.8** |
| **Wave 4B** | `T15` (`docs/tasks/T15-packaging.md`) | GitHub Actions release CI (`≤ 20 MB` installer check, SHA-256 checksums, automated release assets) & signed updater | **Hydrogen (High)** CI workflow + **Carbon High** updater signing | **Puku Model** |
| **Wave 4C** | `T06` + `T14` (`docs/tasks/T06-engine-sherpa.md`, `T14-gpu-quality-mode.md`) | In-app SHA-256 model downloader with progress bar, Whisper ONNX config support, and RTX 4070 **DirectML GPU** toggle + benchmark | **Helium (High)** downloader + **Carbon High** DirectML/ONNX audit | **Opus 4.8** (Puku AI) |
| **Wave 5A** | `T18` (`docs/tasks/T18-daily-voice-learning-loop.md`) | **Daily Personal Voice Learning Loop:** opt-in 16 kHz WAV clip ring store, 1-click `"Learn Fix from Clipboard"`, inline WAV playback, punctuation error tag analytics, and `bench/sync_history.py` | **Helium (High)** Rust/UI + **Hydrogen (High)** diff/sync tests | **DeepSeek Flash** + **Puku Model** |
| **Wave 5B** | `T19` (`docs/tasks/T19-friend-feedback-sharing.md`) | **Friend & Community Feedback Packs:** opt-in Contributor Mode, inspectable `.fvpack.zip` export (per-clip audio toggle), optional direct upload URL, and `bench/import_feedback.py` triage & rule miner | **Helium (High)** exporter/UI + **Hydrogen (High)** Python triage tests | **DeepSeek Flash** |
| **Wave 5C** | `T20` (`docs/tasks/T20-parakeet-finetune-pipeline.md`) | **Continual Parakeet-TDT Fine-Tuning Lab:** NeMo `parakeet-tdt-0.6b-v2` fine-tuner (8 GB RTX 4070 & Colab profiles, 30% replay mix + pause-bridged negative-period pairs), `sherpa-onnx` int8 exporter, promotion gate, and custom model folder auto-discovery | **Carbon High** / **Helium (High)** | **Opus 4.8** (Puku AI) |

> Full continual improvement, friend feedback, and Parakeet fine-tuning architecture: see [`docs/CONTINUAL_IMPROVEMENT_PLAN.md`](CONTINUAL_IMPROVEMENT_PLAN.md).

```
Wave 0 (v0.1.1 Release) ──► Wave 1: T10 (Postprocess + Vibe Pack + Phonetic) ──► Wave 2: T09-v2 (Paste-on-Stop + 250 ms Post-Roll)
                                                                              ├──► Wave 3A: T12 (SQLite History + Learn Fix)
                                                                              └──► Wave 3B: T11 (4-Tab Settings UI) ──► Wave 4: T13 / T15 / T06+T14
```

## Multi-Model Team Structure (`Lead` + `Helper: ...`)

| Tier & Role | Antigravity Model | External IDE Model | Responsibilities & Boundaries |
|---|---|---|---|
| **Lead Architect, Orchestrator & Release Gatekeeper** | **Gemini Carbon (High)** | **Opus 4.8** / **Claude Code** | Owns `AGENTS.md` and `context/*` (`PROJECT.md`, `STATE.md`, `DECISIONS.md`, `DATA.md`), `docs/ARCHITECTURE.md` §5 contracts, diff/test audits, NSIS installer verification, `Checkpoint` / `Wrap up`, and GitHub Releases |
| **Tier-2 Core Module & UI Builder (`Helper:`)** | **Gemini Helium (High)** | **DeepSeek Flash** / **Puku Model** | Scoped single-ticket Rust modules (`postprocess/*`, `DeliveryMode`, `history.rs`, `llm.rs`, model downloader) and React/TS windows (`Settings.tsx`, `History.tsx`, `Overlay.tsx`); never edits `context/*` |
| **Tier-3 Fast Test, Eval & CI Builder (`Helper:`)** | **Gemini Hydrogen (High)** | **Fast Flash / Lite model** | Exhaustive table-driven unit tests (`phonetic`, `commands`, `format`, `extract_fixes`), `bench/` pipeline scoring scripts, GitHub Actions CI YAML (`T15`), lint/handoff verification; never edits `context/*` |

## How Multi-AI & Multi-IDE Handover Works (`ai-project-kit`)

1. **Inside Antigravity (Automated Subagent Delegation):**
   - Say **`Resume`** to the Lead (**Carbon High**).
   - Carbon dispatches each wave to **Gemini Helium** and **Gemini Hydrogen** subagents using the `Helper: <ticket>` protocol (isolated workspaces when running parallel waves like `T12` + `T11`), audits their diffs, runs `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint`, updates `context/STATE.md` & `context/DECISIONS.md`, and publishes the new `Latest` GitHub Release.
2. **Switching to Another IDE or CLI (Puku AI, Claude Code, Cursor, Gemini CLI):**
   - Say **`Wrap up`** before switching so `context/STATE.md` is freshly rewritten and pushed.
   - In the new IDE, simply say: **`Read AGENTS.md. Resume.`** (or **`Read AGENTS.md. Helper: implement docs/tasks/T10-postprocess.md`**).
3. **Using a Chat-Only AI (No Folder Access):**
   - Run `python context/handoff.py`, attach the generated `HANDOFF.md`, and say **`Resume`**.

## Definition of "Better Than the Others"

We claim victory when `bench/results/latest.md` shows, on your recordings:
- FreeVoice pipeline WER lower than Windows Voice Typing **and** ElevenLabs Scribe,
- Tech term accuracy **≥ 95%**, and
- Median release-to-text **≤ 400 ms** (with zero lost dictations).
