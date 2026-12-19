# T10: Post-processing: dictionary, spoken commands, formatting

**Depends on:** T03 (can start before T08). **Suggested AI:** DeepSeek or Sonnet.
**Files:** `app/src-tauri/src/postprocess/` (except `llm.rs`)

## Goal
Pure, fast, well-tested text fixes that make output read like typed text and spell the user's words right.

## Details
- `run_pipeline(raw, ctx)` runs, in order: dictionary → commands → format. Total < 2 ms for 500 words.
- **Dictionary:** entries `from → to`, case-insensitive, whole words/phrases only, longest match first.
  Ship defaults: "cloud code"→"Claude Code", "claude"/"clawed"→"Claude" (only when followed by a model or
  product word like "Opus", "Sonnet", "Code", "AI" OR when the user enables "always"), "open ai"→"OpenAI",
  "chat gpt"→"ChatGPT", "get hub"→"GitHub", "pee npm"/"p npm"→"pnpm", "tory"/"towery"→"Tauri" (with
  context word "app"/"Rust"), "next js"→"Next.js", "dot env"→".env", "jason"→"JSON" (only in tech context).
  Context-dependent rules are allowed: `{ from, to, require_nearby: ["opus","sonnet",...] }`.
  Dictionary `to` words are also returned as hotwords for the engine.
- **Spoken commands** (when on): "new line"→`\n`, "new paragraph"→`\n\n`, "full stop"/"period"→".",
  "comma"→",", "question mark"→"?", "exclamation mark"→"!", "colon"→":", "open quote"/"close quote"→`"`,
  "open bracket"/"close bracket"→`(`/`)`, "bullet point"→`\n- `. Only when spoken as a separate phrase,
  not inside a sentence like "the comma operator" (use simple heuristics + tests).
- **Format:** collapse spaces, no space before `.,?!:`, capitalize after `.?!` and newlines, capitalize "I",
  remove fillers (um, uh, er, ah, "you know" only at clause start) when the setting is on, fix doubled words
  ("the the"). Don't touch text inside backticks.
- Table-driven tests: at least 60 cases including tricky ones.

## Acceptance criteria
- [ ] All tests pass; coverage of each rule
- [x] Bench term accuracy goes up after the dictionary (numbers in Done notes)
- [x] < 2 ms for 500 words (simple benchmark test) (dictionary step; commands/format not built yet)

## Questions
- (2026-12-19, from live typing in T09) `run_pipeline` is now called on small chunks of a few words,
  typed while the user talks, usually mid-sentence. Rules like "capitalize after `.?!`" or "capitalize the first
  word" must not fire at the start of a chunk unless the previously typed text ends a sentence, and spoken
  commands ("new line") may be split across chunks. Suggest adding `prev_text: Option<String>` (text already
  typed in this dictation) to `PostCtx` (contract change, ARCHITECTURE §5) and lowercasing a chunk's first word
  when Parakeet capitalised it only because it started a decode window.

## Done notes

### 2026-12-19: dictionary step + engine hotwords ("My words"), brought forward for the user's terms
User report: "ChatGPT Astra" came out as "Chat GPT Astra … chat GPT Astra … Chat GPT Estra". Built only the
dictionary part of this ticket plus decode-time hotwords; spoken commands and formatting are still to do
(first criterion stays open).

**What's built**
- Decode-time biasing works for Parakeet TDT in sherpa-onnx 2.0.4 (`OfflineTransducerModifiedBeamSearchNeMoDecoder`
  + per-stream hotwords). `SherpaEngine` (`engine/sherpa.rs`): `DecodeOptions` / `with_options`;
  `DecodeOptions::for_hotwords(true)` = `modified_beam_search`, beam width 2, hotwords score 2.0; `false`
  (and `SherpaEngine::new`) = greedy as before. `EngineCtx::hotwords` go in per decode via
  `create_stream_with_hotwords` (no reload when the list changes). sherpa-onnx encodes hotwords with a
  SentencePiece vocab, which Parakeet doesn't ship: `bpe.vocab` is generated from `tokens.txt` (score = -id,
  as SentencePiece BPE does) next to the model on first beam load. Terms with characters the tokens can't spell
  are dropped (one `<unk>` term makes sherpa-onnx skip all of them). `words_from_tokens` / `Transcript.words`
  untouched; beam search still returns token times.
- `postprocess/dictionary.rs`: `apply` = case-insensitive whole-word/phrase replacement, longest match first,
  keeps surrounding punctuation, and **ignores the spaces between words**, so entry "ChatGPT" also fixes
  "chat GPT", "Chat G P T", "chatgpt". Punctuation inside a candidate match stops it ("chat. GPT" stays).
  `run_pipeline` now runs it. 0.19 ms for 546 words with 103 entries (release).
- `open_tail(text, dict)`: live typing never takes text back, so a match split across two typed chunks
  ("Chat" typed, then "GPT") can't be fixed afterwards. `open_tail` returns where the last words may be the
  start of a longer entry (" Chat" when "ChatGPT" is an entry); the typer holds that tail until the next
  words commit or the hotkey is released. Only tails of 3+ letters are held (not "a", "as").
- Settings: `vocabulary: Vec<String>` ("My words", max 500), `Settings::hotwords()` (My words + every
  dictionary `to`), `Settings::post_ctx()` (dictionary pairs, then word → word for each of My words;
  `require_nearby` entries left out until context rules exist). Settings window: "My words" box (one per
  line) and "Replacements" box (`estra -> Astra` per line). `api.ts` has `vocabulary`.
- No §5 contract changed (EngineCtx, PostCtx, run_pipeline as specified). ARCHITECTURE §4 updated.

**Wired (2026-12-19, live-typing session):** `dictation.rs` now loads the engine with
`DecodeOptions::for_hotwords(..)` (engine key `(model, threads, hotwords on)`), snapshots `settings.hotwords()`
when a dictation starts and passes them to every decode, and `type_pending` uses `settings.post_ctx()` and holds
back the `open_tail` while talking (`s.typed += cut`). A test checks the pipeline keeps a chunk's leading space.

**Numbers** (i9-13900HX, CPU, 4 threads; machine was busy with the running app and other builds, so absolute
times are high; configs were interleaved so they are comparable)
- Test clips (`app/src-tauri/testdata/vocab_sapi_{0,1}.wav`, Windows TTS saying "ChatGPT Astra" 3× each):
  greedy 1/6 "ChatGPT"; beam 2 + hotwords ChatGPT, Astra: 6/6 "ChatGPT Astra" (scores 1, 2, 3 all work;
  beam 1 misses one, beam 4 same result as 2).
- Bench, 110 clips, 60 terms from `bench/terms.txt` as hotwords + dictionary (`terms_on_bench`):

  | config | term accuracy (73) | WER whole clip |
  |---|---|---|
  | greedy (before) | 65.8% | 8.70% |
  | greedy + dictionary | 67.1% | 8.57% |
  | beam 2 + hotwords | 76.7% | 7.34% |
  | beam 2 + hotwords + dictionary | 78.1% | 7.21% |

- Live typing (`live_vs_whole`, all 110 clips): greedy WER 15.23%, beam 2 (no hotwords) 14.82%, beam 2 + 60
  hotwords **12.44%**; typing lag unchanged (median 0.64 → 0.60 s, p90 1.12 → 1.11 s).
- Decode cost (`decode_cost`, median of 11 interleaved runs, 60 hotwords): 2 s window greedy 185 / beam 2 + hw
  229 ms (+44); 5 s 407 / 403 (noise); 15 s 876 / 884 (+8). Whole bench, summed: +6.8%. Hotwords themselves
  cost ~nothing; the cost is beam search, so users with no words stay on greedy. Beam 4 cost +80–200 ms per
  decode, which is why the width is 2. Release → text: the last decode is ≤ 5 s of audio, so + ≤ ~45 ms.
- Commands: `cargo test --release hotwords_on_audio|decode_cost|terms_on_bench -- --ignored --nocapture`;
  env `FV_BEAM=2`, `FV_HW_SCORE`, `FV_DECODE=greedy`, `FV_HOTWORDS="ChatGPT,Astra"` (test builds only) also
  apply to the bench tests in `dictation.rs`.

**Files:** `engine/sherpa.rs`, `postprocess/dictionary.rs`, `postprocess/mod.rs`, `settings.rs`, `src/api.ts`,
`src/windows/Settings.tsx`, `src/styles.css`, `testdata/vocab_sapi_{0,1}.wav` (new), `docs/ARCHITECTURE.md`.

**Left / caveats**
- "Estra" → "Astra" is fixed by hotwords on TTS audio; on the user's voice it's untested. If it still comes out
  "Estra", add the replacement `estra -> Astra` (works today, tested). Hotwords can also pull a similar word
  toward a term (e.g. "extra" → "Astra"); none showed up in the bench (WER went down), but watch for it.
- A word from My words is applied everywhere: adding "Rust" capitalises every "rust".
- `require_nearby` context rules, spoken commands, formatting: still to do in this ticket.
- `cargo clippy -D warnings` currently fails only on `dictation.rs:726` (`Commit::is_empty` unused), from the
  other session's work in progress.
