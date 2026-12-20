# T19: Friend & Community Feedback Loop (Opt-In Contributor Mode, `.fvpack.zip` Export & Triage Importer)

**Depends on:** T18 (Daily Personal Voice Learning Loop).
**Assigned Builder Models:** **DeepSeek Flash** or **Gemini Helium** (Rust zip exporter + Python `import_feedback.py`) and **Puku Model** (React Contributor/Export UI).
**Files:**
- `app/src-tauri/Cargo.toml` (`zip` crate with minimal `deflate` features — verify release binary + installer stays `<= 20 MB`)
- `app/src-tauri/src/feedback.rs` (new)
- `app/src-tauri/src/settings.rs`
- `app/src-tauri/src/ipc.rs`
- `app/src/api.ts`
- `app/src/windows/History.tsx`
- `app/src/windows/Settings.tsx`
- `bench/import_feedback.py` (new)
- `bench/tests/test_import_feedback.py` (new)

## Goal
Let friends and early users use FreeVoice every day and voluntarily send you structured feedback (mistake reports, corrected transcripts, and opt-in 16 kHz voice clips) **without** violating FreeVoice's strict offline-by-default privacy guarantee:
1. **Zero-Server Day-1 Sharing (`Export Feedback Pack`):** Friends review their flagged/verified rows in `History.tsx`, choose which items include audio vs text-only diffs, and click **"Export Feedback Pack (.fvpack.zip)"** to drop to you via Discord / Telegram / WhatsApp / Drive / Email.
2. **Optional Direct Submit Endpoint (Opt-In):** If the owner provides friends with a custom upload URL + invite token, friends can click **"Send Selected Feedback"** directly in-app (token stored in Windows Credential Manager via `keyring`, zero background traffic).
3. **Owner Triage & Dataset Ingestion (`bench/import_feedback.py`):** Ingests friend `.fvpack.zip` bundles, deduplicates clips by SHA-256, writes an actionable **Multi-User Error & Punctuation Triage Report** (`bench/results/feedback_triage.md`), proposes high-confidence dictionary/context rules, and stages clean audio+transcript pairs into `bench/datasets/community/` for `T20` Parakeet fine-tuning.

## Specification

### 1. Contributor Mode Settings (`settings.rs`, `api.ts`, `Settings.tsx`)
- Add to `Settings` (`#[serde(default)]`):
  - `pub contributor_mode: bool` (default: `false`; turning it `true` in UI offers to enable `save_learning_audio = true` so flagged mistakes have matching WAV clips).
  - `pub contributor_tag: String` (default: `""`, optional nickname/accent tag chosen by the friend, e.g. `"rafi_bd_en"`, max 40 ASCII/slug chars; never uses real OS username automatically!).
  - `pub feedback_endpoint_url: String` (default: `""`, optional HTTPS endpoint for opt-in direct upload; **no** secret/token in `settings.json` — token is stored via `keyring` service `"FreeVoice"` / account `"feedback_upload_token"`).
- Add clear privacy notice in `Settings.tsx`:
  > *"FreeVoice never uploads anything automatically. Only items you select and export (or click Send on) are shared."*

### 2. Inspectable Feedback Bundle Exporter (`app/src-tauri/src/feedback.rs` + `ipc.rs`)
- Selection UI in `History.tsx` (visible when `contributor_mode` is `true` or when `"Export Feedback…"` is clicked):
  - Filter pill: `"Verified & Flagged (N)"`.
  - Per-selected-row checkbox: `Include voice audio (.wav)` (defaults to `true` if `has_audio`, can be unchecked per row for text-only feedback on sensitive sentences) + `Delete/Exclude`.
  - Note input for general user feedback (e.g. `"Full stop appears after short pause"`).
- Tauri command `export_feedback_pack(items: Vec<FeedbackSelection>, general_note: String, dest_path: Option<String>) -> Result<ExportResult, String>`:
  - Default output path if `dest_path` is `None`: user's `Downloads\FreeVoice_Feedback_<contributor_tag_or_anon>_<YYYYMMDD_HHMM>.fvpack.zip`.
  - Archive structure:
    - `summary.json`: `{ format_version: 1, exported_at_ms, app_version, engine_id, contributor_tag, general_note, item_count, audio_count, tag_counts }`.
    - `manifest.jsonl`: one JSON line per selected item matching the canonical schema in `docs/CONTINUAL_IMPROVEMENT_PLAN.md` §3 (`sample_id`, `audio_sha256`, `audio_relpath` or `null` when text-only, `duration_s`, `delivery_mode`, `raw_text`, `final_text`, `corrected_text`, `tags`, `note`, `speaker_tag`, `verified`). **Never** include `target_app` window titles, file paths, or OS account names!
    - `clips/<sample_id>.wav`: 16 kHz mono 16-bit PCM WAV (only for items with `include_audio == true`).
- Optional Tauri command `upload_feedback_pack(items: Vec<FeedbackSelection>, general_note: String) -> Result<String, String>`:
  - Requires `settings.feedback_endpoint_url.starts_with("https://")`; builds the exact same `.fvpack.zip` in memory/temp and `POST`s (`multipart/form-data` or `application/zip` with optional `Authorization: Bearer <keyring_token>`, 30 s timeout). Never runs automatically.

### 3. Owner Triage & Dataset Importer (`bench/import_feedback.py`)
- CLI usage: `uv run python import_feedback.py inbox/*.fvpack.zip`
- Steps performed deterministically:
  1. **Validate & Sanitize:** Rejects zip-slip paths, verifies WAV headers (`16000 Hz`, `1` channel, `0.4 s <= duration <= 30.0 s`, peak amplitude `> -55 dBFS` so blank/dead-mic clips are quarantined), and verifies `audio_sha256` deduplication against already-imported samples.
  2. **Stage Clean Audio + Transcripts:** Writes approved samples into `bench/datasets/community/<speaker_tag_or_anon>/<sample_id>.wav` + `.txt` and appends to `bench/datasets/community/manifest.jsonl` (git-ignored just like `bench/recordings/`).
  3. **Generate Multi-User Triage Report (`bench/results/feedback_triage.md`):**
     - Breakdown by speaker & error tag (`unwanted_leading_period`, `unwanted_mid_period`, `word_substitution`, `tech_term_or_casing`, `clipped_edge`).
     - **Candidate Rule Miner:** Groups recurring word-span substitutions `(from → to)` across all imported packs and ranks candidates seen `>= 2` times with `0` conflicting targets, outputting ready-to-paste `defaults.rs` / `Settings.dictionary` entries!
     - **General Friend Notes Digest:** Lists all `general_note` and per-clip `note` comments cleanly.

## Acceptance criteria
- [ ] With `contributor_mode = false` (default), zero network calls occur and no contributor metadata is written
- [ ] `export_feedback_pack` produces a valid `.fvpack.zip` containing `summary.json`, `manifest.jsonl`, and only the `.wav` files explicitly opted in (`include_audio == true`), stripping `target_app` and local OS paths
- [ ] Release binary + NSIS installer size remains **`<= 20 MB`** after adding zip packing
- [ ] `bench/import_feedback.py` validates audio, blocks zip-slip / duplicate SHA-256 clips, stages WAV+TXT pairs, mines recurring non-conflicting word fixes, and writes `feedback_triage.md` (covered by `test_import_feedback.py`)
- [ ] `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `pnpm lint`, and `uv run pytest` all pass

## Questions

## Done notes
