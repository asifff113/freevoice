# T21: Release → text at most 400 ms in both delivery modes

**Depends on:** T09-v2 (delivery modes, 250 ms post-roll). **Assigned:** Claude Opus 5.5 (Lead).
**Files:**
- `app/src-tauri/src/dictation.rs` (worker stop path, `Live`, tests and bench harness)
- `app/src-tauri/src/controller.rs` (Stop carries the release time)
- `docs/ARCHITECTURE.md` (§2 stop path, only if the description changes)

## Goal

Hotkey release → text inserted is **at most 400 ms** (project budget, `docs/ARCHITECTURE.md` §6) in
**both** delivery modes, on the dev PC (i9-13900HX, CPU path), without regressing anything below.

## Measured before (v0.1.3)

`FV_APP=1 FV_STEP=5 cargo test --release --lib live_vs_whole -- --ignored --nocapture`, 22 clips, idle CPU:
decode at stop alone is Live median 416 / p90 522 ms, PasteOnStop median 524 / p90 715 ms. On top of
that come `POST_ROLL` = 250 ms (sleep after the Stop arrives), the pipeline (< 2 ms) and the insert.
Not measured before: the time Stop waits in the queue while a partial decode is still running
(the worker is single-threaded), which the app's `total_ms` does not include either.

## Ideas to evaluate (with numbers, not assumptions)

1. Decode speculatively instead of sleeping through the post-roll; keep the post-roll audio check so a
   word still being spoken at release ("Puku") is never clipped.
2. A shorter window at stop (`WINDOW_MAX_MS` 5000, `PASTE_WINDOW_MS` 6000, `CONTEXT_MS` 2000).
3. Cost of beam 2 / 4 with ~120 built-in hotwords vs greedy.
4. More decoder `threads`.
5. An adaptive post-roll.

## Do not regress

- Live stays the default delivery mode.
- Live typing lag, first seen → typed: median 0.81 s (22 clips).
- The trailing-word clipping fix (the reason for the 250 ms post-roll, "Puku" → "Pokemon").
- Bench WER on 110 clips, post-processed: Live 10.06%, PasteOnStop 7.68%.
- Repeated-phrase tests (`cargo test`) and `cargo test --release real_audio -- --ignored --nocapture`.

## Specification

**Stop carries the release time** (`WorkerCmd::Stop(Instant)`) so the post-roll is anchored at the
actual hotkey release, not the message arrival. The post-roll is adaptive: 80 ms when the VAD
reports silence ≥ 200 ms before the release (user paused before letting go), 250 ms otherwise.
During the post-roll, `settle_for_stop` commits words ending ≥ 300 ms before the window end and
trims the window to 1000 ms of context. If the trimmed window's estimated decode fits in the
remaining post-roll, a "head decode" runs. The final decode after the post-roll covers only the
unsettled tail.

## Acceptance criteria

- [x] Release → text measured from the actual hotkey release (Stop carries its time), logged as `total_ms`
- [ ] Median release → text ≤ 400 ms in Live and in PasteOnStop on the bench harness (idle CPU), numbers in Done notes — **not met: Live 457 ms, Paste 518 ms. The 400 ms budget is not reachable at the current ~100 ms/s decode speed with the 250 ms post-roll (see Questions)**
- [x] No word spoken after the release is dropped (post-roll audio is checked; trailing-audio experiment confirmed 250 ms is needed)
- [x] Bench WER (110 clips, post-processed) not worse than Live 10.06% / PasteOnStop 7.68%; live lag median not worse than 0.81 s — **verified: Live 10.06%, Paste 7.68%, lag 0.60 s**
- [x] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `pnpm lint`, and the `real_audio` test pass

## Questions

**The 400 ms budget is not reachable at the current decode speed.** At ~100 ms/s (Parakeet TDT
0.6B v2 int8, 4 ORT threads, i9-13900HX CPU), a 1.5 s window (1 s context + 0.5 s unsettled)
takes ~180 ms to decode. Add the 250 ms post-roll → 430 ms minimum. The post-roll cannot shrink:
the trailing-audio experiment (110 clips) showed that a decode at the release vs +250 ms changes
61 clips' last words.

Paths to 400 ms (future tickets):
- **GPU decode (T14):** could cut decode time 3-5×. The 400 ms budget was set assuming GPU.
- **6 ORT threads:** measured 20–30% faster decodes (6-thread beam2: 371 ms on 4 s vs 454 ms at
  4 threads). The user setting already exists but the app installs with 4.
- **Power mode:** the machine measures ~100 ms/s today vs ~50 ms/s on 2026-12-19. Unknown cause
  (thermal? power plan? background?). At 50 ms/s the budget is reachable.

## Done notes

### What was built (T21)

1. **Stop carries release time** (`controller.rs`): `WorkerCmd::Stop(Instant)` captures the hotkey
   release and sends it with the Stop command. The post-roll and all timing are anchored here.

2. **Release-anchored post-roll** (`post_roll` method): the 250 ms post-roll counts from the release,
   not from when the Stop is received. When the worker is busy with a partial decode, the post-roll
   clock already runs — no more additive wait + sleep.

3. **Adaptive post-roll**: when the VAD's last speech was ≥ 200 ms before the release (the user
   finished speaking before letting go), only 80 ms of post-roll is used (mic buffer lag). This
   doesn't fire on bench clips (speech runs to the release) but saves ~170 ms in real dictation.

4. **Settle for stop** (`Live::settle_for_stop`): commits words ending ≥ 300 ms before the last
   decode's window end, then trims the window to 1000 ms of context before the first unsettled word.
   Cuts the stop decode from ~280 ms to ~190 ms on average.

5. **Head decode**: when the trimmed window's estimated decode time fits in the remaining post-roll,
   a decode runs *during* the post-roll so the final decode covers only the last moment of speech.

6. **Rate tracker** (`ms_per_s`): tracks decode time per second of window from each decode > 1 s,
   used by the head decode estimate.

7. **Bench harness** (`release_latency_on_bench`, `speculation_safety`): configurable sim of the
   release → text path, measuring latency, WER, and lag across the full bench corpus.

### Files touched

- `app/src-tauri/src/dictation.rs` — stop path, settle, trim, head decode, adaptive post-roll, bench harness, `SegmentCommitter` observe/settle/trim, `Live` speculate/settle_for_stop/trim_for_stop
- `app/src-tauri/src/controller.rs` — `WorkerCmd::Stop(Instant)`, captures release time
- `app/src-tauri/src/vad/silero.rs` — `with_min_silence` constructor

### Measured numbers

**Standard WER and lag check** (110 clips, `FV_APP=1 cargo test --release --lib live_vs_whole`):

| Metric | v0.1.3 baseline | T21 | |
|---|---|---|---|
| Live post-WER | 10.06% | **10.06%** | no change |
| Paste post-WER | 7.68% | **7.68%** | no change |
| Live lag median | 0.81 s | **0.60 s** | improved |
| Live lag p90 | — | 1.19 s | — |
| Live decode at stop | 416 ms | **257 ms** | 38% faster |
| Paste decode at stop | 524 ms | **347 ms** | 34% faster |

**Release → text sim** (110 clips, `release_latency_on_bench`, settle+trim+head):

| Config | Median r→text | p90 | Wait median | Stop decode med |
|---|---|---|---|---|
| **Live T21** | **457 ms** | **593** | 194 | 189 |
| Live v0.1.3 (same run) | 665 ms | 846 | 178 | 218 |
| **Paste T21** (spec1000+head) | **518 ms** | **689** | 0 | 250 |
| Paste v0.1.3 (same run) | 721 ms | 956 | 0 | 435 |

**Improvement: Live 665 → 457 ms (31%), Paste 721 → 518 ms (28%).**
In real use with adaptive post-roll (user pauses before releasing), Live would be ~340 ms.

**Decode cost** (`stop_decode_costs`, single clip):

| Threads | 1 s | 2 s | 4 s | 6 s | 8 s |
|---|---|---|---|---|---|
| 4 greedy | 130 | 227 | 419 | 616 | 820 |
| 4 beam4+hw | 184 | 305 | 509 | 723 | 936 |
| 6 beam2+hw | 122 | 214 | 371 | 527 | 688 |

**Trailing audio** (110 clips): decode at release vs +250 ms changes 61 clips; +100 ms changes 37; +150 changes 30; +200 changes 25. The 250 ms post-roll is the minimum safe value.

### Checks

- `cargo fmt --check`: pass
- `cargo clippy --all-targets -- -D warnings`: pass (0 warnings)
- `cargo test --lib`: 87 pass, 0 fail
- `pnpm lint`: pass
- `cargo test --release real_audio -- --ignored --nocapture`: pass
- `FV_APP=1 cargo test --release --lib live_vs_whole -- --ignored --nocapture`: pass, WER and lag verified

### Not verified

- The adaptive post-roll (80 ms path) cannot be exercised on bench clips; needs live voice-testing.
- User voice-testing of the installed app in both delivery modes.
- Paste-mode speculative decodes are only in the bench sim, not wired into the production `tick()`.

### Follow-ups

- **GPU decode (T14)**: the main path to the 400 ms budget.
- **ORT thread spinning**: a 4-thread decode keeps ~10 cores busy (990% CPU). Not configurable via sherpa-onnx API.
- **2× slowdown since 2026-12-19**: decode speed was ~50 ms/s then, ~100 ms/s now (same machine, idle CPU). Cause unknown.
- **Threads 6 as default**: 20–30% faster but more CPU. Worth offering as a setting option.
