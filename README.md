# FreeVoice

A lightweight, offline-first **voice-to-text app for Windows**, English only for now.
Hold a hotkey, speak, release, and your words show up as text wherever your cursor is (ChatGPT, Claude, VS Code, Word, anything).

## Why this exists

Windows Voice Typing (Win+H) is decent but often gets words wrong, especially technical terms like
"Claude", "Opus", "Tauri", "pnpm", "GitHub" and the long prompts you dictate to AI tools.
FreeVoice aims to be **more accurate on your voice and your vocabulary** than Windows, ElevenLabs Scribe and
the open-source alternatives, and to prove it with real numbers, not just a feeling.

## Goals (measurable)

| Goal | Target |
|---|---|
| Accuracy | Lower word error rate (WER) than Windows Voice Typing **and** ElevenLabs Scribe on *your own* test recordings |
| Tech-term accuracy | ≥ 95% of your custom dictionary words spelled correctly |
| Speed | Text appears ≤ 400 ms after you release the hotkey (≤ 15 s of speech) |
| Lightweight | Installer ≤ 20 MB (model downloaded once on first run), idle RAM ≤ 150 MB, starts in < 1 s |
| Privacy | Works fully offline. Cloud features are opt-in only |

## Documents (read in this order)

1. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how the app is built and why
2. [docs/ROADMAP.md](docs/ROADMAP.md): milestones and how to split the work between AI models
3. [docs/tasks/](docs/tasks/): one ticket per task, each one self-contained so you can hand it to any AI
4. [AGENTS.md](AGENTS.md): rules every AI coding agent must follow in this repo
