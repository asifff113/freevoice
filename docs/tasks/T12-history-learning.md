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

## Changes to this spec (2026-12-24, approved scope from the owner)
- **Live mode is the default**, so words are typed before a dictation ends: the row is written while speaking, and
  completed on stop, cancel (Esc) and failure. A new column `outcome` says how it ended.
- **Nothing is learned without confirmation:** `preview_fix` proposes, the user ticks, `learn_fix` takes the accepted pairs.
- The diff is `learn::propose` in `learn.rs` (not `extract_fixes` in `history.rs`), with the guards described there.
- **Privacy:** delete one, clear all, and `history_on` to turn history off. Retention stays at the newest 500.
- `rusqlite` 0.44 instead of 0.32 (current version, newer bundled SQLite).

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
- [x] Every finished dictation writes a row to `history.db` before `insert_text` and prunes beyond 500 rows
- [ ] (built, not tried with a real admin window) Admin-window / `SendInput` failure leaves the finished transcript safely on the clipboard and in History
- [x] `extract_fixes` unit tests cover split/case fixes (`"deep seek" → "DeepSeek"` → `vocabulary`), phonetic fixes (`"Pokemon" → "Puku"` → `dictionary`), multi-word phrases, and punctuation-only edits (ignored)
- [x] (settings and rule checked in the built app; the spoken re-test is the owner's) Editing an item in `History.tsx` and clicking **Save & learn** updates `settings.json` and takes effect on the next dictation without restart
- [x] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint` all pass with zero warnings

## Questions

## Done notes

### Built (v0.1.7, 2026-12-24)
- `history.rs`: SQLite store + writer thread. Words are queued about once a second while speaking; before inserting, the
  worker waits at most 50 ms for the row. Rows of a crashed session are marked "interrupted" at the next start.
  A damaged file is set aside as `history.db.bak`. Newest 500 kept.
- `dictation.rs`: Esc and a lost microphone decode what is left and keep it in History. If a window refuses text while
  speaking, recording goes on and the missing part is inserted, or put on the clipboard, at the end. The error pill is
  now shown after a failed insertion (it was hidden before).
- `output/target.rs`: program name, and whether the focused window has higher rights (Windows does not reliably report
  blocked keys, so this is checked before typing).
- `learn.rs` + `postprocess/common_words.txt`: diff, guards, proposals. Everyday words only with a neighbour
  ("get commit" -> "git commit"); numbers, sentence capitals and long rewrites are not learned; each fix is tried on its
  own dictation first; other dictations with the same words are counted.
- `settings.rs`: dictionary targets that are short or everyday words are no longer hotwords (T22 lesson). This also
  applies to replacements typed in Settings. New `history_on`.
- `History.tsx`, `Settings.tsx`: search, copy, paste again, fix a word, delete, clear all, on/off. An open Settings window
  takes over learned words instead of overwriting them on Save.

### Measured
| | v0.1.6 | v0.1.7 |
|---|---|---|
| Live release -> decoded, bench sim, 22 clips, median / p90 | 376 / 450 ms | 367 / 391 ms |
| Post WER on the same clips | 15.81% | 14.89% (run-to-run timing noise; decoding is unchanged) |
| Save before insertion (500 rows, 2 kB texts), median / max | - | 0.14 / 0.37 ms |
| Queueing a save while speaking, median / max | - | 0.004 / 0.036 ms |
| Idle, model unloaded: app process private | 45 MB | 48 MB |
| Same, with its 6 WebView2 processes | 193 MB | 203 MB (above 150 MB, as before) |
| Installer | 6.46 MiB | 7.03 MiB |

The bench sim does not include the save; add 0.14 ms. An earlier 11-clip run gave 364 vs 385 ms, i.e. noise is about 20 ms.

### Checks
fmt, clippy, `cargo test` (107 passed, 0 failed, 11 ignored), `pnpm lint`, `real_audio` pass. The built exe was driven
over WebView2's debug port with a separate data folder: list, propose, confirm, `settings.json`, refuse an unproposed fix,
delete (text gone from the file), history off, clear, no dictation text in the log.

### Not verified
- With a real voice: saving during a dictation, Esc, unplugged microphone, and a learned fix on the next dictation.
- The clipboard fallback with a real administrator window. The rights check was tried on 13 open windows (none blocked)
  and on system processes (blocked).
- "Paste again" into another window.
