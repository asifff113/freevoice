# T09: VAD and segment-while-talking

**Depends on:** T08. **Suggested AI:** Opus 4.8. **Files:** `app/src-tauri/src/vad/`, `controller.rs`

## Goal
Long dictations feel instant: transcribe finished segments in the background while the user is still talking.

## Details
- Silero VAD (sherpa-onnx) on the 16 kHz stream during recording.
- A segment ends at a pause ≥ 300 ms (setting) or is force-cut at 25 s at the quietest 100 ms of the last 3 s.
  Keep 150 ms of padding on each side.
- Each finished segment goes to a single background transcription worker (in order). On release, only the last
  segment is left to transcribe. Join with single spaces; pass the previous segment's text as `prev_text`.
- Drop segments with no speech (stops "Thank you." style hallucinations on silence, mainly for Whisper).
- Compare: on the bench set, VAD-segmented transcription must not be worse than whole-clip transcription
  (WER within +0.3 points). Add a mode to `bench/run.py` or a Rust test binary to check this.

## Acceptance criteria
- [ ] 60 s dictation: release → text ≤ 500 ms
- [ ] WER on bench set not worse than whole-clip by more than 0.3 points (numbers in Done notes)
- [ ] Silence-only recording inserts nothing

## Questions

## Done notes

### Live typing while talking (2026-12-19, Opus; follow-up to user testing)
**What:** words now go into the focused window while you speak, not only after each pause.
- `dictation.rs`: stable-prefix commit (LocalAgreement-2) on the partial decodes. Pure functions with
  table-driven tests: `stable_new_words(prev, newest, committed)`, `committed_end` (aligns the committed words
  with a new decode by word edit distance, so a decode that gains/drops a word at the front doesn't make us
  type a word twice; this is why it takes the committed words, not just a count), `reanchor_point`,
  `append_words`, and `SegmentCommitter` (per-segment state: partial → new words, finish → the rest).
- `PARTIAL_EVERY` 350 → 250 ms, measured from decode start; the worker still waits one 30 ms tick between
  decodes, so commands, the VAD and the mic keep being served.
- Partials and the segment's final decode start at the same sample (`seg_from`, set when the VAD first hears
  speech, 0.85 s back), so their words line up.
- **Window cap:** decode time grows ~45 ms per second of window (9–11 s windows took 430–520 ms, which would
  have stalled the worker and broken the 400 ms release budget). Once the window passes 5 s it moves up to a
  committed word ~2 s back, preferring a pause (cut mid-gap) using token times. A first try with 1 s context
  cost accuracy ("It records video" → "at crocos wadio"); 2 s context matches full-window quality on the bench
  clips below.
- `engine/sherpa.rs`: `Transcript.words` is now filled from sherpa-onnx token timestamps/durations
  (`words_from_tokens`, tested). Inside the existing contract (the field already existed, was empty).
- Live chunks are typed with SendInput (`InsertMode::Type`) whatever the paste/type setting: paste would swap
  the clipboard every few hundred ms and block the worker 250 ms each time (`PASTE_SETTLE`). The final flush on
  stop still uses the user's setting. In push-to-talk, committed words wait until the hotkey is released.
- `mic_level` is now one event per 32 ms of audio (`LEVEL_EVERY` = 512 samples), cut by audio time, so after a
  decode several arrive at once; the overlay queues them.

**Measured** (`cargo test --release real_audio -- --ignored --nocapture`, 4 threads, i9-13900HX, 30 ms chunks):

| clip | audio | partial decode median / p90 / worst | final decodes | words live / at segment end | first seen → typed (median / p90) |
|---|---|---|---|---|---|
| tech_terms_001 | 6.3 s | 158 / 227 / 241 ms | 151 ms | 13 / 1 | 0.65 / 1.02 s |
| ai_prompts_056 | 23.5 s | 160 / 229 / 267 ms | 148–232 ms | 63 / 2 | 0.49 / 0.76 s |
| ai_prompts_060 | 14.3 s | 150 / 228 / 244 ms | 87–165 ms | 39 / 3 | 0.48 / 0.88 s |
| everyday_016 | 11.4 s | 75 / 122 / 148 ms | 70–148 ms | 10 / 10 | 0.38 / 1.46 s |

"First seen → typed" is from the first partial that contained the word to the moment it is typed, so the
real spoken → typed lag is about that plus up to 250 ms: roughly 0.6–1 s typical. Release → text: only the
rest of the last ≤ ~5 s window is decoded (≤ ~270 ms) + 80 ms post-roll; if a partial decode is running when
the key is released, add up to its remaining time (typically < 150 ms). Not yet measured in the live app.

### Follow-up after the user's first live test (2026-12-19)
User report: words appear live, but (1) the wave pill blocks the view, (2) "ChatGPT Astra" was not caught
properly, (3) a full stop was added before the sentence was finished.
- Cause of (2)/(3): each VAD segment (any pause ≥ 0.35 s) was decoded on its own, so Parakeet ended it with
  a full stop, capitalised the next segment's first word, and a name spoken across a pause was split.
- `Live` (in `dictation.rs`) now owns the decode window and commit state; the worker and the real-audio test
  both drive it. The window is `ctx` (the last ~2 s of the speech before, kept across pauses) + the new
  speech, so the model hears how the sentence started.
- A segment's trailing punctuation is held back. When the next words commit, it is kept if either of the
  last two decodes has it after that word (punctuation flickers between decodes), else dropped; kept
  sentence ends capitalise the next word. On stop the held mark goes in.
- `align` replaces word-count alignment with letter-level alignment, so "chat GPT" ↔ "ChatGPT" line up;
  when a typed word grows in later decodes ("trade" → "trade-offs.", "chat" → "ChatGPT") the rest is typed
  onto it ("-offs.", "GPT") once two decodes agree, instead of being lost.
- Before → after on the bench clips: "pastes The results" → "pastes the results"; "Please Called me back.
  When you get" → "Please call me back when you get"; "explain the trade" (lost "offs") → "explain the
  trade-offs."; "test it wait for my" → "test it. Wait for my".
- Partial decodes are a bit slower because the window nearly always holds ~2 s of context: median 143–192 ms,
  worst 253 ms (≤ 5 s window); pause decodes 81–237 ms; first seen → typed median 0.46–0.65 s, p90 ≤ 1.02 s.
- "ChatGPT Astra" itself was not in the bench set and I couldn't hear the user's audio (release builds don't
  log transcripts). Rare names still depend on the model; the real fix is hotwords/dictionary (T10/T12).
- (1): pill shrunk to 100×26, more see-through, and moved down to just above the taskbar (gap 96 → 52 px).

### Second live test: "ChatGPT Astra" → "And G P T Astra Chat GPT Astra …" (2026-12-19)
- Vocabulary ("ChatGPT" one word, "Astra") went to its own session (T10 Done notes: "My words", hotwords
  with beam 2, dictionary). Its wiring is now in `dictation.rs`: engine key `(model, threads, hotwords on)`,
  `SherpaEngine::with_options(.., DecodeOptions::for_hotwords(..))`, hotwords snapshot per dictation passed
  to every decode, `settings.post_ctx()` + `dictionary::open_tail` hold-back in `type_pending`.
- New ignored test `live_vs_whole_on_bench` (`FV_TUNINGS="hold:first:lookback,…" FV_STEP=2`): live typing
  vs decoding each clip whole, against the bench references. Findings (55 clips, greedy, no hotwords):

  | setting | WER | clips with first two words wrong | first seen → typed (median / p90) |
  |---|---|---|---|
  | whole clip | 8.85% | 9 | – |
  | live, as shipped before | 16.11% | 20 | 0.64 / 1.16 s |
  | hold 300 / 500 ms after each word | 15.82 / 15.24% | 20 / 20 | 0.65 / 0.83 s median |
  | wait for 1.2 / 1.8 s of audio before the first words | 15.67 / 15.09% | 20 / 18 | 0.65 / 0.71 s median |
  | window lead-in 0.85 → 1.5 / 2.5 s (with the align fix) | 14.66 / 14.37% | 19 / 19 | 0.65 / 0.66 s median |

- Bugs found from the traces and fixed: the "grown word" rule glued endings onto words that were not
  the start of the new word ("two" → "twoday's", "expiry" → "expiryd"); now the typed word must be exactly
  how the longer word starts. That also removes a duplicate ("make sure that the make sure that") and a lost
  last word it caused.
- Shipped: `LiveTuning { hold_ms: 0, first_ms: 0, lookback_ms: 1500 }` (lead-in 1.5 s: −1.3 points WER,
  no extra lag). Hold-back and waiting barely help and add lag, so they stay at 0 (knobs kept for tests).
- What's left: live typing still has ~1.6× the word errors of decoding the whole clip, mostly the first
  words of a dictation ("Review" → "Remove", "Write a" → "Right, a"): the model hears only the start of
  the sentence, and typed text is never taken back. Closing that gap needs either a short delay before
  typing the first words, or rewriting typed text (backspace), which the user ruled out for now.
- "And G P T" for "ChatGPT" at the start may also be the mic opening cold: the mic stays open only 60 s
  after a dictation (`MIC_WARM_FOR`), and if you start talking right after the hotkey on a cold mic the first
  syllable can be lost. Not changed (keeping the mic always open shows Windows' mic-in-use icon).
- Someone else's edits in `dictation.rs` were kept: `apply` no longer starts the text with a lone "." from
  a breath, and the final flush types instead of pasting once live keys were typed. Removed the now-unused
  `Commit::is_empty` (the clippy error the vocabulary session saw).

### Third live test: "Opus 5.5" said several times → repeated fragments (2026-12-20)
User's output: "I see opaque fake point five. I say it opposed five point five. … I said it sight sight
side …" (phrases typed twice, fragments). Reproduced offline with Windows TTS clips of the phrase repeated
6× (short, long and no pauses, fast) through the new ignored test `live_on_wav` (`FV_WAV=a.wav;b.wav`,
optional `FV_HOTWORDS`, `FV_VERBOSE`, `FV_TRACE`).
- **Root cause:** digit tokens carry no word mark, so `words_from_tokens` made "opus 5.5," one timed word
  while the text had two. Word times then never matched the text, which silently turned off the 5 s window
  cap, the context across pauses and the hold-back: windows grew to 9 s+, decodes to ~1 s, and alignment
  on long repetitive windows went wrong. Fix (`engine/sherpa.rs`): words now come from the text, with each
  token's letters matched to it (falls back to the word marks if they don't spell the text).
- The model writes the same number as "5.5" in one decode and "five point five" in the next. `align` now
  compares digits spelled out ("5.5" = "fivepointfive", `key_letters`), so the switch no longer throws
  the alignment off.
- The model often drops or garbles the context words at the start of a window, and with repeated phrases
  the letter alignment can then land a whole phrase off. `SegmentCommitter` now tracks where in the window
  the committed text ends (`committed_ms`) and checks the letter cut against it (`cut_fits`: the last
  committed word started before then, the next word not well before). If it doesn't fit, the last 3
  committed words are matched by letters anywhere within 1 s of that time (`tail_cut`), else by time
  alone (`time_cut`).
- Numbers are committed only once a word follows them (`without_open_number`), so a number still being
  said is not typed half ("five point" then "5.5"), and the chunk reaches the T10 formatter whole
  ("opus five point five I" → "opus 5.5 I").
- Regression tests: `repeated_phrases_are_typed_once`, `numbers_commit_once_a_word_follows`,
  `key_letters_spell_numbers`, number cases in `align_table`, `words_from_tokens_groups_pieces`.
- TTS clips, before → after: the fast clip had ~9 phrases for 6 with fragments; all four clips now have
  each phrase once, no lost words.
- Accuracy is the model hearing "Opus" as "opaque/opposed": add "Opus" under Settings → My words (hotwords
  + spelling). The model can't be retrained on the user's PC in any practical way; My words, the number
  formatter and a bigger model are the levers (T20 covers fine-tuning).

**Known limits / left undone:**
- Typed text is never taken back. When the final decode disagrees with committed words, only the words after
  the aligned point are typed (e.g. a committed "went" stays even if the final says "want").
- Esc cancel no longer removes anything: words typed live stay in the window.
- Number tokens (e.g. "zero", "013") come without a word-start mark, so word times don't match the text there;
  the window just doesn't move for that decode (the VAD still cuts at 20 s).
- Mid-sentence capitals at segment starts ("pastes The results") are still there (Parakeet capitalises each
  decode's first word); see T10 Questions.
- Acceptance criteria above (60 s release ≤ 500 ms, WER vs whole-clip, silence) not re-measured here.
