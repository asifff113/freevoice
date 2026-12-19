# FreeVoice architecture

## 1. The big decisions (and why)

| Decision | Choice | Why |
|---|---|---|
| App shell | **Tauri 2** (Rust + small web UI) | ~10 MB app vs ~150 MB for Electron. Uses the WebView2 that ships with Windows. Rust gives us low-latency audio and native Windows APIs. |
| Where speech runs | **On your PC, offline** | No upload delay, works without internet, private. Your i9 can run the default model fast on CPU alone; the RTX 4070 is an optional speed-up. |
| Default speech model | **NVIDIA Parakeet TDT 0.6B v2** (English), int8 ONNX, ~650 MB download | Near the top of the Hugging Face Open ASR leaderboard for English (~6% WER), and one of the fastest models there. Runs well on CPU. Licence CC-BY-4.0. |
| Runtime for the model | **sherpa-onnx** | Supports Parakeet, Whisper, Silero VAD and **hotword biasing** (pushes the model toward your custom words) in one library, with Rust bindings. CPU by default, CUDA/DirectML optional. |
| How we pick the *best* model | **Measure on your own voice** (`bench/` eval lab) | Leaderboards use other people's voices. Your accent, mic and vocabulary are what matter. We record ~100 of your real utterances and score every candidate on them before deciding. |
| Accuracy above the raw model | Custom dictionary + hotwords + formatting rules + optional AI cleanup | This is where we beat generic apps: they don't know you say "Claude" and "pnpm" all day. |

Open models to benchmark against the default (pick by results, not hype; leaderboard numbers change every month):
- **Parakeet TDT 0.6B v2 / v3** (default candidate, fastest)
- **Whisper large-v3-turbo** (most robust to accents in many tests, slower)
- **Canary-Qwen 2.5B**, **Qwen3-ASR 1.7B**, **NVIDIA Nemotron Transcribe** (newer, top of recent leaderboards, need the GPU; possible "Quality mode")
- Commercial references, only to beat: **ElevenLabs Scribe**, **Windows Voice Typing**

## 2. What happens when you dictate

```
 Hold hotkey ─► Mic capture (cpal, 48 kHz) ─► ring buffer ─► resample to 16 kHz mono
                                                               │
                                       Silero VAD splits speech at pauses (≥ 300 ms)
                                                               │
                         each finished segment is transcribed WHILE you keep talking
                                                               │
 Release hotkey ─► transcribe only the last segment ─► join segments
                                                               │
                Post-processing: dictionary fixes ─► spoken commands ("new line")
                ─► numbers/punctuation tidy ─► [optional] AI cleanup
                                                               │
                 Insert text: save clipboard ─► paste (Ctrl+V) ─► restore clipboard
                                                               │
                                   Save to history (SQLite) for review and learning
```

The trick for speed is **segment-while-you-talk**: by the time you let go of the key, everything except the
last few seconds is already transcribed. Release-to-text stays fast even for a two-minute prompt.

**Live typing (user requirement, 2026-12-19):** words appear in the focused window while you speak. Parakeet
is an offline model, so the segment still being spoken is re-transcribed every 250 ms and words are committed
with a stable prefix (LocalAgreement-2): a word is typed once two decodes in a row agree on it (the newest
decode's last word always waits). When the VAD closes the segment it is decoded once more and only the words
not typed yet go in. Typed text is never taken back, so a late correction by the final decode is lost (rare,
usually one word). Decode time grows ~45 ms per second of audio, so the window of partial decodes is capped
at ~5 s: it moves up to a committed word (cut in a pause, using token times), keeping ~2 s of committed
audio as context. That context is also kept across pauses (the next segment is decoded as context + new
speech), so a pause doesn't read as a sentence end; the punctuation a segment ends with is held back until
the next words show whether the sentence really ended (dropped only if two decodes in a row leave it out). Live chunks are typed as SendInput key events (no clipboard); the final flush uses the
user's paste/type setting. The overlay shows only a voice wave, no text.

**Default hotkey: Win+Space** (user's choice). Windows normally uses Win+Space to switch keyboard layout, so
FreeVoice swallows Space while Win is held. Win+Space stops switching layouts while FreeVoice runs;
Ctrl+Shift still works for that.

## 3. Repository layout

```
freevoice/
├─ AGENTS.md, CLAUDE.md, README.md
├─ docs/                     ARCHITECTURE.md, ROADMAP.md, tasks/T*.md
├─ bench/                    Python eval lab (uv). Never shipped.
│   ├─ pyproject.toml
│   ├─ prompts/              sentences to read aloud (your real AI-prompt style + tech terms)
│   ├─ recordings/           your WAV files + reference .txt (git-ignored)
│   ├─ engines/              one adapter per engine: parakeet, whisper, qwen3, elevenlabs, ...
│   ├─ record.py  run.py  report.py
│   └─ results/              CSV + markdown reports
├─ app/                      the Tauri app
│   ├─ src/                  React + TS UI (overlay, settings, history)
│   └─ src-tauri/
│       ├─ Cargo.toml
│       └─ src/
│           ├─ main.rs           startup, tray, wiring
│           ├─ controller.rs     the dictation state machine (Idle → Recording → Finishing → Idle)
│           ├─ audio/            capture.rs, resample.rs, devices.rs
│           ├─ vad/              silero.rs (segmenter)
│           ├─ engine/           mod.rs (SttEngine trait), sherpa.rs, cloud.rs, models.rs (download/verify)
│           ├─ postprocess/      mod.rs (pipeline), dictionary.rs, commands.rs, format.rs, llm.rs
│           ├─ output/           inserter.rs (clipboard paste + SendInput fallback)
│           ├─ hotkey/           ll_hook.rs (Windows low-level keyboard hook, push-to-talk)
│           ├─ history.rs        SQLite (rusqlite)
│           └─ settings.rs       JSON in %APPDATA%\FreeVoice\settings.json, keys in Credential Manager
```

## 4. Modules in plain words

- **hotkey**: A Windows low-level keyboard hook (`WH_KEYBOARD_LL`, via the `windows` crate). We need key-*down* and
  key-*up* for push-to-talk, which generic global-shortcut plugins do badly. Modes: hold-to-talk (default,
  `Win+Space` or a user-chosen key; in hold mode, a quick tap (< 300 ms) records hands-free until the next press, a longer hold is push-to-talk) and
  toggle (tap to start, tap to stop).
- **audio**: `cpal` opens the chosen mic (default device, follows device changes). The callback only copies
  samples into a ring buffer. A worker thread converts to mono and resamples to 16 kHz with `rubato`.
  Also emits a level meter (RMS of each 32 ms of audio, ~31×/s) for the overlay's voice wave.
- **vad**: Silero VAD via sherpa-onnx. Trims leading/trailing silence (fewer hallucinated words) and cuts
  segments at pauses. A segment is also force-cut at 25 s.
- **engine**: The `SttEngine` trait (below). `SherpaEngine` loads Parakeet or Whisper ONNX files. Models are
  loaded lazily on first use, kept warm, and unloaded after N minutes idle (setting) to keep RAM low.
  Hotwords from the dictionary are passed to the engine where the model supports them (transducer models do).
  Hotwords = the user's "My words" (`Settings.vocabulary`, e.g. "ChatGPT", "Astra") + every dictionary `to`
  (`Settings::hotwords()`), passed per decode in `EngineCtx::hotwords` (per-stream in sherpa-onnx, no reload
  when the list changes). They need `modified_beam_search`, so the model loads with beam width 2 when the
  user has any hotwords and with `greedy_search` (fastest) when not (`DecodeOptions::for_hotwords`).
- **postprocess**: An ordered list of pure functions `fn(&str, &Ctx) -> String`, each tested on its own:
  1. `dictionary`: case-insensitive whole-word and phrase replacements ("cloud code" → "Claude Code",
     "pee npm" → "pnpm"). User-editable. Matching ignores the spaces between words, so each of "My words"
     is also an entry (word → word) that fixes case and splits ("chat GPT", "Chat G P T" → "ChatGPT").
     Live typing types a few words at a time and never takes text back, so a match split across two
     chunks can't be fixed after typing: `dictionary::open_tail` tells the typer which last words may
     start a longer match, to hold them until the next words commit.
  2. `commands`: spoken commands: "new line", "new paragraph", "full stop", "comma", "question mark",
     "open quote / close quote", "bullet point". Can be turned off.
  3. `format`: capitalization after sentence ends, spacing around punctuation, optional "remove fillers"
     (um, uh, you know), numbers ("twenty five" → "25" only in safe contexts).
  4. `llm` (optional, off by default): sends text to a local model (Ollama) or Claude Haiku to fix grammar,
     remove repetition and self-corrections ("at 5, no, at 6" → "at 6"). Has a strict prompt: never add
     content, never answer the text. Timeout 1.5 s; on timeout, use the non-LLM text.
- **output**: Saves the clipboard, puts the text on it, sends `Ctrl+V` with `SendInput`, waits ~150 ms,
  restores the old clipboard. Fallback mode types characters with `SendInput` (KEYEVENTF_UNICODE) for apps
  that block pasting. Optional "add trailing space".
- **history**: Last 500 transcripts (raw text, final text, engine, timings, app name). Optional: keep the audio
  too, so a wrong transcript can be fixed and turned into a new benchmark sample with one click.
- **UI** (React): a small always-on-top **overlay pill** near the bottom of the screen (a live voice wave
  while recording, a shimmer while finishing, short text only for errors; no transcript text), a **Settings** window (hotkey, mic, model, dictionary, cleanup, startup), and a
  **History** window (copy, re-paste, edit and "learn this fix" → adds a dictionary entry).
- **tray**: icon with Start/Stop, Settings, History, Quit. App runs in the tray, starts with Windows (option).

## 5. Contracts (do not change without updating this file)

### Rust
```rust
// engine/mod.rs
pub struct AudioClip<'a> { pub samples: &'a [f32], pub sample_rate: u32 } // always 16_000, mono, -1.0..1.0

pub struct EngineCtx<'a> { pub hotwords: &'a [String], pub prev_text: Option<&'a str> }

pub struct Transcript { pub text: String, pub words: Vec<Word>, pub engine: String, pub ms: u32 }
pub struct Word { pub text: String, pub start_ms: u32, pub end_ms: u32, pub confidence: Option<f32> }

pub trait SttEngine: Send + Sync {
    fn id(&self) -> &str;                                  // e.g. "parakeet-tdt-0.6b-v2-int8"
    fn load(&mut self) -> anyhow::Result<()>;              // idempotent
    fn unload(&mut self);
    fn is_loaded(&self) -> bool;
    fn transcribe(&self, clip: AudioClip, ctx: &EngineCtx) -> anyhow::Result<Transcript>;
}

// postprocess/mod.rs
pub struct PostCtx { pub dictionary: Vec<(String, String)>, pub commands_on: bool,
                     pub remove_fillers: bool, pub llm: Option<LlmConfig> }
pub fn run_pipeline(raw: &str, ctx: &PostCtx) -> String;   // non-LLM steps, must be fast (< 2 ms)
pub async fn run_llm(text: &str, cfg: &LlmConfig) -> anyhow::Result<String>;

// output/inserter.rs
pub enum InsertMode { Paste, Type }
pub fn insert_text(text: &str, mode: InsertMode) -> anyhow::Result<()>;

// controller.rs states
pub enum DictationState { Idle, Recording, Finishing, Error(String) }
```

### Tauri commands (UI → Rust)
`get_settings`, `save_settings(settings)`, `list_mics`, `list_models`, `download_model(id)`,
`get_history(limit, offset)`, `repaste(id)`, `learn_fix(id, corrected_text)`, `test_mic()`,
`show_window(label)` (label = `settings` | `history`; added in T03 so the windows can open each other)

### Tauri events (Rust → UI)
`state_changed { state }`, `mic_level { rms }`, `transcript_partial { final_text, partial_text }` (while
recording: `final_text` = committed words not typed into the window yet, `partial_text` = words of the segment
being spoken not committed yet; the overlay no longer shows them), `transcript_ready { id, text, ms_total }`,
`model_download_progress { id, bytes, total }`, `error { message }`

## 6. Performance and size targets

| Metric | Target | How we check |
|---|---|---|
| Release → text (15 s speech, CPU) | ≤ 400 ms | timing logged per dictation, shown in History |
| Real-time factor, Parakeet int8 on CPU | ≤ 0.05 (1 s audio in ≤ 50 ms) | `bench/run.py` |
| Idle RAM, model unloaded / loaded | ≤ 150 MB / ≤ 1.2 GB | Task Manager |
| Installer | ≤ 20 MB | CI artifact size |
| Cold start to tray | < 1 s | manual |

## 7. Accuracy plan (how we actually beat the others)

1. **Measure first.** `bench/` holds ~100 recordings of *you* reading prompts in your real style, plus ~20
   free-form recordings you transcribe by hand. Every engine (including Windows Voice Typing, done by hand, and
   ElevenLabs Scribe via API) is scored with WER and **term accuracy** on your dictionary words.
2. **Choose the model by data.** If Whisper-turbo or Qwen3-ASR beat Parakeet on your accent by more than ~1 WER
   point, they become the default or a "Quality mode" on the GPU.
3. **Bias toward your words.** Hotwords to the engine, then dictionary replacements after it.
4. **Clean input audio.** VAD trimming, gain normalization, warn when the mic level is too low or clipping.
5. **Learn from corrections.** Fixing a transcript in History offers to add the fix to the dictionary and to
   save the clip as a new benchmark sample. Re-run the benchmark after every change: no regressions allowed.

## 8. Security and privacy
- Offline by default; network only for model download (from Hugging Face, checksum-verified) and opt-in cloud.
- API keys in Windows Credential Manager. Transcript text is never logged above DEBUG.
- Code-sign the installer later (unsigned installers trigger SmartScreen warnings).
