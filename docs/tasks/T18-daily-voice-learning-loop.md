# T18: Daily Personal Voice Learning Loop (Opt-In Audio Clip Store, 1-Click Clipboard Fix & Bench Sync)

**Depends on:** T12 (SQLite History & basic `learn_fix`).
**Assigned Builder Models:** **DeepSeek Flash** (Rust SQLite + WAV store + Python `sync_history.py`) and **Puku Model** (React `History.tsx` + `Settings.tsx`), or **Opus 4.8** end-to-end.
**Files:**
- `app/src-tauri/src/history.rs`
- `app/src-tauri/src/dictation.rs`
- `app/src-tauri/src/settings.rs`
- `app/src-tauri/src/ipc.rs`
- `app/src-tauri/src/main.rs` (tray `"Fix Last Dictation"` item)
- `app/src/api.ts`
- `app/src/windows/History.tsx`
- `app/src/windows/Settings.tsx`
- `bench/sync_history.py` (new)
- `bench/tests/test_sync_history.py` (new)

## Goal
Turn daily FreeVoice usage into an effortless, continuous self-improvement loop:
1. **Opt-In 16 kHz Audio Clip Ring Store:** Optionally save each dictation's exact 16 kHz mono WAV alongside its SQLite History row (`%LOCALAPPDATA%\FreeVoice\learning\clips\<id>.wav`), capped to `max_learning_clips` (default `500`, ~240 MB) so disk usage never grows unbounded.
2. **Zero-Friction Daily Corrections:**
   - **1-Click `"Learn from Clipboard"`:** Fix a mistake directly inside VS Code / browser / chat box, copy your corrected text (`Ctrl+C`), and click `"Use Clipboard as Fix"` on the latest dictation (or via Tray → `"Learn Fix from Clipboard"`).
   - **Audio Replay & Error Tagging in History:** Listen back to what the mic actually captured (`▶ Play`), tag mistakes (`unwanted_leading_period`, `unwanted_mid_period`, `wrong_word`, `tech_term`, `clipped_edge`, `accurate`), and mark verified gold transcripts (`verified = 1`).
3. **Automatic Punctuation & Mistake Analytics + `bench/` Sync:**
   - Record punctuation error diffs (such as deleted leading or mid-sentence `.`) even though punctuation diffs are excluded from word-dictionary rules.
   - Sync verified `(WAV, corrected_text)` pairs into `bench/recordings/daily_verified/` with one command (`uv run python sync_history.py`) so every mistake becomes both a regression test and a Parakeet fine-tuning sample (`T20`).

## Specification

### 1. Opt-In Audio Clip Retention Settings (`settings.rs`, `api.ts`, `Settings.tsx`)
- Add to `Settings` (`#[serde(default)]`):
  - `pub save_learning_audio: bool` (default: **`false`** — strict privacy by default; owner enables in Settings).
  - `pub max_learning_clips: u32` (default: `500`, validated `10..=5000`).
- In `Settings.tsx` (under **Model & Performance** or **Learning & Feedback**):
  - Toggle: `"Save local voice clips for daily model improvement (offline only)"`
  - Clip limit input/select (`100 / 500 / 1000 / 2000 clips`) + `"Clear All Saved Clips"` button calling `clear_learning_audio()`.

### 2. 16 kHz Mono PCM WAV Writer & FIFO Cleanup (`history.rs` + `dictation.rs`)
- Storage path: `%LOCALAPPDATA%\FreeVoice\learning\clips\<history_id>.wav`.
- Format: standard 44-byte RIFF WAV header + 16 kHz mono 16-bit signed PCM (`(sample.clamp(-1.0, 1.0) * 32767.0) as i16`), written with pure Rust `std::io::Write` (no heavy audio encoding dependency needed).
- When `settings.save_learning_audio` is `true` and a non-empty dictation finishes in `dictation.rs`:
  1. Write the SQLite row (`history::insert(...)`) to get `id`.
  2. Write `<id>.wav` atomically (`.wav.tmp` → `.wav`) on a background/worker step **after** text insertion so `release → text` latency stays untouched (`0 ms` added to paste latency!).
  3. Prune older `.wav` files beyond `settings.max_learning_clips` **except** rows explicitly marked `verified = 1` or `pinned = 1` (verified training samples are preserved until exported or manually deleted!).

### 3. Extended SQLite Schema & Punctuation-Aware Diff Classification (`history.rs`)
- Extend `history` table via safe `ALTER TABLE ... ADD COLUMN` migration on startup (preserving existing `T12` rows):
  - `corrected_text TEXT` (`NULL` until user verifies/edits or clicks 👍 Accurate)
  - `verified INTEGER NOT NULL DEFAULT 0` (`1` when user confirms accurate or saves a correction)
  - `tags TEXT NOT NULL DEFAULT '[]'` (JSON array of strings, e.g. `["unwanted_mid_period","tech_term"]`)
  - `note TEXT NOT NULL DEFAULT ''`
  - `has_audio INTEGER NOT NULL DEFAULT 0`
- Add pure, table-tested `classify_diff(raw_or_final: &str, corrected: &str) -> Vec<&'static str>`:
  - Detects `"unwanted_leading_period"` (original started with `.` / ` .`, corrected removed it),
  - Detects `"unwanted_mid_period"` (original had internal `.` that corrected removed while keeping surrounding words),
  - Detects `"missing_punctuation"` (corrected added `.`, `?`, `,`),
  - Detects `"tech_term_or_casing"` (letters match without spaces/case, e.g. `"free voice" → "FreeVoice"`),
  - Detects `"word_substitution"` (lexical change, e.g. `"skip" → "script"`).
- When `learn_fix(id, corrected_text)` runs:
  - Keep existing `T12` `extract_fixes` logic for safe `vocabulary` and `dictionary` updates (never adding bare punctuation to `dictionary`).
  - Auto-populate `tags` from `classify_diff(&final_text, &corrected_text)` merged with any user-selected tags, store `corrected_text`, and set `verified = 1`.

### 4. New Tauri Commands & Tray Quick-Fix (`ipc.rs`, `main.rs`, `History.tsx`)
- Keep all `docs/ARCHITECTURE.md` §5 commands intact; add additive learning commands (and document them in `ARCHITECTURE.md` §5):
  - `learn_last_from_clipboard() -> Result<HistoryEntry, String>`: reads current clipboard text (`arboard`), applies `learn_fix` against the most recent `history` row (guarding against empty clipboard or > 3× length mismatch so unrelated copied code is rejected with a clear message).
  - `mark_history_accurate(id: i64)`: sets `corrected_text = final_text`, `verified = 1`, `tags = ["accurate"]` (positive anchor sample for `T20` anti-forgetting replay!).
  - `update_history_feedback(id: i64, corrected_text: Option<String>, tags: Vec<String>, note: String)`
  - `get_history_audio(id: i64) -> Result<Vec<u8>, String>` (or Tauri asset protocol) so `History.tsx` can play `<audio>` inline, plus `delete_history_entry(id: i64)` and `clear_learning_audio()`.
- Add Tray menu item: **"Learn Fix from Clipboard (Last Dictation)"** and **"Open Latest in History"**.
- In `History.tsx`:
  - Top summary bar showing: `Verified samples: N (M with audio)` + top mistake tag counts (e.g. `Unwanted full stops: 4`, `Tech terms learned: 12`).
  - Per-row quick buttons: `▶ Play` (when `has_audio`), `👍 Accurate`, `📋 Use Clipboard as Fix`, `✏️ Edit & Learn`, tag chips (`Unwanted .`, `Wrong word`, `Tech term`, `Cut off`), and `🗑 Delete`.

### 5. `bench/sync_history.py` — One-Command Bridge to Eval Lab
- Python script in `bench/sync_history.py`:
  - Reads `%APPDATA%\FreeVoice\history.db` (read-only SQLite URI) and `%LOCALAPPDATA%\FreeVoice\learning\clips\`.
  - Exports all `verified = 1` rows that have `<id>.wav` (`duration >= 0.4 s`) into `bench/recordings/daily_verified/daily_<id>.wav` + `daily_<id>.txt` (`corrected_text`), plus writes `bench/recordings/daily_verified/manifest.jsonl` (using the canonical schema in `docs/CONTINUAL_IMPROVEMENT_PLAN.md` §3).
  - Supports `--dry-run` and prints summary counts by error tag so `uv run python run.py` and `uv run python report.py` immediately score engines on your real daily mistakes!

## Acceptance criteria
- [ ] `save_learning_audio` defaults to `false`; when `true`, finished dictations save valid 16 kHz 16-bit mono WAV files **after** text paste (0 ms added to paste latency) and prune unverified clips past `max_learning_clips`
- [ ] `classify_diff` table-driven tests accurately tag `unwanted_leading_period`, `unwanted_mid_period`, `missing_punctuation`, `tech_term_or_casing`, and `word_substitution`
- [ ] `learn_last_from_clipboard` safely rejects unrelated/huge clipboard contents and learns valid post-paste edits in one click
- [ ] `History.tsx` supports inline WAV playback, `👍 Accurate`, `📋 Use Clipboard as Fix`, tag chips, and clip deletion
- [ ] `uv run pytest` passes in `bench/` (including `test_sync_history.py` on a temporary SQLite DB + WAV fixture), and `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and `pnpm lint` all pass

## Questions

## Done notes
