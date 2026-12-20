# T09-v2: Precision Paste-on-Stop Mode, 250 ms Post-Roll & Live Streaming Fixes

**Depends on:** T10 (run after T10 so `settings.rs` and `PostCtx` already include `default_pack_on` and `prev_text`).
**Assigned Builder Model:** **Opus 4.8** (in Puku AI).
**Files:**
- `app/src-tauri/src/dictation.rs`
- `app/src-tauri/src/settings.rs`
- `app/src/api.ts`
- `app/src/windows/Settings.tsx`

## Goal
> **Owner decision 2026-12-20:** `Live` is the **default** delivery mode (the owner wants words typed while speaking). `PasteOnStop` is the opt-in accuracy mode. Existing `settings.json` files without `delivery_mode` load as `Live`. See `context/DECISIONS.md`.

1. Offer **both** dictation experiences in Settings:
   - **Live Stream (`live`, default):** Types words into the focused window while speaking (existing LocalAgreement-2 streamer), now passing `prev_text` to `PostCtx` so mid-sentence false capitals and cross-chunk context rules work properly.
   - **Precision Paste-on-Stop (`paste_on_stop`, opt-in):** Transcribes VAD-closed segments in the background at each pause (so stopping still feels instant, `< 300–400 ms`), runs `postprocess::run_pipeline` once across the **complete** utterance, and pastes cleanly on stop. Cuts word errors roughly in half (`~13–15% → ~7% WER`), uses Beam-4 hotword biasing without hurting live frame pacing, and makes `Esc` cancel 100% clean.
2. Raise `POST_ROLL` from `80 ms` to **`250 ms`** on manual stop so trailing words at key release (e.g. `"Puku"`) are never clipped into sound-alikes (`"Pokemon"`).
3. Fix the **two pre-existing failing unit tests** in `dictation.rs` (`live_never_types_lone_punctuation` and `live_holds_back_punctuation_at_pauses`) so `cargo test` passes 100% green.

## Specification

### 1. `DeliveryMode` Setting (`settings.rs`, `api.ts`, `Settings.tsx`)
- In `app/src-tauri/src/settings.rs`:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
  #[serde(rename_all = "snake_case")]
  pub enum DeliveryMode {
      /// Type committed words live into the focused window while speaking (default).
      #[default]
      Live,
      /// Transcribe segments in the background and paste the cleaned text on stop (most accurate).
      PasteOnStop,
  }
  ```
- Add `pub delivery_mode: DeliveryMode` to `Settings` (default `DeliveryMode::Live`, backward-compatible via `#[serde(default)]`: a file without the field loads as `Live`). Add round-trip unit test in `settings.rs`.
- Sync `export type DeliveryMode = "paste_on_stop" | "live";` and `delivery_mode: DeliveryMode;` in `app/src/api.ts`.
- Add a `"When to insert text"` `<select>` under **Output** in `app/src/windows/Settings.tsx`:
  - `live`: `"Live while speaking (default)"` (first option)
  - `paste_on_stop`: `"When finished speaking (most accurate)"`

### 2. Post-Roll Fix (`dictation.rs`)
- Change `const POST_ROLL: Duration = Duration::from_millis(80);` to `Duration::from_millis(250);` (`finish_with` already skips `POST_ROLL` when `silence_timeout` is `true`, from T16).

### 3. Precision Paste-on-Stop Mode (`DeliveryMode::PasteOnStop` in `dictation.rs`)
- **Beam width 4 for hotwords in `PasteOnStop`:**
  - Change `Worker.engine_key` from `(String, u32, bool)` to `(String, u32, i32)` (`(model_id, threads, beam_width)` where `0` = greedy when no hotwords, `2` = beam-2 when `Live` + hotwords, `4` = beam-4 when `PasteOnStop` + hotwords).
  - Because `PasteOnStop` decodes once per VAD pause instead of 4× per second, Beam-4 costs negligible latency while preventing rare OOV hotwords (`"Puku"`, `"DeepSeek Flash"`) from being pruned early.
- **During `Worker::tick()` when `delivery_mode == DeliveryMode::PasteOnStop`:**
  - Still feed audio to Silero VAD (`vad.accept`) and emit 32 ms `mic_level` wave events.
  - Decode finished VAD segments (`decode_finished_segments()`) in the background as pauses occur, keeping the ~2 s acoustic overlap `ctx` across pauses via `Live::segment_end` (or clean segment accumulator) so pause boundaries don't split phrases or hallucinate false periods.
  - **Skip** 250 ms partial decodes (`decode_partial()`) and **skip** live `type_pending(false)` key injection while recording.
  - On `Cancel` (`Esc`), discard the session cleanly—nothing was typed into the user's window.
- **On `finish_with(true, silence_timeout)` when `delivery_mode == DeliveryMode::PasteOnStop`:**
  - Flush VAD, decode the final segment, and call `s.live.end()`.
  - Run `crate::postprocess::run_pipeline(&s.live.text, &ctx)` **once** on the complete raw transcript (`ctx.prev_text = None`).
  - If the cleaned output is non-empty, append a trailing `' '` when `settings.add_trailing_space` is `true`, and insert in one shot via `crate::output::inserter::insert_text(&out, settings.insert_mode)`.

### 4. `prev_text` Tracking in `DeliveryMode::Live`
- Add `typed_out: String` to `Session` (recording the exact post-processed text already typed into the focused window during the current live session).
- In `type_pending`, set `ctx.prev_text = (!s.typed_out.is_empty()).then(|| s.typed_out.clone())` before calling `postprocess::run_pipeline`, and append the newly typed `text` to `s.typed_out`.

### 5. Fix Both Pre-Existing Failing `Live` Unit Tests in `dictation.rs`
1. **`live_never_types_lone_punctuation` failure (`left: "GPT Astra"`, `right: "Chat GPT Astra"`):**
   - **Root cause:** When an initial breath/click segment decodes as `"."` (no alphanumeric chars) while `self.text.is_empty()`, `Live::apply` strips `"."` so nothing is typed, **but `self.seg.finish` already stored `"."` in `committed` with `committed_ms = 1480 ms` and kept `self.ctx`**. On the next segment (`"Chat GPT Astra."`), `SegmentCommitter::cut` sees `|0 - 1480| > CUT_TOLERANCE_MS` and uses `time_cut` to chop off `"Chat"`!
   - **Fix:** In `Live::partial` and `Live::segment_end`, if `self.text.is_empty()` and the decoded `text` contains **no alphanumeric characters** (`!text.chars().any(char::is_alphanumeric)`), treat it as non-speech noise: do **not** update `self.seg` or `self.ctx` (advance `done_until` in `segment_end` and return).
2. **`live_holds_back_punctuation_at_pauses` failure (`left: "I asked chat GPT Astra is great"`, `right: "... Then we"`):**
   - **Root cause:** In `SegmentCommitter::cut`, `align(&self.committed, n)` finds an **exact** prefix match (`"Astra is great"` at `j = 3`), but the test's `fake()` helper distributes word times uniformly across the growing window, shifting `"great"` from `1400 ms` to `2350 ms` (`> CUT_TOLERANCE_MS`), causing `cut` to discard a unique exact letter match in favor of `time_cut`!
   - **Fix:** `time_cut` exists only to disambiguate when `self.committed` fails to match cleanly or matches at multiple repeated positions (e.g. `"I said Opus 5.5. I said Opus 5.5."`). When `align` finds a **unique** low-edit-distance match (e.g. edit distance `0`, or unique best match in `n`), trust `align` instead of overriding it with `time_cut`; only fall back to `time_cut` when there are tied/ambiguous matches or high edit distance relative to `committed` length. Verify both `live_holds_back_punctuation_at_pauses` and `cut_disambiguates_repeated_phrase_by_time` (and all other existing `dictation::tests`) pass!

## Acceptance criteria
- [x] `DeliveryMode` (`live` default, `paste_on_stop` selectable) round-trips through `settings.rs`, `api.ts`, and `Settings.tsx`
- [x] `PasteOnStop` skips 250 ms partial decodes, uses Beam-4 when hotwords exist, runs `run_pipeline` once across the whole transcript on stop, and inserts cleanly (`Esc` leaves zero characters)
- [x] `Live` passes `prev_text` into `PostCtx` so mid-sentence chunks get accurate casing and context rules
- [x] `POST_ROLL` is `250 ms` on manual stop (skipped on silence timeout)
- [x] **All** unit tests in `cargo test` pass with **0 failures** (including `live_never_types_lone_punctuation`, `live_holds_back_punctuation_at_pauses`, and new tests for `PasteOnStop` / `DeliveryMode`)
- [x] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint` all pass with zero warnings

## Questions

- §3 says "skip 250 ms partial decodes" in `PasteOnStop`. Measured: a 14.3 s clip with no VAD pause then had to be decoded whole on stop (1502 ms). Built instead: paste-on-stop runs partial decodes (typed nothing) only once the open window reaches `PASTE_WINDOW_MS` = 6 s, so the window moves like in Live and the decode on stop stays bounded (same clip: 356 ms). Shorter speech between pauses is still decoded once, whole.

## Done notes
**2026-12-20, Claude Opus 5.5 (Lead), v0.1.3.** Owner decision: `Live` is the default (spec edited above, `context/DECISIONS.md`).

**Built**
- `settings.rs`: `DeliveryMode { #[default] Live, PasteOnStop }` (`"live"` / `"paste_on_stop"`), `Settings::delivery_mode`; a file without the field loads as `Live` (test `delivery_mode_defaults_to_live_and_round_trips`).
- `api.ts` + `Settings.tsx`: "When to insert text" under Output: "Live while speaking (default)" first, "When finished speaking (most accurate)".
- `dictation.rs`: `POST_ROLL` 80 → 250 ms (manual stop only; silence auto-stop still skips it). `engine_key` is `(model, threads, beam width)` via `beam_width()` (0 greedy / 2 Live+hotwords / 4 paste+hotwords) and `decode_options()`; a settings change that alters the key reloads the model right away (if it was loaded). Session snapshots `mode`. PasteOnStop: VAD feed + wave events as before, segments decoded at pauses through `Live::segment_end` (2 s context kept), no typing while recording, partials only when the window passes 6 s (see Questions), on stop `paste_text()` runs `run_pipeline` once over the whole transcript (`at_end`, no `prev_text`) and `insert_text(.., insert_mode)` once. Esc drops the session; nothing was typed. Live: `Session::typed_out` + `chunk_ctx()` pass the text typed so far as `prev_text` (cleared when the user types or switches window, like the held-back period).
- `Live`/`SegmentCommitter` code is unchanged, so live commit behaviour and live typing lag are identical to v0.1.2.
- §5: both tests already passed at the start (75/75 green), nothing changed there.
- Side effect of `prev_text` in Live (from `format.rs`): mid-dictation chunks such as `". Then we"` no longer lose the held-back full stop and the space before them (with `prev_text = None` the T17 leading-punctuation guard stripped them); false capitals after a pause mid-sentence are lowercased.
- New tests: `beam_width_by_mode`, `partials_by_mode_and_window`, `post_roll_is_250_ms`, `live_chunk_uses_prev_text`, `paste_text_runs_the_pipeline_once`, `paste_on_stop_builds_text_from_pauses_only`. `simulate_live` gained a paste-on-stop mode, and `live_vs_whole_on_bench` gained a paste-on-stop row, stop-decode times and `FV_APP=1` (default-settings hotwords, beam 2 live / 4 paste).

**Checks:** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (82 passed, 0 failed, 6 ignored), `pnpm lint`, all clean. `cargo test --release real_audio -- --ignored --nocapture` passes.

**Measured** (`FV_APP=1 cargo test --release --lib live_vs_whole -- --ignored --nocapture`, i9-13900HX CPU):
- WER, all 110 bench clips (1471 words): whole-clip decode 8.43%; Live raw 10.81% / post-processed 10.06%; PasteOnStop raw 8.23% / post-processed **7.68%**. On a 22-clip subset (`FV_STEP=5`) both post-processed were 9.48% (paste raw 11.31% vs live 10.70%), so the gain shows on the full set, not on every subset.
- Decode at stop (the decode part of release → text; add 250 ms post-roll, pipeline < 2 ms and insert), 22 clips on an idle CPU: Live median 416 / p90 522 / max 544 ms; PasteOnStop median 524 / p90 715 / max 740 ms. **Neither meets the 400 ms release → text budget.** Live was over it in v0.1.2 too (same decode); the ticket's 250 ms post-roll adds 170 ms to both modes. (The full 110-clip run gave about 2x these times, because a `llama-server` process was using the CPU at the same time.)
- Live lag, first seen → typed: median 0.81 s, p90 1.36 s (22 clips, idle).
- Real-audio test: PasteOnStop on `ai_prompts_060` (14.3 s, no pause) at stop 1502 ms before the 6 s window rule, 356 ms after.

**Not verified:** in-app release → text timing (needs the owner to dictate; the app logs `total_ms` in "dictation done"); Esc in PasteOnStop leaving zero characters in a real window; Beam-4 on OOV words like "Puku" by ear; History save before insert (the worker still emits `transcript_ready` with `id: 0`; no SQLite write exists yet, out of scope).
