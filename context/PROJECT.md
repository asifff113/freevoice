# Project: FreeVoice

**In one sentence:** An offline-first Windows desktop voice dictation app (`Win+Space`) built for AI prompting and software engineering ("vibe coding"), evaluated on the owner's own voice recordings.

**Type:** both (desktop application build + personal speech-to-text accuracy and latency evaluation in `bench/`)

## Goal

Build a private, local Windows voice-to-text tool that beats both Windows Voice Typing (`Win+H`) and ElevenLabs Scribe on the owner's accent and technical AI/developer vocabulary, while keeping latency under 400 ms and the installer under 20 MB.

## Done means

- [ ] Pipeline WER on `bench/` is lower than both Windows Voice Typing and ElevenLabs Scribe on the owner's recordings (`bench/results/latest.md`)
- [ ] Technical term accuracy on `bench/terms.txt` reaches **95% or higher** (up from 65.3% raw / 78.1% Phase-1 hotwords)
- [ ] Median hotkey release-to-text latency is **at most 400 ms** for 15 s of speech on CPU (i9-13900HX)
- [ ] Zero-Lost-Dictation guarantee: every finished transcript is saved to SQLite (`%APPDATA%\FreeVoice\history.db`) before `insert_text`, with clipboard fallback on elevated windows and one-click `learn_fix`
- [ ] Both **Live Stream** (default, owner's choice) and **Precision Paste-on-Stop** delivery modes work cleanly, plus hands-free silence auto-stop
- [ ] Idle RAM (model unloaded) is **at most 150 MB** and the NSIS setup installer is **at most 20 MB** (models excluded), published on GitHub Releases

## In scope

- English Windows 10/11 desktop app (system tray, `Win+Space` low-level hook, non-activating voice-wave overlay pill, tabbed Settings window, SQLite History & learning window)
- Offline `sherpa-onnx` speech recognition (Parakeet TDT 0.6B v2 int8 default, Silero VAD, Beam-2/Beam-4 hotword biasing, optional Whisper / DirectML GPU quality mode)
- Deterministic sub-2 ms post-processing: Built-in Vibe-Coding Pack (~120 AI/dev terms), accent-tolerant consonant-skeleton phonetic matcher, `require_nearby` context rules, spoken commands, filler/stutter cleanup, spoken decimals (`"four point eight" -> "4.8"`)
- Optional opt-in LLM prompt polish (local Ollama on RTX 4070 or cloud API with keys in Windows Credential Manager)
- Local Python (`uv`) benchmark lab (`bench/`) for empirical model and post-processor scoring

## Out of scope

- Bundling Electron, Node.js, a Python runtime, or a web server inside the shipped desktop app
- Telemetry, analytics, user accounts, or unrequested network calls
- Non-Windows platforms or mobile apps in v0.x
- Bundling 650 MB ONNX model weights inside the NSIS installer (downloaded separately via `setup-models.ps1` or in-app model downloader)

## Approach

Tauri 2 (Rust 2021 backend + lightweight React/TypeScript/Vite UI) paired with `cpal` lock-free audio capture, Silero VAD pause segmentation, `sherpa-onnx` transducer decoding with per-stream BPE hotwords, and a pure Rust post-processing pipeline verified against a 110-utterance personal benchmark dataset. Work is coordinated across multiple AIs/IDEs via `AGENTS.md`, `context/*`, and scoped tickets in `docs/tasks/T*.md` using a Lead (Carbon High / Opus) + Helper (Helium / Hydrogen / DeepSeek Flash) model hierarchy.

## Constraints

- **Hardware target:** Dev PC (Intel i9-13900HX CPU default path; RTX 4070 optional DirectML acceleration); must run smoothly on CPU-only Windows 10/11 machines
- **Privacy & security:** 100% offline by default; API keys only in Windows Credential Manager (`keyring`); never log transcript text at `INFO` or above
- **License:** GPL-3.0-only (`LICENSE`), respecting third-party model/library notices (`THIRD_PARTY_NOTICES.md`)
