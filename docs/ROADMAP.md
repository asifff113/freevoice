# Roadmap

## Milestones

| Milestone | Tickets | You get |
|---|---|---|
| **M0 Setup** | T00 | Rust + Tauri build tools installed |
| **M1 Measure** (can run in parallel with M2) | T01, T02 | Your own test set, and a scoreboard: Windows vs ElevenLabs vs Parakeet vs Whisper on *your* voice |
| **M2 MVP** | T03 → T04, T05, T06, T07 (parallel) → T08 | Hold hotkey, talk, release, text appears in any app. Usable daily from here |
| **M3 Accuracy + speed** | T09, T10 | Segment-while-talking (fast on long prompts), dictionary, spoken commands, cleaner text |
| **M4 Polish** | T11, T12, T15 | Overlay, Settings, History with "learn this fix", installer, start with Windows |
| **M5 Smart extras** | T13, T14 | Optional AI cleanup, GPU "Quality mode" with a bigger model if the benchmark says it's worth it |

```
T00 ─┬─ T01 ─ T02 ───────────────────────────────┐ (bench results decide the default model)
     └─ T03 ─┬─ T04 ─┐                            │
             ├─ T05 ─┤                            ▼
             ├─ T06 ─┼─ T08 (MVP) ─┬─ T09 ─┬─ T11 ─ T12 ─ T15
             └─ T07 ─┘             └─ T10 ─┘        T13, T14 any time after T10
```

## Who builds what (suggested)

The hard, low-level parts go to the strongest coding model. The UI and scripts go to faster, cheaper ones.
Opus 5.5 (this session) is the architect and reviewer.

| Role | Tickets | Suggested model |
|---|---|---|
| Architect, reviewer, merger | all reviews, any ticket that's stuck | Claude Opus 5.5 |
| Rust core (threads, Windows APIs, audio, ONNX) | T04, T05, T06, T07, T08, T09, T14 | Claude Opus 4.8 or Sonnet (via Puku or Claude Code) |
| Pure logic with tests | T10, T13 | DeepSeek or Sonnet |
| UI (React/TS) | T03 (frontend part), T11, T12 | Gemini |
| Python eval lab | T01, T02 | Gemini or DeepSeek |
| Packaging | T15 | Sonnet |

## How to run each ticket with any AI

1. Open a fresh chat or agent session in this folder.
2. Give it this prompt (replace the ticket number):
   > Read AGENTS.md, docs/ARCHITECTURE.md and docs/tasks/T05.md. Implement T05 exactly. Run the checks in
   > AGENTS.md. When done, tick the acceptance criteria and write Done notes in the ticket.
3. Commit after each ticket (one ticket = one commit, so a bad one is easy to undo).
4. Bring the result back to Opus for review: "Review T05 against the ticket and architecture."
5. Never let two AIs work on tickets that touch the same files at the same time.

## Definition of "better than the others"

We only claim it when `bench/results/latest.md` shows, on your recordings:
- FreeVoice WER lower than Windows Voice Typing **and** ElevenLabs Scribe, and
- term accuracy ≥ 95%, and
- median release-to-text ≤ 400 ms.
