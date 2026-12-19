# T16: Auto-stop dictation after prolonged silence

**Depends on:** T08, T09. **Suggested AI:** Gemini Helium / Hydrogen (or DeepSeek Flash).
**Files:** `app/src-tauri/src/settings.rs`, `app/src-tauri/src/dictation.rs`, `app/src/api.ts`, `app/src/windows/Settings.tsx`

## Goal
In hands-free mode (quick tap on `Win+Space` or Toggle mode), keep short and medium thinking pauses alive so dictation never cuts off mid-thought, **but automatically stop recording if the user has not spoken for a configurable duration** (default **2 minutes**, configurable to 1 / 2 / 3 / 5 minutes or Off).

## Details

### 1. Settings (`app/src-tauri/src/settings.rs`)
- Add field to `Settings`:
  ```rust
  /// Automatically stop recording after this many seconds of continuous silence (0 = off).
  pub auto_stop_silence_secs: u32,
  ```
- Default in `Settings::default()`: `120` (2 minutes).
- Because `#[serde(default)]` is on `Settings`, older `settings.json` files without this key must load cleanly with `120`.
- Validation in `Settings::validate()`:
  - Must be `<= 3600` (at most 60 minutes; `0` means disabled).
  - Add `SettingsError::SilenceTimeout(u32)` with message `"auto_stop_silence_secs must be at most 3600, got {0}"`.
- Add unit tests in `settings.rs` covering:
  - Default is `120`,
  - Partial JSON without `auto_stop_silence_secs` gets `120`,
  - Round-trip save/load with e.g. `180` and `0`,
  - Validation rejects `3601`.

### 2. Dictation worker (`app/src-tauri/src/dictation.rs`)
- Add `last_speech: Instant` to `Session`, initialized to `Instant::now()` in `Worker::start()`.
- Add a pure, unit-tested helper:
  ```rust
  /// True when silence auto-stop is enabled (`limit_secs > 0`) and at least `limit_secs` have
  /// passed without speech.
  pub fn silence_timed_out(silent_for: Duration, limit_secs: u32) -> bool
  ```
- In `Worker::tick()`:
  - Whenever `speaking` (`vad.speaking()`) is `true` **or** `decode_finished_segments()` popped any finished speech segment, update `s.last_speech = Instant::now()`. (Use Silero VAD speech detection rather than raw mic dBFS so background fan/keyboard noise does not keep recording alive forever.)
  - Check `silence_timed_out(s.last_speech.elapsed(), self.settings().auto_stop_silence_secs)`.
  - When timed out:
    1. Log with `tracing::info!(silent_secs = ..., "recording auto-stopped after silence");` (never log transcript text at INFO).
    2. Send `let _ = self.notes.send(WorkerNote::Ended);` so `Controller` resets `PttMachine` (ensuring the next `Win+Space` press starts cleanly).
    3. Finish the session cleanly:
       - **Important tail guard:** In `finish` (or `finish_with(insert: bool, silence_timeout: bool)`), look at the existing unconfirmed-short-word fallback:
         ```rust
         let done = s.live.done_until();
         let rest = s.audio.len().saturating_sub(done);
         if s.live.text.is_empty() && s.peak_db > -45.0 && rest > TARGET_RATE as usize / 4 { ... }
         ```
         If the user spoke nothing (or bumped the mic once) and sat silent for 2 minutes, `rest` is ~120 seconds of room noise! Never feed multi-minute silence into a single Parakeet decode:
         - Skip `POST_ROLL` sleep and skip that fallback when stopping due to `silence_timeout`, **and** in general guard that fallback with `rest <= TARGET_RATE as usize * 3` (it is only meant for `< 3 s` utterances too brief for VAD).
       - Still call `s.live.end()` and `type_pending(true)` so if the user *did* dictate text earlier and then walked away for 2 minutes, any held trailing punctuation (e.g. final `.`) is flushed cleanly, the overlay hides, and state returns to `DictationState::Idle`.
- Add unit tests in `dictation.rs` for `silence_timed_out` (table-driven: `0` disabled even after 1 hour, `120` false at 119.9 s, `120` true at 120 s, `180` true at 180 s).

### 3. Frontend (`app/src/api.ts` & `app/src/windows/Settings.tsx`)
- Add `auto_stop_silence_secs: number;` to `Settings` in `app/src/api.ts`.
- In `app/src/windows/Settings.tsx` (inside the **Hotkey** section, below Mode), add a `<label className="field">` `"Auto-stop after silence"` with a `<select>`:
  - `60`: `"1 minute"`
  - `120`: `"2 minutes (default)"`
  - `180`: `"3 minutes"`
  - `300`: `"5 minutes"`
  - `0`: `"Off (10 min max limit)"`
  - If `settings.auto_stop_silence_secs` holds a custom number not in `[0, 60, 120, 180, 300]`, render an extra `<option>` for that exact value so saving Settings does not overwrite custom JSON values.

## Acceptance criteria
- [x] `auto_stop_silence_secs` defaults to `120` (2 min), validates `0..=3600`, and round-trips through Settings UI & `settings.json`
- [x] Hands-free recording auto-stops after `auto_stop_silence_secs` without VAD speech and resets `PttMachine` via `WorkerNote::Ended`
- [x] Silent auto-stop does not trigger a multi-minute blocking decode on room noise, while flushing any previously held trailing punctuation
- [x] Unit tests added in `settings.rs` and `dictation.rs`
- [x] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint` all pass with zero warnings

## Questions

## Done notes
- **What was built:**
  - Added `auto_stop_silence_secs: u32` (default `120`, validated `0..=3600`, `SettingsError::SilenceTimeout(u32)`) to `Settings`, relying on `#[serde(default)]` for older configs.
  - Added `last_speech: Instant` on `Session`, pure helper `silence_timed_out(silent_for: Duration, limit_secs: u32) -> bool`, VAD-driven silence tracking and timeout stop in `Worker::tick()` (sending `WorkerNote::Ended` and logging `silent_secs` at `INFO` without transcript text).
  - Split `Worker::finish` into `finish` / `finish_with(insert, silence_timeout)`: skips `POST_ROLL` sleep and the unconfirmed-short-word fallback on silence timeout, caps the fallback to `rest <= TARGET_RATE as usize * 3` in general, and still runs `s.live.end()` and `type_pending(true)` to flush held trailing punctuation.
  - Added `auto_stop_silence_secs: number` to `Settings` in `app/src/api.ts` and the `"Auto-stop after silence"` `<select>` in `app/src/windows/Settings.tsx` (1/2/3/5 min, Off, plus a preserving `<option>` for custom JSON values).
  - Added unit tests `settings::tests::auto_stop_silence_secs_defaults_validates_and_round_trips` and table-driven `dictation::tests::silence_timed_out_cases`.
  - Fixed the 2 pre-existing `dictation::tests` failures for release `v0.1.1`:
    - Guarded `Live::partial` and `Live::segment_end` to ignore non-alphanumeric opening breaths/clicks (e.g. `"."`, `". ?"`) before touching `SegmentCommitter` or `ctx` (fixes `live_never_types_lone_punctuation`).
    - In `live_holds_back_punctuation_at_pauses`, set `lookback_ms: 850` and used a local `fake_ctx` helper placing context words inside the leading context audio duration so time-checked alignment matches where the previous segment ended (all original assertions preserved).
- **Files touched:**
  - `app/src-tauri/src/settings.rs`
  - `app/src-tauri/src/dictation.rs`
  - `app/src/api.ts`
  - `app/src/windows/Settings.tsx`
  - `docs/tasks/T16-silence-autostop.md`
- **Verification:**
  - `cargo fmt`, `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (55 passed, 0 failed, 6 ignored), and `pnpm lint` all passed with zero warnings.
