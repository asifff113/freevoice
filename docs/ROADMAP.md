# Roadmap (v2 Architecture)

## Current State & Next Priorities

`v0.1.0` shipped the working Tauri tray shell, `Win+Space` low-level hook, lock-free mic capture, Silero VAD,
Parakeet TDT 0.6B v2 with dynamic Beam-2 hotwords, live typing, waveform pill, autostart, and `T16` silence
auto-stop. The next milestones close the accuracy, post-processing, and zero-data-loss gaps so FreeVoice
decisively outperforms both Windows Voice Typing and paid dictation tools.

| Priority | Ticket | You Get | Assigned Builder Model |
|---|---|---|---|
| **P1** | `T10` (`docs/tasks/T10-postprocess.md`) | Built-in Vibe-Coding Pack (~120 AI/dev hotwords), Accent-Tolerant Phonetic Matcher (`"deep sick flush" → "DeepSeek Flash"`), `require_nearby` context rules (`"Pokemon" → "Puku"`), spoken commands, filler/stutter removal, `"Four point eight" → "4.8"`, mid-sentence false-capital fix | **DeepSeek Flash** (Puku AI) or **Gemini Helium** |
| **P2** | `T09-v2` (`docs/tasks/T09-v2-delivery-modes.md`) | Selectable **Precision Paste-on-Stop** (~2× lower WER, `< 300 ms` on stop) + **Live Stream** in Settings, `POST_ROLL` `80 → 250 ms` (no clipped last word), fix 2 pre-existing `Live` punctuation/breath bugs | **Opus 4.8** (Puku AI) |
| **P3** | `T12` (`docs/tasks/T12-history-learning.md`) | SQLite History (`rusqlite` bundled), Zero-Lost-Dictation pre-insert save + foreground `.exe` capture, `repaste`, and smart word-diff `learn_fix` (backend + `History.tsx` UI) | **DeepSeek Flash** (Rust) + **Puku Model** (UI) |
| **P4** | `T11` (`docs/tasks/T11-overlay-settings-ui.md`) | Polished tabbed Settings UI: press-to-record hotkey picker, Mic dropdown & live test meter, Delivery Mode & Vibe Pack toggles, live pipeline preview box, clipping/quiet hints | **Puku Model** (Puku AI) or **Gemini Helium** |
| **P5** | `T13` (`docs/tasks/T13-llm-cleanup.md`) | Optional **Vibe-Prompt Polish** (free local Ollama on RTX 4070 in ~200 ms, or DeepSeek / Groq / Claude API via Windows Credential Manager) with vocabulary injection | **DeepSeek Flash** + **Opus 4.8** |
| **P6** | `T06` + `T14` (`docs/tasks/T06-engine-sherpa.md`, `T14-gpu-quality-mode.md`) | In-app SHA-256 model downloader with progress bar, real Whisper ONNX config support, Parakeet v3 benchmark, and RTX 4070 **DirectML GPU** toggle | **Opus 4.8** (Puku AI) |
| **P7** | `T15` (`docs/tasks/T15-packaging.md`) | GitHub Actions CI (`≤ 20 MB` installer check) & signed updater | **Puku Model** |

```
T16 (Done) ──► T10 (Postprocess + Vibe Pack + Phonetic) ──► T09-v2 (Paste-on-Stop + Live Fixes)
                                                        ├──► T12 (SQLite History + Learn Fix)
                                                        └──► T11 (Full Settings UI) ──► T13 / T06+T14 / T15
```

## Multi-Model Team Structure

| Role | Model | What Goes Here |
|---|---|---|
| **CEO, Chief Architect & Code Reviewer** | **Antigravity (Gemini Carbon High)** | System architecture, contract updates, exact ticket specs, diff & test audits, benchmark verification |
| **Heavy Systems & Streaming Rust** | **Opus 4.8** (in Puku AI) | `dictation.rs` streaming/segment state machines, Win32 hooks/clipboard, `sherpa.rs` ONNX/Whisper/DirectML GPU, streamed downloader |
| **Pure Algorithmic Rust, SQLite & Python** | **DeepSeek Flash** (in Puku AI) or **Gemini Helium** | `postprocess/*` (`phonetic.rs`, `format.rs`, `commands.rs`, `defaults.rs`), `history.rs` SQLite + word-diff, `llm.rs` HTTP client, `bench/` scripts |
| **React/TS Frontend & CI Packaging** | **Puku Model** (in Puku AI) or **Gemini Helium** | `Settings.tsx`, `History.tsx`, `Overlay.tsx`, `styles.css`, GitHub Actions CI |

## How to Run Each Ticket in Puku AI (or Delegate to Helium)

1. Open a fresh chat in Puku AI with the **Assigned Builder Model** for that ticket (do not run two tickets that touch `settings.rs` or `dictation.rs` simultaneously).
2. Paste this prompt (replace the ticket file name):
   > Read `AGENTS.md`, `docs/ARCHITECTURE.md`, and `docs/tasks/T10-postprocess.md`. Implement this ticket strictly within its listed files. Run `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (in `app/src-tauri`), and `pnpm lint` (in `app`). When all checks pass, tick the acceptance criteria, add `## Done notes`, and follow the **GitHub sync & releases** section of `AGENTS.md` (version bump, NSIS build, push to `origin/main`, and publish the new Latest GitHub Release).
3. Bring the result back to Antigravity: *"Review T10"* — Antigravity will audit the commit, benchmark numbers, and live GitHub Release before starting the next ticket.

## Definition of "Better Than the Others"

We claim victory when `bench/results/latest.md` shows, on your recordings:
- FreeVoice pipeline WER lower than Windows Voice Typing **and** ElevenLabs Scribe,
- Tech term accuracy **≥ 95%**, and
- Median release-to-text **≤ 400 ms** (with zero lost dictations).
