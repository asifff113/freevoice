# T20: Continual Parakeet-TDT Fine-Tuning, Int8 `sherpa-onnx` Export, Promotion Gate & Custom Model Loader

**Depends on:** T18 (and optionally T19 for friend datasets).
**Assigned Builder Model:** **Opus 4.8** (in Puku AI) or **Gemini Carbon High**.
**Files:**
- `app/src-tauri/src/engine/models.rs` (custom fine-tuned model folder auto-discovery; change `&'static str` fields on `ModelInfo` to `String` while preserving identical JSON keys)
- `bench/finetune/pyproject.toml` (new isolated `uv` project for heavy PyTorch/NeMo dependencies — never shipped in `app/`)
- `bench/finetune/README.md` (new step-by-step local 8 GB RTX 4070 & free Colab GPU runbook)
- `bench/finetune/prepare_data.py` (new — runs with `bench/` standard `uv` env)
- `bench/finetune/train_nemo.py` (new — NeMo `nvidia/parakeet-tdt-0.6b-v2` fine-tuner)
- `bench/finetune/export_sherpa_int8.py` (new — `.nemo` → ONNX + metadata + `quantize_dynamic` int8)
- `bench/finetune/gate.py` (new — automated `sherpa-onnx` regression & punctuation gate)
- `bench/tests/test_finetune_prep_and_gate.py` (new — fast unit tests without requiring GPU/NeMo)

## Goal
Close the full continual-learning loop so accumulated daily voice corrections (`T18`) and friend feedback packs (`T19`) can fine-tune **`nvidia/parakeet-tdt-0.6b-v2`**, export a drop-in **`sherpa-onnx` int8 transducer model** (`encoder.int8.onnx`, `decoder.int8.onnx`, `joiner.int8.onnx`, `tokens.txt`), verify zero regression on a frozen benchmark, and immediately appear in FreeVoice's **Speech model** selector for both the owner and friends.

## Specification

### 1. Custom Fine-Tuned Model Auto-Discovery (`app/src-tauri/src/engine/models.rs`)
- Update `ModelInfo` fields `id`, `name`, and `language` from `&'static str` to `String` (identical `serde` JSON wire format for `list_models`).
- Support an optional `model_manifest.json` inside any `%LOCALAPPDATA%\FreeVoice\models\<folder_id>\` directory:
  ```json
  {
    "name": "FreeVoice Parakeet FT v1 (Custom)",
    "language": "en",
    "needs_gpu": false
  }
  ```
- In `models::registry()`:
  1. Start with the built-in models (`parakeet-tdt-0.6b-v2-int8`, `whisper-large-v3-turbo-int8`).
  2. Scan `models_dir()` for any additional subdirectory (not already in the built-in list) that has `tokens.txt` + `encoder*.onnx` + `decoder*.onnx` + `joiner*.onnx`.
  3. Compute `size_mb` from the `.onnx` files in that directory, read display `name`/`language` from `model_manifest.json` (falling back to folder name + `" (Custom)"` and `"en"`), and append it with `installed: true`.
- Result: Copying a fine-tuned folder `%LOCALAPPDATA%\FreeVoice\models\parakeet-freevoice-ft-v1-int8\` (or extracting a zip shared with friends) makes it selectable in FreeVoice Settings immediately with **zero** code rebuild!

### 2. Dataset Builder & Anti-Forgetting / Anti-False-Period Prep (`bench/finetune/prepare_data.py`)
- Inputs:
  - Personal verified daily clips (`bench/recordings/daily_verified/manifest.jsonl` from `T18`),
  - Community/friend verified clips (`bench/datasets/community/manifest.jsonl` from `T19`, optional),
  - Baseline clean prompt recordings (`bench/recordings/*.wav` + `.txt`, excluding any flagged >100% WER bad takes).
- Strict Split & Leakage Prevention:
  - Reserves a **frozen evaluation test split** (`test_manifest.json`: 100% of original benchmark prompt set or stratified 15% per speaker, pinned by `sample_id` in `bench/finetune/splits_lock.json` so a test clip **never** leaks into future training runs!).
  - Splits remaining verified clips into `train_manifest.json` (`90%`) and `val_manifest.json` (`10%`, stratified by speaker and error tag).
- **30% Replay Mix (Anti-Catastrophic-Forgetting):**
  - Ensures at least `30%` of `train_manifest.json` duration comes from `accurate` verified utterances (clips Parakeet already got right, or optional clean English anchor manifest `--replay-manifest`) while `70%` comes from corrected error clips (upweighting recurring domain/accent mistakes `2×`).
- **Pause-Bridged Anti-Period Augmentation (`--augment-pauses`):**
  - Synthesizes `~15–20%` additional training clips by concatenating two short verified clips (`total <= 18 s`) separated by `350–750 ms` of low-level room tone (`-55 dBFS` Gaussian noise or extracted clip tail silence):
    - **Continuation pair (`50%`):** strips trailing `.` from clip A and lowercases clip B's first word (unless proper noun/`I`/vocab), teaching Parakeet's TDT joiner **not** to emit `.` on every 500 ms thinking pause!
    - **True sentence boundary pair (`50%`):** keeps `"<Sentence A>. <Sentence B>."` so genuine sentence boundaries remain sharp.
- Readiness advisory: warns clearly if total corrected audio is `< 20 minutes` (`~200–300 clips`), recommending rules/hotwords (`T10`/`T18`) until enough audio is collected.

### 3. NeMo Parakeet-TDT Fine-Tuner (`bench/finetune/train_nemo.py` + `bench/finetune/pyproject.toml`)
- Isolated `bench/finetune/pyproject.toml` (`nemo_toolkit[asr]`, `lightning`, `onnx`, `onnxruntime`) so standard `bench/` stays lightweight and fast.
- Loads `ASRModel.from_pretrained("nvidia/parakeet-tdt-0.6b-v2")`.
- Supports two hardware profiles via `--profile`:
  1. **`local_8gb` (default — fits RTX 4070 Laptop 8 GB VRAM):**
     - `precision="bf16-mixed"`, `batch_size=2`, `accumulate_grad_batches=8`, `max_duration=20.0`.
     - Freezes `model.preprocessor` and the bottom `18` of `24` FastConformer encoder layers (`encoder.layers[:18]`), fine-tuning top `6` Conformer layers + `decoder` (prediction net) + `joint` (TDT joiner) with AdamW (`lr=2e-5`, cosine warmup `10%`, `weight_decay=1e-3`, `max_epochs=8`, early stopping patience `3` on `val_wer`).
  2. **`cloud_24gb` (Colab L4/A100 or 24 GB desktop GPU):**
     - Freezes only bottom `8` encoder layers (or full encoder at `lr=1e-5`, decoder/joiner at `lr=3e-5`), `batch_size=8`, `accumulate_grad_batches=4`.
- Saves best validation checkpoint to `bench/finetune/runs/<run_id>/parakeet-freevoice.nemo`.

### 4. `sherpa-onnx` Int8 Exporter (`bench/finetune/export_sherpa_int8.py`)
- Loads `parakeet-freevoice.nemo`, exports `encoder.onnx`, `decoder.onnx`, `joiner.onnx`, and `tokens.txt` compatible with `sherpa-onnx` `model_type = "nemo_transducer"` (embedding required ONNX custom metadata props `vocab_size`, `normalize_type`, `subsampling_factor`, `feat_dim`, `pred_rnn_layers`, `pred_hidden`, matching stock `sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8`).
- Runs `onnxruntime.quantization.quantize_dynamic` (`QuantType.QUInt8` / `QInt8` matching upstream `sherpa-onnx` NeMo script) to produce `encoder.int8.onnx`, `decoder.int8.onnx`, `joiner.int8.onnx`, plus `model_manifest.json` (`name: "FreeVoice Parakeet FT <version>"`, training summary, base model, date).
- Verifies the exported directory loads and decodes a test WAV cleanly through Python `sherpa_onnx.OfflineRecognizer.from_transducer(...)`.

### 5. Automated Regression & Punctuation Gate (`bench/finetune/gate.py`)
- Evaluates **both** baseline `parakeet-tdt-0.6b-v2-int8` and candidate `parakeet-freevoice-ft-v<N>-int8` via `sherpa-onnx` (4 CPU threads) on `test_manifest.json` (locked held-out set):
- Computes and prints a side-by-side markdown scorecard (`bench/results/gate_<run_id>.md`):
  1. **Normalized WER** (word accuracy)
  2. **Raw WER** (case + punctuation accuracy)
  3. **False Period Rate**:
     - `leading_period_rate` (`%` of transcripts starting with `.`) — **must equal `0.0%`**
     - `false_period_insertions` (count of `.` present in hypothesis where reference had none) — **must be `<=` baseline**
  4. **Term Accuracy** on `bench/terms.txt` — **must be `>=` baseline**
  5. **CPU RTF** — **must be `<= 0.055`**
- Exit code `0` + `--install` copies the promoted model into `%LOCALAPPDATA%\FreeVoice\models\parakeet-freevoice-ft-v<N>-int8\` (and optionally packs a `.zip` to share with friends); exit code `1` blocks installation if any check regresses.

## Acceptance criteria
- [ ] `engine/models.rs` unit test verifies custom transducer model subdirectories in `models_dir()` (with and without `model_manifest.json`) are discovered by `registry()` while keeping built-in models first and JSON output backward-compatible
- [ ] `prepare_data.py` unit tests verify `splits_lock.json` prevents train/test leakage across repeated runs, enforces the 30% replay mix, and generates pause-bridged continuation vs sentence-boundary examples accurately
- [ ] `gate.py` unit tests verify promotion passes only when Raw WER improves, `leading_period_rate == 0.0%`, false period insertions do not increase, term accuracy holds, and RTF stays within budget
- [ ] `bench/finetune/README.md` documents exact copy-paste commands for both local RTX 4070 (`8 GB`) and free Google Colab execution, plus how to share a promoted fine-tuned model folder with friends
- [ ] No Python, PyTorch, or NeMo files are bundled into `app/`; `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, `pnpm lint`, and `uv run pytest` (in `bench/`) all pass

## Questions

## Done notes
