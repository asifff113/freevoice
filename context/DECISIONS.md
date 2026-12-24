# Decisions and dead ends

Newest first. Don't delete entries. If one changes, add a new entry and mark the old one "Replaced by YYYY-MM-DD".

## 2026-12-24: Learned fixes are confirmed, narrow, and rarely hotwords (T12)

- **Why:** a rule runs on every later dictation. Everyday words ("get", "cloud") are only replaced together with a neighbouring word ("get commit" -> "git commit"), the user confirms each fix, and short or everyday targets are never hotwords ("zip" as a hotword gave "zip zip zip zip", T22).
- **Rejected:** saving fixes directly from the diff (the original T12 text), and replacing everyday words everywhere.
- **Revisit if:** the owner finds they must correct the same word in many different phrases.

## 2026-12-24: History is written by its own thread, while speaking (T12)

- **Why:** Live mode types before a dictation ends, so saving only at the end would lose cancelled or crashed ones. A writer thread keeps disk waits off the dictation worker; before inserting it waits at most 50 ms (measured 0.14 ms median).
- **Rejected:** writing from the worker (a slow disk would delay typing), and an unbounded wait.
- **Revisit if:** the log shows "history not confirmed" warnings in real use.

## 2026-12-22: 400 ms release-to-text budget needs a faster decode path (T21 conclusion)

- **Result:** T21 brought Live r2t from 665 → 457 ms and Paste from 721 → 518 ms (110 clips), but the 400 ms target is not met. At ~100 ms/s decode speed with a 250 ms post-roll, the floor is ~430 ms.
- **Post-roll must stay at 250 ms:** trailing-audio experiment (110 clips) showed 61 clips lose the last word at 200 ms. v0.1.4 shipped with 200 ms (a mistake); v0.1.5 restores 250 ms.
- **Paths to 400 ms:** GPU decode (T14, 3–5× faster), 6 ORT threads (20–30% faster but more CPU), or diagnosing the 2× slowdown since 2026-12-19 (~50 ms/s then, ~100 ms/s now, same machine idle).
- **Revisit if:** Any of those paths lands, or a streaming transducer with native end-of-utterance detection removes the post-roll.

## 2026-12-22: Settle/trim + head decode + adaptive post-roll for release → text (T21)

- **Why:** v0.1.3 release → text was 665 ms median Live, 721 ms Paste. Five optimizations: Stop carries release Instant (anchored post-roll), settle commits words ≥ 300 ms before window end, trim keeps 1000 ms context, head decode runs during post-roll when it fits, adaptive post-roll (80 ms when VAD reports silence ≥ 200 ms before release).
- **Key settings:** `POST_ROLL` 250 ms, `POST_ROLL_SHORT` 80 ms, `STOP_CONTEXT_MS` 1000 ms, `STOP_SETTLE_MS` 300 ms.
- **WER:** no regression (Live 10.06%, Paste 7.68% on 110-clip `live_vs_whole`, exactly matching v0.1.3 baseline). Lag improved: 0.60 s median (was 0.81 s).
- **Rejected:** Reducing post-roll below 250 ms (61/110 clips lose words), dropping beam search to greedy (saves ~30 ms but loses hotword biasing), 8 ORT threads (E-cores much slower).
- **Revisit if:** A streaming transducer with native end-of-utterance detection removes the need for a post-roll entirely.

## 2026-12-20: Adopt `ai-project-kit` with Lead (Carbon High) + Helper (Helium / Hydrogen) delegation

- **Why:** Work spans multiple IDEs (Antigravity, Puku AI, Claude Code, Gemini CLI) and model tiers. Keeping goals, live state, decisions, and dataset rules in `context/*` + `AGENTS.md` lets any model resume without chat history while saving high-tier quota for architecture, review, and release gating.
- **Rejected:** Keeping orchestration state only inside one IDE's chat memory, or using Carbon High to hand-write every boilerplate UI component, table test, and CI YAML.
- **Revisit if:** Never for `context/*`; adjust Helper model assignments if a lower-tier model repeatedly misses subtle concurrency or Win32 edge cases.

## 2026-12-20: Live Stream (`live`) is the default delivery mode; Paste-on-Stop is opt-in

- **Why:** The owner (Asif) chose live typing as their dictation experience: seeing words appear while speaking matters more to them than the accuracy gain of pasting once on stop. `DeliveryMode` uses `#[default] Live`, so settings files without the field load as `Live`. `PasteOnStop` stays selectable in Settings as "When finished speaking (most accurate)".
- **Rejected:** `PasteOnStop` as the default (the entry below, now replaced).
- **Revisit if:** The owner asks for it, or measured WER of `PasteOnStop` is far better on the owner's own daily use and they prefer it.

## 2026-12-20: Default to Precision Paste-on-Stop (`paste_on_stop`) while keeping Live Stream (`live`) selectable (Replaced by 2026-12-20: Live is the default)

- **Why:** Parakeet is an offline transducer. Re-decoding every 250 ms in `Live` mode freezes early word hypotheses (roughly 2x higher WER on multi-word technical terms), uses Beam-2 to protect frame pacing, and dirties the target editor if cancelled with `Esc`. Decoding VAD-closed segments in the background with Beam-4 hotwords + 250 ms `POST_ROLL` and running `postprocess::run_pipeline` once across the complete utterance on stop keeps stop-to-paste fast while drastically improving accuracy.
- **Rejected:** Dropping `Live` mode completely (some users still want words appearing while speaking), or keeping `Live` as the only mode.
- **Revisit if:** A native streaming transducer matches full-utterance Parakeet + post-processing accuracy at sub-100 ms partial latency.

## 2026-12-20: Pre-insert SQLite History save + clipboard fallback ("Zero-Lost-Dictation")

- **Why:** On Windows, `SendInput` (`Ctrl+V` or Unicode typing) is silently rejected by UIPI when the focused window runs as Administrator, or fails if focus shifts during dictation. Writing the finished transcript to `%APPDATA%\FreeVoice\history.db` before calling `insert_text` (and leaving text on the clipboard on error) guarantees a 2-minute prompt is never lost.
- **Rejected:** Saving to history after `insert_text`, or running FreeVoice permanently as Administrator by default (breaks per-user no-admin installation).
- **Revisit if:** Optional UIAccess signing is added after code-signing (`T15`).

## 2026-12-19: Dead end: Raw ASR + exact-string dictionary alone for accented AI/dev terms

- **Result:** Raw `parakeet_v2` scored **65.3%** term accuracy on `bench/terms.txt` (`bench/results/latest.md`); adding Beam-2 BPE hotwords + space-insensitive exact dictionary raised it to **78.1%** (`T10` Phase 1), still short of the 95% target due to vowel shifts and homophones (`"deep sick flush"` for `DeepSeek Flash`, `"Wave View 2"` for `WebView2`, `"Cilero"` for `Silero`, `"Post GraceQL"` for `PostgreSQL`, `"Pokemon"` / `"tower"` / `"cloud"`).
- **Likely cause:** Known: acoustic hotword biasing shifts beam scores only when subword paths remain active, and exact dictionaries cannot anticipate every vowel shift across accents.
- **Revisit if:** Solved deterministically in `T10` via vowel-invariant consonant-skeleton matching (`phonetic.rs`, skeleton length at least 5) + `require_nearby` context rules (`dictionary.rs`) + a ~120-term built-in Vibe-Coding Pack (`defaults.rs`).

## 2026-12-19: NVIDIA Parakeet TDT 0.6B v2 (int8 ONNX via `sherpa-onnx`) as default CPU engine

- **Why:** Measured on 110 personal voice recordings (`bench/results/latest.md`): `parakeet_v2` achieved **20.4% WER** (22.8% Raw WER; **5.8%** on everyday, **13.9%** on tech_terms) at **0.049 RTF** (**279 ms** median latency, 1.42 s load) on CPU (4 threads), plus native per-stream BPE hotword biasing in `sherpa-onnx`.
- **Rejected:** `whisper-large-v3-turbo` on CPU as default — scored **20.9% WER** (26.6% Raw WER) at **0.900 RTF** (**4776 ms** median latency, 9.89 s load — 17x slower on CPU, breaking the 400 ms budget).
- **Revisit if:** DirectML GPU benchmark (`T14`) or Parakeet v3 / Qwen3-ASR / Canary-Qwen beats Parakeet v2 by at least 1 WER point within the 400 ms release-to-text budget.

## 2026-12-19: Tauri 2 + Rust + Win32 `WH_KEYBOARD_LL` (`Win+Space`) over Electron or generic shortcut plugins

- **Why:** Shipped `v0.1.0` NSIS installer is **6.43 MB** (`6,741,153` bytes, well under the 20 MB ceiling) vs ~150 MB for Electron. Generic global-shortcut plugins handle push-to-talk key-up transitions poorly and cannot cleanly swallow `Space` while `Win` is held or distinguish a quick `< 300 ms` tap (hands-free latch) from a hold (push-to-talk).
- **Rejected:** Electron + Python sidecar (bloated RAM and installer size), and Tauri's default global-shortcut plugin for push-to-talk.
- **Revisit if:** Cross-platform macOS/Linux input backends are introduced in a future major version.
