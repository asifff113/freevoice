# T17: Eliminate Unnecessary & Leading Full Stops, Thinking-Pause Splits & Sentence-Flow Bugs

**Depends on:** T10, T09-v2 (can also have its `dictation.rs` + `silero.rs` guards applied standalone if prioritized first).
**Assigned Builder Model:** **Opus 4.8** (in Puku AI) or **Gemini Carbon / Helium**.
**Files:**
- `app/src-tauri/src/dictation.rs`
- `app/src-tauri/src/vad/silero.rs`
- `app/src-tauri/src/hotkey/ll_hook.rs`
- `app/src-tauri/src/postprocess/format.rs`
- `app/src-tauri/src/postprocess/mod.rs`
- `app/src-tauri/src/settings.rs`
- `app/src/api.ts`
- `app/src/windows/Settings.tsx`

## Goal
Eliminate every source of unwanted full stops (`.`) and orphan punctuation in real-world daily dictation—specifically:
1. **Mid-sentence orphan dot / comma (`"so my model is . Free voice"`, `"ever the ,"`):** Never emit standalone space-prefixed punctuation tokens from mid-session breaths, clicks, or window shifts.
2. **Full stop at the start of a sentence (`. One more thing...`):** Never start a fresh utterance, a new line after `Enter`/typing, or a newly focused window/input box with `.`, `,`, `;`, `:`, `?`, or `!` (while keeping dot-prefixed tech terms like `.env` and `.gitignore` intact).
3. **False full stop + capital letter after a 350–600 ms thinking pause (`"put a full. Even where"`):** Fix `SegmentCommitter::finish` and `Live::apply` so a pause-induced period in `before_prev` never overrides a continuation decode, and raise Silero VAD `MIN_SILENCE_S` so natural hesitations do not constantly chop sentences.
4. **User control over utterance-final periods (`TrailingPeriodMode`):** Let the user choose `Auto` (default), `Always`, or `Never` for automatic utterance-ending periods.

## Specification

### 1. Mid-Session Breath & Orphan-Punctuation Guard (`app/src-tauri/src/dictation.rs`)
- **Problem:** Currently `Live::partial`, `Live::segment_end`, and `Live::apply` only filter out non-alphanumeric tokens (`!text.chars().any(char::is_alphanumeric)`) when `self.text.is_empty()`. Once `self.text` is non-empty, a breath or tail misalignment decoded as `"."` or `","` enters `words` and `append_words(&mut self.text, &words)` pushes `" ."` or `" ,"` with a leading space!
- **Fix:**
  1. In `Live::partial` and `Live::segment_end`: if `self.ctx.is_empty()` and `!text.chars().any(char::is_alphanumeric)`, ignore the decode completely (in `segment_end`, advance `self.done_until = self.done_until.max(range.end)` and return) **even when `!self.text.is_empty()`**.
  2. In `Live::apply`: strip or merge standalone punctuation-only entries in `words` (`!w.chars().any(char::is_alphanumeric)`) **unconditionally** (not just when `self.text.is_empty()`):
     - Drop lone noise punctuation tokens (`"."`, `".."`, `","`, `"?"`) so `append_words` **never** appends `' '` followed by a bare punctuation mark.

### 2. Fix Thinking-Pause Period Bias in `SegmentCommitter::finish` & `Live::apply` (`dictation.rs`)
- **Problem:** When Silero VAD closes a segment at a pause, Parakeet decodes audio ending in silence and almost always appends `"."` (e.g. `"so my model is."`). `Live::apply` holds `"."` in `self.pending_punct`, **but** `SegmentCommitter::finish` stores `n` (with `"is."` still carrying `"."`) in `self.newest`. On the next decode after speech resumes (`"my model is FreeVoice"`), `before` (newest decode) drops the period (`"is"`), while `before_prev` (`self.newest` from the pause!) still has `"is."`, causing `[a, b].find(!p.is_empty())` to insert the false period anyway.
- **Fix:**
  1. In `SegmentCommitter::finish`: strip trailing tentative sentence-end `.` from the final word stored into `self.newest` (via `keep_from`) so the pre-pause silence artifact cannot vote for a period on the next decode.
  2. In `Live::apply`: when resolving `held = std::mem::take(&mut self.pending_punct)` (with `suffix.is_empty()`):
     - If `before` (the newest decode that actually hears both the pre-pause context and the post-pause continuation words) is `Some(b_new)`: use `trailing_punct(b_new)` directly! If Parakeet, hearing the continuation, dropped the `.`, `trailing_punct(b_new)` is `""` and the false period is cleanly discarded.
     - Only fall back to `before_prev` when `before` is `None`.
     - When **both** `before` and `before_prev` are `None` (no context overlap) and `held == "."`: inspect the first new word in `words`. If its lowercase alphabetic form is a clear clause-continuation word (`"and"`, `"or"`, `"but"`, `"because"`, `"so"`, `"that"`, `"which"`, `"where"`, `"when"`, `"while"`, `"though"`, `"although"`, `"if"`, `"to"`, `"for"`, `"with"`, `"of"`, `"in"`, `"on"`, `"as"`, `"than"`, `"even"`), drop `held` (`""`) instead of inserting a period before it!

### 3. Hands-Free Keyboard & Window-Focus Reset (Never Type `.` at Start of New Line/Box)
- **Problem:** In hands-free `Live` mode (`Win+Space` quick tap), `pending_punct = "."` remains buffered after sentence 1. If the user presses `Enter` (sending a chat message or starting a new line), `Backspace`, `Tab`, arrows, or clicks into another window/input box and speaks again, FreeVoice flushes `pending_punct` first—typing `. Next sentence` right at the start of the new sentence!
- **Fix:**
  1. In `app/src-tauri/src/hotkey/ll_hook.rs`: add `pub static USER_KEY_SEQ: AtomicU64 = AtomicU64::new(0);`. Inside the `WH_KEYBOARD_LL` callback, whenever `RECORDING.load(Ordering::Relaxed)` is `true` and a **non-injected** (`(kb.flags & LLKHF_INJECTED) == 0`) key-down arrives that is **not** part of the active dictation hotkey / `Esc`, execute `USER_KEY_SEQ.fetch_add(1, Ordering::Relaxed)` (lock-free, zero allocation).
  2. In `Session` (`dictation.rs`): store `last_key_seq: u64` and `last_hwnd: usize` (current `GetForegroundWindow` raw pointer as `usize` on Windows, `0` in non-Windows tests).
  3. In `Worker::tick()` / before `type_pending`: if `s.typed > 0` and either `USER_KEY_SEQ` changed or foreground `HWND` changed since the last typed chunk:
     - Clear `s.live.discard_pending_punct_and_context()` (drops `pending_punct`, clears `ctx` / resets `typed_out` sentence boundary so `typed_before` acts as a fresh line start without losing `audio`/`done_until` offsets).
     - The next spoken words start a clean sentence with **zero** leading `.`!

### 4. Raise VAD Pause Threshold for Natural Thinking Pauses (`app/src-tauri/src/vad/silero.rs`)
- Change `pub const MIN_SILENCE_S: f32 = 0.35;` to **`0.60`** (`600 ms`).
  - Why safe for latency: in `Live` mode, 250 ms partial decodes still commit words continuously without waiting for VAD segment close; in `PasteOnStop` mode, `finish_with` calls `vad.flush()` immediately on hotkey release, so release-to-text latency remains `< 300–400 ms`.

### 5. Leading-Punctuation Invariant & `TrailingPeriodMode` (`format.rs` + `settings.rs` + `Settings.tsx`)
- In `app/src-tauri/src/settings.rs`:
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
  #[serde(rename_all = "snake_case")]
  pub enum TrailingPeriodMode {
      /// Keep end period on full sentences (4+ words), strip on short 1-3 word phrases unless spoken "full stop".
      #[default]
      Auto,
      /// Always keep Parakeet's utterance-final period.
      Always,
      /// Strip utterance-final period (unless spoken "full stop"); keep '?' and '!'.
      Never,
  }
  ```
  - Add `pub trailing_period: TrailingPeriodMode` to `Settings` (`#[serde(default)]`) and pass it into `PostCtx` (`pub trailing_period: TrailingPeriodMode`, plus `pub is_utterance_end: bool` or apply at final utterance / `at_end`).
  - Sync `TrailingPeriodMode` (`"auto" | "always" | "never"`) in `app/src/api.ts` and add a `"Sentence-end full stop"` selector in `app/src/windows/Settings.tsx`.
- In `app/src-tauri/src/postprocess/format.rs`:
  1. **Orphan & duplicate punctuation cleanup:** Collapse `" ."` → `"."`, `" ,"` → `","`, `".."` → `"."` (preserving exact `"..."` ellipsis if 3 dots), `",."` / `".,"` → `"."`.
  2. **Hard Leading-Punctuation Guard:** When `ctx.prev_text.is_none()` (start of an utterance or fresh line after key/window reset), strip any leading `[.,;:?!]+` and following spaces from the start of the text—**except** when `.` is immediately followed (no space) by ASCII word characters forming a dot-token such as `.env`, `.gitignore`, `.toml`, `.rs`, or any entry in `ctx.vocabulary` starting with `.`!
     - Example: `". Free voice"` → `"Free voice"` (and capitalized to `"Free voice"` / `"FreeVoice"`), `".. hello"` → `"Hello"`, `".env file"` → `".env file"`.
  3. **`TrailingPeriodMode` enforcement (when `at_end` / full utterance):**
     - `Always`: keep trailing `.`.
     - `Never`: if output ends with a single `.` (not `...`, not an abbreviation/dot-term in `ctx.vocabulary`, and not explicitly spoken `"full stop"`), strip the trailing `.` (keep `?` and `!`).
     - `Auto`: strip trailing `.` when the utterance has `<= 3` words and contains no internal sentence boundary (`.`, `?`, `!`, `\n`), keeping it on longer complete sentences.

## Acceptance criteria
- [ ] Table-driven regression tests in `dictation.rs` and `postprocess/format.rs` reproduce and pass:
  - Mid-session lone `"."` / `","` decode (`"so my model is"` + `"."` + `"Free voice"` → `"so my model is Free voice"`, **never** `"so my model is . Free voice"`)
  - Thinking-pause continuation (`"so my model is."` at pause followed by `"my model is FreeVoice"` → `"so my model is FreeVoice"`, period dropped!)
  - True two-sentence pause (`"The model works well."` at pause followed by `"The model works well. Next we test it."` → `"The model works well. Next we test it."`)
  - Hands-free user keypress / `HWND` change clears `pending_punct` so the next sentence **never** starts with `. `
  - Leading punctuation guard strips `". Hello"`, `" . Free voice"`, `", test"` while preserving `".env is ignored"` and `".gitignore"`
  - `TrailingPeriodMode` (`Auto`, `Always`, `Never`) works as specified while preserving `?`, `!`, and explicit `"full stop"` command
- [ ] `MIN_SILENCE_S` in `vad/silero.rs` is `0.60`
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test` (0 failures), and `pnpm lint` all pass

## Questions

## Done notes
