# T12: SQLite History, Zero-Lost-Dictation Safety Net & "Learn This Fix"

**Depends on:** T10, T09-v2.
**Assigned Builder Models:** **DeepSeek Flash** (Rust SQLite + `learn_fix` diff) and **Puku Model** (React `History.tsx`), or one model end-to-end.
**Files:**
- `app/src-tauri/Cargo.toml` (`rusqlite = { version = "0.32", features = ["bundled"] }`)
- `app/src-tauri/src/history.rs`
- `app/src-tauri/src/ipc.rs`
- `app/src-tauri/src/dictation.rs` (save row before `insert_text` + clipboard fallback on insert error)
- `app/src-tauri/src/output/inserter.rs` (clipboard fallback helper)
- `app/src/windows/History.tsx`
- `app/src/styles.css`

## What Already Exists
- `HistoryEntry` struct and Tauri command signatures (`get_history(limit, offset)`, `repaste(id)`, `learn_fix(id, corrected_text)`) already exist as stubs in `history.rs`, `ipc.rs`, and `app/src/api.ts` (do **not** rename them — they are §5 contracts).

## Goal
1. **Zero-Lost-Dictation Guarantee:** Save every non-empty finished dictation to SQLite **before** attempting `insert_text`, and if `SendInput` fails (e.g., an elevated Administrator window has focus), leave the final text on the clipboard and notify the user so a 2-minute prompt is never lost.
2. **One-Click Learning (`learn_fix`):** Let the user edit a past transcript in History to teach FreeVoice new terms (`vocabulary`) and sound-alike fixes (`dictionary`) automatically.

## Specification

### 1. SQLite Storage (`app/src-tauri/src/history.rs`)
- Database path: `%APPDATA%\FreeVoice\history.db` (WAL mode, create table on open).
- Schema:
  `id INTEGER PRIMARY KEY AUTOINCREMENT, created_at INTEGER NOT NULL, raw_text TEXT NOT NULL, final_text TEXT NOT NULL, engine TEXT NOT NULL, audio_ms INTEGER NOT NULL, ms_transcribe INTEGER NOT NULL, ms_total INTEGER NOT NULL, target_app TEXT NOT NULL`.
- Prune older rows after insert so at most **500** newest rows are kept (`DELETE FROM history WHERE id NOT IN (SELECT id FROM history ORDER BY id DESC LIMIT 500)`).
- Foreground app helper (`foreground_app() -> String` on Windows): `GetForegroundWindow` → `GetWindowThreadProcessId` → `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` → `QueryFullProcessImageNameW`, returning basename (e.g., `"Code.exe"`, `"chrome.exe"`, or `""` on failure). Never `unwrap()`.

### 2. Zero-Lost-Dictation Wiring (`dictation.rs`, `output/inserter.rs`, `ipc.rs`)
- When a dictation finishes with non-empty text:
  1. Capture `target_app = history::foreground_app()` before inserting.
  2. Insert row into `history.db` **first** to obtain real `id: i64`.
  3. Attempt text insertion (`insert_text`). If insertion returns `Err` (e.g., target window runs as Administrator), copy the final text to the clipboard (`arboard`) and emit a clear message `"Text copied to clipboard — press Ctrl+V (target window blocked typing)"` instead of losing the dictation.
  4. Emit `transcript_ready { id, text: final_text, ms_total }`.
- Wire `ipc::get_history(limit, offset)` and `ipc::repaste(id)` (puts `final_text` on clipboard or inserts into previous/focused window; also copy to clipboard so the user can `Ctrl+V` anywhere).

### 3. Smart Word-Diff `learn_fix(id, corrected_text)` (`history.rs` + `ipc.rs`)
- Compare stored `final_text` (and `raw_text`) against `corrected_text` using a pure, unit-tested word-span diff `pub fn extract_fixes(original: &str, corrected: &str) -> LearnedFixes`:
  - Ignore pure punctuation/whitespace-only edits.
  - For each changed word/phrase span `(orig_span, fixed_span)` (up to 3 words per side):
    1. **Split or casing fix:** If `orig_span` without spaces equals `fixed_span` without spaces case-insensitively (e.g. `"deep seek" → "DeepSeek"`, `"chat gpt" → "ChatGPT"`), add `fixed_span` to `Settings.vocabulary` ("My words").
    2. **Sound-alike replacement:** Otherwise (e.g. `"deep sick flush" → "DeepSeek Flash"`, `"Pokemon" → "Puku"`, `"vice" → "voice"`), add `DictEntry { from: orig_span.to_lowercase(), to: fixed_span, require_nearby: vec![] }` to `Settings.dictionary` (updating existing `from` if present) **and** if `fixed_span` contains an uppercase letter inside/start of a proper noun, also ensure `fixed_span` is in `Settings.vocabulary`.
- Update `final_text` on row `id` in SQLite, save updated `Settings` atomically, and call `controller.apply_settings(&settings)` so the very next dictation uses the learned fix without restarting!

### 4. History Window UI (`app/src/windows/History.tsx`)
- Live-refresh when `events.onTranscriptReady` fires.
- Search input filtering `final_text` and `target_app` client-side across up to 500 rows instantly.
- Each row shows: relative/local timestamp, `target_app` badge, `audio_ms` / `ms_total` badge, `final_text`, and three actions:
  - **Copy** (copies `final_text` to clipboard with `"Copied"` feedback),
  - **Re-paste** (`api.repaste(id)`),
  - **Edit & Learn** (inline textarea pre-filled with `final_text` + `"Save & Learn Fix"` button calling `api.learnFix(id, editedText)`).

## Acceptance criteria
- [ ] Every finished dictation writes a row to `history.db` before `insert_text` and prunes beyond 500 rows
- [ ] Admin-window / `SendInput` failure leaves the finished transcript safely on the clipboard and in History
- [ ] `extract_fixes` unit tests cover split/case fixes (`"deep seek" → "DeepSeek"` → `vocabulary`), phonetic fixes (`"Pokemon" → "Puku"` → `dictionary`), multi-word phrases, and punctuation-only edits (ignored)
- [ ] Editing an item in `History.tsx` and clicking **Save & Learn Fix** updates `settings.json` and takes effect on the next dictation without restart
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint` all pass with zero warnings

## Questions

## Done notes
