# T09-v2: Precision Paste-on-Stop Mode, 250 ms Post-Roll & Live Streaming Fixes

**Depends on:** T10 (run after T10 so `settings.rs` and `PostCtx` already include `default_pack_on` and `prev_text`).
**Assigned Builder Model:** **Opus 4.8** (in Puku AI).
**Files:**
- `app/src-tauri/src/dictation.rs`
- `app/src-tauri/src/settings.rs`
- `app/src/api.ts`
- `app/src/windows/Settings.tsx`

## Goal
1. Offer **both** dictation experiences in Settings:
   - **Precision Paste-on-Stop (`paste_on_stop`, default):** Transcribes VAD-closed segments in the background at each pause (so stopping still feels instant, `< 300–400 ms`), runs `postprocess::run_pipeline` once across the **complete** utterance, and pastes cleanly on stop. Cuts word errors roughly in half (`~13–15% → ~7% WER`), uses Beam-4 hotword biasing without hurting live frame pacing, and makes `Esc` cancel 100% clean.
   - **Live Stream (`live`):** Types words into the focused window while speaking (existing LocalAgreement-2 streamer), now passing `prev_text` to `PostCtx` so mid-sentence false capitals and cross-chunk context rules work properly.
2. Raise `POST_ROLL` from `80 ms` to **`250 ms`** on manual stop so trailing words at key release (e.g. `"Puku"`) are never clipped into sound-alikes (`"Pokemon"`).
3. Fix the **two pre-existing failing unit tests** in `dictation.rs` (`live_never_types_lone_punctuation` and `live_holds_back_punctuation_at_pauses`) so `cargo test` passes 100% green.

## Specification

### 1. `DeliveryMode` Setting (`settings.rs`, `api.ts`, `Settings.tsx`)
- In `app/src-tauri/src/settings.rs`:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
  #[serde(rename_all = "snake_case")]
  pub enum DeliveryMode {
      /// Transcribe segments in the background and paste the cleaned text on stop (most accurate).
      #[default]
      PasteOnStop,
      /// Type committed words live into the focused window while speaking.
      Live,
  }
  ```
- Add `pub delivery_mode: DeliveryMode` to `Settings` (default `DeliveryMode::PasteOnStop`, backward-compatible via `#[serde(default)]`). Add round-trip unit test in `settings.rs`.
- Sync `export type DeliveryMode = "paste_on_stop" | "live";` and `delivery_mode: DeliveryMode;` in `app/src/api.ts`.
- Add a `"When to insert text"` `<select>` under **Output** in `app/src/windows/Settings.tsx`:
  - `paste_on_stop`: `"When finished speaking (most accurate, recommended)"`
  - `live`: `"Live while speaking"`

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
- [ ] `DeliveryMode` (`paste_on_stop` default, `live` selectable) round-trips through `settings.rs`, `api.ts`, and `Settings.tsx`
- [ ] `PasteOnStop` skips 250 ms partial decodes, uses Beam-4 when hotwords exist, runs `run_pipeline` once across the whole transcript on stop, and inserts cleanly (`Esc` leaves zero characters)
- [ ] `Live` passes `prev_text` into `PostCtx` so mid-sentence chunks get accurate casing and context rules
- [ ] `POST_ROLL` is `250 ms` on manual stop (skipped on silence timeout)
- [ ] **All** unit tests in `cargo test` pass with **0 failures** (including `live_never_types_lone_punctuation`, `live_holds_back_punctuation_at_pauses`, and new tests for `PasteOnStop` / `DeliveryMode`)
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint` all pass with zero warnings

## Questions

## Done notes
