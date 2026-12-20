# FreeVoice Continual Improvement & Parakeet Fine-Tuning Plan

> **Purpose:** Blueprint for making FreeVoice + Parakeet measurably smarter every single day from your own heavy daily voice usage **and** voluntary feedback/voice data from friends—starting with fixing the immediate unnecessary full-stop bugs (leading `.` at sentence start and false mid-sentence `.`), then building a continuous data flywheel all the way to fine-tuned int8 ONNX Parakeet releases.
>
> **How to implement:** This plan is decomposed into self-contained, contract-safe tickets (`T17`–`T20`) in `docs/tasks/` alongside existing tickets (`T10`, `T09-v2`, `T12`). You can hand any ticket one-at-a-time to any builder model (Opus 4.8, DeepSeek Flash, Gemini Helium, Puku Model, Claude Code, etc.) using the copy-paste prompts in §6.

---

## 1. Root-Cause Diagnosis: Why FreeVoice Currently Puts Unnecessary Full Stops

Inspecting `app/src-tauri/src/dictation.rs`, `app/src-tauri/src/vad/silero.rs`, and `app/src-tauri/src/postprocess/format.rs` against real dictated output (such as `"so my model is . Free voice"`, `"for say ever the ,"`, and a `.` appearing right at the start of a new sentence) reveals **five concrete root causes**:

| # | Symptom Seen in Daily Dictation | Exact Root Cause in Current Code | Planned Fix (`T17` + `T10`) |
|---|---|---|---|
| **1** | Space + lone full stop or comma mid-sentence (`"so my model is . Free voice"`, `"ever the ,"`) | In `dictation.rs` (`Live::partial` L1054, `Live::segment_end` L1094, `Live::apply` L1114), lone punctuation decodes from a breath/hesitation (`"."`, `","`) are **only** filtered out when `self.text.is_empty()`. Once at least one word was spoken, a standalone `"."` or `","` token passes into `append_words(&mut self.text, &words)`, pushing `" ."` with a leading space and then capitalizing the next word (`"Free"`). Meanwhile `postprocess/format.rs` is still a 1-line stub. | Never treat standalone punctuation-only tokens (`!w.chars().any(char::is_alphanumeric)`) as space-prefixed words in `Live::apply`, regardless of whether `self.text` is empty; strip noise-only decodes mid-session; enforce spacing tidy in `format.rs`. |
| **2** | Full stop typed at the **start** of a new sentence, new line, or new chat box (`. Your next sentence`) | In hands-free `Live` mode (`Win+Space` tap, `auto_stop_silence_secs = 120`), `Live` holds segment-end `pending_punct = "."` in memory waiting to see if the sentence ended. If you press `Enter` (to send a message), press arrows/backspace, or click another input box while hands-free recording stays active, `pending_punct` is **never cleared**. Your very next spoken sentence flushes `pending_punct` first—typing `. Next sentence` right at the start of the line! | Track physical non-hotkey keypresses (`USER_KEY_SEQ` atomic counter in `hotkey/ll_hook.rs`) and foreground `HWND` changes during `Live` sessions: on user keyboard/window action, discard stale `pending_punct` and reset sentence context. Also enforce a hard invariant in `format.rs` + `live_chunk`: an utterance start (`typed_before == false`) **never** begins with `.`, `,`, `;`, `:`, `?`, or `!` (while preserving dot-prefixed tech terms like `.env` or `.gitignore`). |
| **3** | False full stop + capital letter after a brief thinking pause (`"put a full. Even where"`, `"using a model. It is Parakeet"`) | In `SegmentCommitter::finish` (L937), when VAD closes a segment at a pause, Parakeet sees trailing silence and appends `"."` (`"is."`). `Live::apply` holds `"."` in `pending_punct`, **but `finish` leaves `"is."` (with the period!) inside `self.seg.newest`**. On the next decode after you keep talking (`"my model is FreeVoice"`), `before` (newest decode) drops the period (`"is"`), **yet `before_prev` still holds `"is."` from the pause decode**, and `[a, b].find(!p.is_empty())` picks `"."` from `before_prev` anyway! Also, when `(before, before_prev)` is `(None, None)`, it unconditionally emits `held` (`"."`). | Strip tentative segment-end punctuation from `self.newest` in `SegmentCommitter::finish`; in `Live::apply`, trust `before` (the newest post-pause decode with continuation context) over `before_prev`, and when overlap is `None`, suppress tentative `.` before lowercase/continuation connectors (`and`, `or`, `but`, `because`, `so`, `that`, `which`, `where`, `even`, `though`, `if`, `to`, `for`, `with`, etc.). |
| **4** | Too many VAD segment splits during normal thinking speech | `vad/silero.rs` sets `MIN_SILENCE_S = 0.35` (350 ms). A 360 ms hesitation while formulating a thought closes the segment and triggers Parakeet's end-of-clip period bias. | Raise `MIN_SILENCE_S` to `0.60` s (`Live` partial decodes still stream every 250 ms with zero added lag; `PasteOnStop` calls `vad.flush()` immediately on key release so stop latency stays `< 300–400 ms`). |
| **5** | Unwanted trailing `.` when dictating short phrases, prompts, or mid-line edits | Parakeet TDT v2 was trained primarily on standalone punctuated sentences, so it puts a final `.` even on 2-word fragments or mid-sentence insertions. | Add `TrailingPeriodMode` (`Auto` / `Always` / `Never`) in `Settings` so users can strip utterance-final `.` automatically on short fragments (`Auto`) or everywhere except explicit spoken `"full stop"` (`Never`), while keeping `?` and `!`. |

---

## 2. Why Continual Improvement Needs a 4-Speed Flywheel (Not Just One Mechanism)

A lightweight desktop app (`≤ 20 MB` installer, `≤ 150 MB` idle RAM, `sherpa-onnx` C++/Rust inference) **must never bundle PyTorch or NeMo (~4–6 GB) inside the user app**. Instead, production speech tools improve continuously by running **four loops at four speeds**:

```
┌──────────────────────────────────────────────────────────────────────────────────────┐
│                         FREEVOICE CONTINUAL LEARNING FLYWHEEL                        │
│                                                                                      │
│  [Speed 1: Instant — 0 s, every dictation]                                           │
│   Deterministic fixes: T17 sentence-flow/period guards + T10 phonetic/context rules  │
│   + Sherpa Beam-2/Beam-4 per-stream hotword biasing                                  │
│                          │                                                           │
│                          ▼                                                           │
│  [Speed 2: Daily Self-Learning — < 5 s, inside FreeVoice app (T12 + T18)]            │
│   • Fix in History OR 1-click "Learn from Clipboard Edit" after pasting              │
│   • Opt-in local 16 kHz WAV clip retention (%LOCALAPPDATA%\FreeVoice\learning\clips) │
│   • Auto-updates vocabulary/dictionary immediately + logs punctuation error tags     │
│                          │                                                           │
│                          ▼                                                           │
│  [Speed 3: Friends & Beta Users Loop — Weekly / On-Demand (T19)]                     │
│   • Opt-in "Contributor Mode" in Settings (100% offline by default)                  │
│   • Friends flag/edit mistakes + preview/exclude private clips                       │
│   • Export `.fvpack.zip` (or optional self-hosted upload URL) ──► bench/import_pack  │
│   • Triage report ranks recurring misheard words & punctuation failures across users │
│                          │                                                           │
│                          ▼                                                           │
│  [Speed 4: Neural Model Fine-Tuning — Every 300–1,000+ new clips (T20)]              │
│   • bench/finetune/: builds NeMo manifests (70% user+friend corrections + 30% replay │
│     + pause-bridged negative-period examples so Parakeet unlearns false periods)     │
│   • Fine-tunes nvidia/parakeet-tdt-0.6b-v2 (frozen lower encoder on 8 GB RTX 4070    │
│     or full/LoRA on Colab GPU)                                                       │
│   • Exports encoder/decoder/joiner.int8.onnx + tokens.txt for sherpa-onnx            │
│   • Automated Regression Gate (WER + Punctuation Error Rate + Term Acc + RTF ≤ 0.055)│
│   • Drops `parakeet-freevoice-ft-vN-int8` into %LOCALAPPDATA%\FreeVoice\models\      │
│     (and shareable with friends!)                                                    │
└──────────────────────────────────────────────────────────────────────────────────────┘
```

### Why all four speeds matter
1. **Speeds 1 & 2 work from Day 1 with 1 sample:** If Parakeet mishears `"Parakeet"` or puts a false `.` today, you don't want to wait for 500 clips and a GPU training run—fixing rules/hotwords makes the **very next dictation** right in `< 1 s`.
2. **Speeds 2 & 3 automatically build the golden dataset for Speed 4:** Neural fine-tuning fails without clean `(16 kHz audio WAV, verified human transcript)` pairs focused on **hard real-world failures**. Capturing the exact clips where Parakeet failed (yours + friends') yields 10× more WER reduction per minute of audio than random read prompts.
3. **Speed 4 fixes what rules and hotwords never can:** Acoustic accent adaptation, prosody/pause-vs-period boundary judgment, grammar/function-word confusions (`"a"` vs `"the"`, `"can"` vs `"we can"`, `"skip"` vs `"script"`), and multi-speaker generalization across you and your friends.

---

## 3. Data & Privacy Architecture (Strict Compliance with `AGENTS.md`)

FreeVoice's non-negotiable privacy rule still holds across every ticket:
- **100% offline by default.** Zero telemetry, zero background analytics, zero silent uploads.
- **Audio retention (`T18`) is opt-in (`save_learning_audio = false` by default)** and ring-buffered (default cap: `500` clips / `~250 MB` in `%LOCALAPPDATA%\FreeVoice\learning\clips\`), with a 1-click **"Delete All Saved Clips"** button in Settings and per-row delete in History.
- **Friend feedback sharing (`T19`) is explicit and inspectable:**
  - Friends review every item before exporting `FreeVoice_Feedback_<date>.fvpack.zip` (and can uncheck `"Include audio"` on any sensitive sentence so only the word/punctuation diff is shared, or omit the row entirely).
  - If an optional custom upload URL is configured in Settings for convenience, its bearer/invite token lives in **Windows Credential Manager (`keyring`)**, never in `settings.json`, and uploads happen **only** when the user clicks **"Send Selected Feedback"**.

### Canonical Training & Feedback Sample Schema (`manifest.jsonl`)
Used identically by local `bench/sync_history.py` (`T18`), friend `.fvpack.zip` bundles (`T19`), and NeMo fine-tuning (`T20`):

```json
{
  "sample_id": "fv_20261220_a1b2c3d4",
  "audio_sha256": "8f3c...",
  "audio_relpath": "clips/fv_20261220_a1b2c3d4.wav",
  "sample_rate": 16000,
  "duration_s": 6.42,
  "app_version": "0.1.3",
  "engine_id": "parakeet-tdt-0.6b-v2-int8",
  "delivery_mode": "live",
  "raw_text": "so my model is . Free voice.",
  "final_text": "so my model is . Free voice.",
  "corrected_text": "so my model is FreeVoice",
  "tags": ["unwanted_mid_period", "tech_term"],
  "note": "Paused briefly before saying FreeVoice and it put a dot",
  "speaker_tag": "owner_asif",
  "verified": true,
  "created_at_ms": 1797724103000
}
```

---

## 4. Technical Strategy for Fine-Tuning `nvidia/parakeet-tdt-0.6b-v2` (`T20`)

### 4.1 Hardware Reality (Local 8 GB RTX 4070 vs Cloud GPU)
- `parakeet-tdt-0.6b-v2` has ~600M parameters (FastConformer encoder + stateless/RNN-T TDT prediction network + TDT duration-aware joiner).
- **Local 8 GB RTX 4070 Laptop GPU mode (`--profile local_8gb`):**
  - Uses `bf16-mixed` precision, batch size `2`, gradient accumulation `8` (effective batch `16`), max clip duration `20 s`, and **freezes the preprocessor + bottom 18 of 24 FastConformer encoder layers**, training only the top 6 Conformer layers + TDT Decoder + TDT Joiner (`~155M` trainable params).
  - Fits comfortably inside 8 GB VRAM, runs 5–10 epochs over 30–120 minutes of curated clips in ~10–25 minutes locally, and strongly resists catastrophic forgetting!
- **Cloud / Notebook GPU mode (`--profile cloud_24gb`, Colab L4/A100 or Kaggle T4×2):**
  - Unfreezes top 12–24 encoder layers (or attaches NeMo LoRA adapters across all Conformer self-attention projections) with learning rate `1e-5` (encoder) / `3e-5` (decoder+joiner) when the combined personal + friend corpus exceeds `3–10+ hours`.

### 4.2 Teaching Parakeet Better Punctuation (Instead of Reinforcing False Periods)
Because Parakeet TDT v2 predicts punctuation tokens (`.`, `,`, `?`, `!`) directly inside its BPE vocabulary:
1. **Exact Verified Punctuation Targets:** Training manifests keep casing and punctuation (`corrected_text`), **never** lowercased/stripped text—otherwise Parakeet loses capitalization and punctuation ability altogether.
2. **Pause-Bridged Anti-Period Augmentation (`bench/finetune/prepare_data.py`):**
   - Takes pairs of short verified utterances and joins ~20% of training pairs with `350–750 ms` of real low-level room tone:
     - When joined with a continuation transcript (`"<clause A> <clause B>"`, no period at the pause), Parakeet's TDT joiner explicitly learns **not** to fire a `.` token on every 500 ms hesitation.
     - When joined as two true sentences (`"<Sentence A>. <Sentence B>."`), it preserves genuine sentence-final periods.
3. **30% Replay Anchor Mix:**
   - Every training run mixes `70%` corrected failure clips (weighted `2×` on recent/repeated errors) + `30%` already-accurate baseline recordings (`bench/recordings/` clean prompts + optional public clean English validation subset) so baseline English accuracy never regresses.

### 4.3 Export to `sherpa-onnx` Int8 & Automated Promotion Gate
1. `bench/finetune/export_sherpa.py` exports the fine-tuned `.nemo` checkpoint into `encoder.onnx`, `decoder.onnx`, `joiner.onnx`, and `tokens.txt` with required `sherpa-onnx` `nemo_transducer` ONNX metadata, then runs `onnxruntime.quantization.quantize_dynamic(..., weight_type=QuantType.QUInt8)` to produce `encoder.int8.onnx`, `decoder.int8.onnx`, and `joiner.int8.onnx` (~640 MB total—identical footprint and CPU speed to stock Parakeet!).
2. `bench/finetune/gate.py` runs `sherpa-onnx` offline evaluation on a **strictly held-out test set** (never used in `train` or `val`):
   - **Must pass ALL 4 checks to promote:**
     1. `Raw WER` (with case & punctuation) `<` baseline stock Parakeet,
     2. `Leading Period Rate == 0.0%` and `False Period Insertion Rate <` baseline,
     3. `Term Accuracy >=` baseline,
     4. CPU `RTF <= 0.055` on 4 threads.
3. Promoted models are installed to `%LOCALAPPDATA%\FreeVoice\models\parakeet-freevoice-ft-v<N>-int8\` with a `model_manifest.json` file. `engine/models.rs` auto-discovers custom local models so you can switch between stock Parakeet and `FreeVoice Parakeet FT v<N>` in Settings (or send the folder/archive to friends!).

---

## 5. Recommended Ticket Execution Order

```
  Existing Core Accuracy Tickets                 New Continual-Improvement & Punctuation Tickets
  ──────────────────────────────                 ───────────────────────────────────────────────
  T10 (Postprocess + Vibe Pack + format.rs)
                 │
                 ▼
  T09-v2 (Paste-on-Stop + Live 250ms post-roll) ──► T17 (Eliminate False/Leading Full Stops &
                 │                                       VAD 600ms Pause + Key/Window Reset +
                 ▼                                       TrailingPeriodMode)
  T12 (SQLite History + Basic Learn Fix)        ──► T18 (Daily Voice Learning Loop: Opt-in 16kHz
                 │                                       WAV Clip Store, 1-Click Clipboard/Last Fix,
                 │                                       Punctuation Error Tags & bench/ Sync)
                 │                                               │
                 │                                               ├──► T19 (Friend Contributor Mode,
                 │                                               │         .fvpack.zip Export/Upload &
                 │                                               │         bench/import_feedback.py)
                 │                                               │                 │
                 ▼                                               ▼                 ▼
  T11 (Tabbed Settings UI)                                      T20 (Parakeet-TDT NeMo Fine-Tune,
                                                                     Sherpa Int8 Export, Gate &
                                                                     Custom Model Auto-Discovery)
```

*(Note: If you want the annoying full-stop bug fixed **immediately before anything else**, a builder model can also implement `T17` right after `T10` + `T09-v2`, or fold `T17`'s `dictation.rs` guards directly on top of current `main`—`T17` documents both paths clearly.)*

---

## 6. Copy-Paste Prompts for Builder Models

You can hand each ticket below to **Opus 4.8**, **DeepSeek Flash**, **Gemini Helium**, **Puku Model**, or **Claude Code** one ticket at a time:

1. **Ticket `T17` — Fix Unnecessary & Leading Full Stops (Recommended Model: `Opus 4.8` or `Gemini Carbon/Helium`):**
   > Read `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/CONTINUAL_IMPROVEMENT_PLAN.md`, and `docs/tasks/T17-fullstop-punctuation-control.md`. Implement `T17` strictly within its listed files. Verify all unit tests (including the new table-driven leading/mid-sentence full-stop regression tests), `cargo fmt --check`, `cargo clippy -- -D warnings`, and `pnpm lint` pass, then tick acceptance criteria, add `## Done notes`, and follow `AGENTS.md` GitHub sync & release steps.

2. **Ticket `T18` — Daily Self-Learning & Voice Clip Loop (Recommended Model: `DeepSeek Flash` + `Puku Model` or `Opus 4.8`):**
   > Read `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/CONTINUAL_IMPROVEMENT_PLAN.md`, and `docs/tasks/T18-daily-voice-learning-loop.md`. Implement `T18` strictly within its listed files, run all Rust, frontend, and `bench/` pytest checks, update `## Done notes`, and follow `AGENTS.md` GitHub sync & release steps.

3. **Ticket `T19` — Friend Feedback Packs & Multi-User Triage (Recommended Model: `DeepSeek Flash` / `Gemini Helium`):**
   > Read `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/CONTINUAL_IMPROVEMENT_PLAN.md`, and `docs/tasks/T19-friend-feedback-sharing.md`. Implement `T19` strictly enforcing FreeVoice's offline-by-default privacy rules, run all Rust, frontend, and `bench/` pytest checks, update `## Done notes`, and follow `AGENTS.md` GitHub sync & release steps.

4. **Ticket `T20` — Parakeet-TDT Fine-Tuning, Int8 Export & Custom Model Loader (Recommended Model: `Opus 4.8`):**
   > Read `AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/CONTINUAL_IMPROVEMENT_PLAN.md`, and `docs/tasks/T20-parakeet-finetune-pipeline.md`. Implement `T20` (`engine/models.rs` custom model auto-discovery + `bench/finetune/` scripts and unit tests without adding Python or NeMo to the desktop app), verify all checks pass, update `## Done notes`, and follow `AGENTS.md` GitHub sync & release steps.
