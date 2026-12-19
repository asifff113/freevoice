//! sherpa-onnx engine for NeMo transducer models (Parakeet TDT) (T06).
//!
//! Hotwords (T10): with `DecodeOptions::for_hotwords(true)` the recognizer runs
//! `modified_beam_search` (beam width 2), and each decode gets the user's words as per-stream
//! hotwords (`EngineCtx::hotwords`), which boosts their token sequences while decoding: "ChatGPT"
//! comes out as one word instead of "Chat GPT". Without hotwords it stays on `greedy_search`, the
//! fastest. sherpa-onnx encodes hotwords with a SentencePiece vocab; Parakeet ships only
//! `tokens.txt`, so `bpe.vocab` is written next to it on first load.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};

use super::{AudioClip, EngineCtx, SttEngine, Transcript, Word};

/// How the recognizer decodes. Fixed when the model loads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DecodeOptions {
    /// `modified_beam_search` (needed for hotwords) instead of `greedy_search`.
    pub beam: bool,
    /// Beam width for `modified_beam_search`. 2 fixes the user's words as well as 4 at a fraction
    /// of the cost; 1 misses some (T10 Done notes).
    pub max_active_paths: i32,
    /// Bonus per matched hotword token (log-prob units).
    pub hotwords_score: f32,
}

impl Default for DecodeOptions {
    /// Greedy: what the app used before hotwords.
    fn default() -> Self {
        Self {
            beam: false,
            max_active_paths: 2,
            hotwords_score: 2.0,
        }
    }
}

impl DecodeOptions {
    /// Beam search when the user has words to boost, greedy otherwise.
    pub fn for_hotwords(has_hotwords: bool) -> Self {
        Self {
            beam: has_hotwords,
            ..Self::default()
        }
    }
}

pub struct SherpaEngine {
    id: String,
    dir: PathBuf,
    threads: u32,
    options: DecodeOptions,
    /// True when the loaded recognizer can take per-stream hotwords.
    hotwords_ok: bool,
    /// Characters the model's tokens can spell; a hotword with any other is dropped, because
    /// sherpa-onnx skips every hotword of a stream when one encodes to `<unk>`.
    charset: HashSet<char>,
    recognizer: Option<OfflineRecognizer>,
}

impl SherpaEngine {
    pub fn new(id: &str, dir: PathBuf, threads: u32) -> Self {
        Self::with_options(id, dir, threads, default_options())
    }

    pub fn with_options(id: &str, dir: PathBuf, threads: u32, options: DecodeOptions) -> Self {
        Self {
            id: id.to_string(),
            dir,
            threads: threads.max(1),
            options,
            hotwords_ok: false,
            charset: HashSet::new(),
            recognizer: None,
        }
    }
}

#[cfg(not(test))]
fn default_options() -> DecodeOptions {
    DecodeOptions::default()
}

/// Tests can compare decoders without code changes: FV_DECODE=greedy|beam, FV_BEAM=4,
/// FV_HW_SCORE=2. FV_BEAM or FV_HOTWORDS alone also turn beam search on.
#[cfg(test)]
fn default_options() -> DecodeOptions {
    let d = DecodeOptions::default();
    let env = |k: &str| std::env::var(k).ok();
    DecodeOptions {
        beam: match env("FV_DECODE").as_deref() {
            Some("greedy") => false,
            Some(_) => true,
            None => env("FV_BEAM").is_some() || env("FV_HOTWORDS").is_some(),
        },
        max_active_paths: env("FV_BEAM")
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.max_active_paths),
        hotwords_score: env("FV_HW_SCORE")
            .and_then(|v| v.parse().ok())
            .unwrap_or(d.hotwords_score),
    }
}

/// Hotwords used when the caller passes none. Only in tests (FV_HOTWORDS="ChatGPT,Astra"), so the
/// bench tests in dictation.rs can be run with hotwords without changing them.
#[cfg(test)]
fn fallback_hotwords() -> Vec<String> {
    std::env::var("FV_HOTWORDS")
        .map(|v| v.split(',').map(|w| w.trim().to_string()).collect())
        .unwrap_or_default()
}

#[cfg(not(test))]
fn fallback_hotwords() -> Vec<String> {
    Vec::new()
}

/// One hotword per line, as sherpa-onnx wants them. Characters that would break the format (NUL,
/// line breaks, ":" for scores and "/" which sherpa-onnx also treats as a separator) become spaces.
/// Terms with a character `spellable` rejects, empty terms and duplicates are dropped.
pub fn hotwords_text(words: &[String], spellable: impl Fn(char) -> bool) -> String {
    let mut seen: Vec<String> = Vec::new();
    for w in words {
        let clean: String = w
            .chars()
            .map(|c| {
                if matches!(c, '\0' | '\n' | '\r' | '/' | ':') {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
        if !clean.is_empty()
            && !seen.contains(&clean)
            && clean.chars().all(|c| c == ' ' || spellable(c))
        {
            seen.push(clean);
        }
    }
    seen.join("\n")
}

/// `tokens.txt` ("piece id" per line) → SentencePiece-style `bpe.vocab` ("piece\tscore"). Scores
/// follow SentencePiece BPE (earlier merges score higher); special tokens get 0.
pub fn bpe_vocab_from_tokens(tokens: &str) -> String {
    let mut out = String::new();
    for line in tokens.lines() {
        let Some((piece, id)) = line.rsplit_once(' ') else {
            continue;
        };
        let Ok(id) = id.trim().parse::<i64>() else {
            continue;
        };
        if piece.is_empty() {
            continue;
        }
        let score = if piece.starts_with('<') && piece.ends_with('>') {
            0
        } else {
            -id
        };
        out.push_str(&format!("{piece}\t{score}\n"));
    }
    out
}

/// Every character in the model's tokens (the "▁" word marker excluded).
fn token_charset(tokens: &str) -> HashSet<char> {
    tokens
        .lines()
        .filter_map(|l| l.rsplit_once(' ').map(|(piece, _)| piece))
        .filter(|p| !(p.starts_with('<') && p.ends_with('>')))
        .flat_map(str::chars)
        .filter(|&c| c != '\u{2581}')
        .collect()
}

/// Writes `bpe.vocab` next to `tokens.txt` if it is missing. Returns its path.
fn ensure_bpe_vocab(dir: &Path) -> anyhow::Result<PathBuf> {
    let path = dir.join("bpe.vocab");
    if !path.is_file() {
        let tokens = std::fs::read_to_string(dir.join("tokens.txt"))?;
        let tmp = dir.join("bpe.vocab.tmp");
        std::fs::write(&tmp, bpe_vocab_from_tokens(&tokens))?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(path)
}

/// First file in `dir` named `<stem>*.onnx` (handles encoder.onnx and encoder.int8.onnx).
fn find_onnx(dir: &Path, stem: &str) -> anyhow::Result<String> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|x| x == "onnx")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(stem))
        })
        .collect();
    found.sort();
    found
        .first()
        .map(|p| p.to_string_lossy().into_owned())
        .ok_or_else(|| anyhow::anyhow!("{stem}*.onnx not found in {}", dir.display()))
}

impl SttEngine for SherpaEngine {
    fn id(&self) -> &str {
        &self.id
    }

    fn load(&mut self) -> anyhow::Result<()> {
        if self.recognizer.is_some() {
            return Ok(());
        }
        let tokens = self.dir.join("tokens.txt");
        anyhow::ensure!(
            tokens.is_file(),
            "speech model '{}' is not installed (expected {})",
            self.id,
            self.dir.display()
        );
        let t = Instant::now();
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.transducer = OfflineTransducerModelConfig {
            encoder: Some(find_onnx(&self.dir, "encoder")?),
            decoder: Some(find_onnx(&self.dir, "decoder")?),
            joiner: Some(find_onnx(&self.dir, "joiner")?),
        };
        config.model_config.tokens = Some(tokens.to_string_lossy().into_owned());
        config.model_config.model_type = Some("nemo_transducer".into());
        config.model_config.num_threads = self.threads as i32;
        config.model_config.provider = Some("cpu".into());
        let mut hotwords_ok = false;
        if self.options.beam {
            config.decoding_method = Some("modified_beam_search".into());
            config.max_active_paths = self.options.max_active_paths.max(1);
            config.hotwords_score = self.options.hotwords_score;
            match ensure_bpe_vocab(&self.dir) {
                Ok(vocab) => {
                    config.model_config.modeling_unit = Some("bpe".into());
                    config.model_config.bpe_vocab = Some(vocab.to_string_lossy().into_owned());
                    self.charset = std::fs::read_to_string(&tokens)
                        .map(|t| token_charset(&t))
                        .unwrap_or_default();
                    hotwords_ok = true;
                }
                Err(e) => tracing::warn!("hotwords off: cannot write bpe.vocab: {e:#}"),
            }
        } else {
            config.decoding_method = Some("greedy_search".into());
        }
        let recognizer = OfflineRecognizer::create(&config)
            .ok_or_else(|| anyhow::anyhow!("sherpa-onnx could not load '{}'", self.id))?;
        self.recognizer = Some(recognizer);
        self.hotwords_ok = hotwords_ok;
        tracing::info!(
            "speech model {} loaded in {} ms ({})",
            self.id,
            t.elapsed().as_millis(),
            if self.options.beam {
                "beam search"
            } else {
                "greedy"
            }
        );
        Ok(())
    }

    fn unload(&mut self) {
        if self.recognizer.take().is_some() {
            tracing::info!("speech model {} unloaded", self.id);
        }
    }

    fn is_loaded(&self) -> bool {
        self.recognizer.is_some()
    }

    fn transcribe(&self, clip: AudioClip, ctx: &EngineCtx) -> anyhow::Result<Transcript> {
        let rec = self
            .recognizer
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("speech model not loaded"))?;
        let t = Instant::now();
        let fallback;
        let hotwords = if ctx.hotwords.is_empty() {
            fallback = fallback_hotwords();
            &fallback[..]
        } else {
            ctx.hotwords
        };
        let hotwords = if self.hotwords_ok {
            hotwords_text(hotwords, |c| self.charset.contains(&c))
        } else {
            String::new()
        };
        let stream = if hotwords.is_empty() {
            rec.create_stream()
        } else {
            rec.create_stream_with_hotwords(&hotwords)
        };
        stream.accept_waveform(clip.sample_rate as i32, clip.samples);
        rec.decode(&stream);
        let (text, words) = stream
            .get_result()
            .map(|r| {
                let words = words_from_tokens(
                    &r.text,
                    &r.tokens,
                    r.timestamps.as_deref().unwrap_or_default(),
                    r.durations.as_deref().unwrap_or_default(),
                );
                (r.text.trim().to_string(), words)
            })
            .unwrap_or_default();
        Ok(Transcript {
            text,
            words,
            engine: self.id.clone(),
            ms: t.elapsed().as_millis() as u32,
        })
    }
}

/// Words of `text` (split on whitespace) with times from the BPE tokens. Each token's letters are
/// matched to the text, so every word of the text gets a time even where the model puts no word
/// mark on a token: digit tokens have none, yet the text says "opus 5.5" (one word by the marks).
/// When the tokens don't spell the text, words fall back to the marks (a token starting with a space
/// or "▁" starts a word). `timestamps` are token start times in seconds; `durations` (TDT models)
/// their lengths. Returns an empty list when there are no timestamps.
pub fn words_from_tokens(
    text: &str,
    tokens: &[String],
    timestamps: &[f32],
    durations: &[f32],
) -> Vec<Word> {
    if tokens.len() != timestamps.len() {
        return Vec::new();
    }
    words_by_text(text, tokens, timestamps, durations)
        .unwrap_or_else(|| words_by_marks(tokens, timestamps, durations))
}

fn token_end(timestamps: &[f32], durations: &[f32], i: usize) -> f32 {
    timestamps[i] + durations.get(i).copied().unwrap_or(0.08)
}

fn ms(s: f32) -> u32 {
    (s.max(0.0) * 1000.0).round() as u32
}

fn words_by_text(
    text: &str,
    tokens: &[String],
    timestamps: &[f32],
    durations: &[f32],
) -> Option<Vec<Word>> {
    let texts: Vec<&str> = text.split_whitespace().collect();
    // (word index, char) for every non-space char of the text
    let chars: Vec<(usize, char)> = texts
        .iter()
        .enumerate()
        .flat_map(|(i, w)| w.chars().map(move |c| (i, c)))
        .collect();
    let mut times: Vec<Option<(f32, f32)>> = vec![None; texts.len()];
    let mut pos = 0;
    for (i, tok) in tokens.iter().enumerate() {
        let end = token_end(timestamps, durations, i);
        for c in tok
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '\u{2581}')
        {
            let &(w, tc) = chars.get(pos)?;
            if tc != c {
                return None;
            }
            pos += 1;
            let t = times[w].get_or_insert((timestamps[i], end));
            t.1 = end;
        }
    }
    if pos != chars.len() {
        return None;
    }
    texts
        .iter()
        .zip(times)
        .map(|(w, t)| {
            t.map(|(a, b)| Word {
                text: w.to_string(),
                start_ms: ms(a),
                end_ms: ms(b),
                confidence: None,
            })
        })
        .collect()
}

fn words_by_marks(tokens: &[String], timestamps: &[f32], durations: &[f32]) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    for (i, (tok, &ts)) in tokens.iter().zip(timestamps).enumerate() {
        let starts_word = tok.starts_with(' ') || tok.starts_with('\u{2581}');
        let piece = tok.trim_start_matches([' ', '\u{2581}']);
        let end = token_end(timestamps, durations, i);
        match words.last_mut() {
            Some(w) if !starts_word => {
                w.text.push_str(piece);
                w.end_ms = ms(end);
            }
            _ if piece.is_empty() => {}
            _ => words.push(Word {
                text: piece.to_string(),
                start_ms: ms(ts),
                end_ms: ms(end),
                confidence: None,
            }),
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_from_tokens_groups_pieces() {
        let toks = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // (text, tokens, timestamps, durations, expected (text, start, end))
        type Case<'a> = (
            &'a str,
            Vec<String>,
            Vec<f32>,
            Vec<f32>,
            Vec<(&'a str, u32, u32)>,
        );
        let cases: Vec<Case> = vec![
            (
                "I asked Claude.",
                toks(&[" I", " as", "ked", " Cla", "ude", "."]),
                vec![0.0, 0.24, 0.32, 0.56, 0.64, 0.8],
                vec![0.08, 0.08, 0.16, 0.08, 0.08, 0.08],
                vec![("I", 0, 80), ("asked", 240, 480), ("Claude.", 560, 880)],
            ),
            // "▁" marks and no durations (80 ms assumed)
            (
                "hello there",
                toks(&["\u{2581}hel", "lo", "\u{2581}there"]),
                vec![0.1, 0.2, 0.5],
                vec![],
                vec![("hello", 100, 280), ("there", 500, 580)],
            ),
            // a leading piece without a space still starts the first word
            ("ok", toks(&["ok"]), vec![0.0], vec![], vec![("ok", 0, 80)]),
            // digit tokens carry no word mark, but the text has a space: the text decides
            (
                "opus 5.5, I",
                toks(&[" op", "us", "5", ".", "5", ",", " I"]),
                vec![0.0, 0.1, 0.4, 0.5, 0.6, 0.7, 1.0],
                vec![0.1, 0.1, 0.1, 0.1, 0.1, 0.1, 0.1],
                vec![("opus", 0, 200), ("5.5,", 400, 800), ("I", 1000, 1100)],
            ),
            // "ChatGPT" said as one word, two words in the text: both get the token's time
            (
                "chat GPT",
                toks(&[" chatG", "PT"]),
                vec![0.0, 0.3],
                vec![0.3, 0.2],
                vec![("chat", 0, 300), ("GPT", 0, 500)],
            ),
            // tokens that don't spell the text: back to the word marks
            (
                "x y",
                toks(&[" a", " b"]),
                vec![0.0, 0.2],
                vec![],
                vec![("a", 0, 80), ("b", 200, 280)],
            ),
            // no timestamps → no words
            ("a b", toks(&[" a", " b"]), vec![], vec![], vec![]),
            ("", vec![], vec![], vec![], vec![]),
        ];
        for (text, tokens, ts, durs, want) in cases {
            let got: Vec<(String, u32, u32)> = words_from_tokens(text, &tokens, &ts, &durs)
                .into_iter()
                .map(|w| (w.text, w.start_ms, w.end_ms))
                .collect();
            let want: Vec<(String, u32, u32)> = want
                .into_iter()
                .map(|(t, a, b)| (t.to_string(), a, b))
                .collect();
            assert_eq!(got, want, "{tokens:?}");
        }
    }

    #[test]
    fn hotwords_text_cleans_and_dedups() {
        let w = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let cases: Vec<(Vec<String>, &str)> = vec![
            (w(&[]), ""),
            (w(&["ChatGPT", "Astra"]), "ChatGPT\nAstra"),
            (w(&["  Claude   Code ", "", "  "]), "Claude Code"),
            (
                w(&["a/b", "x\0y", "two\nlines", "k:2"]),
                "a b\nx y\ntwo lines\nk 2",
            ),
            (w(&["Astra", "Astra"]), "Astra"),
        ];
        for (input, want) in cases {
            assert_eq!(hotwords_text(&input, |_| true), want, "{input:?}");
        }
        // terms the model can't spell are dropped
        let ascii = |c: char| c.is_ascii();
        assert_eq!(hotwords_text(&w(&["Astra", "日本", "Zoë"]), ascii), "Astra");
    }

    #[test]
    fn token_charset_skips_markers() {
        let set = token_charset("<unk> 0\n\u{2581}Ab 1\nc 2\n<blk> 3\n");
        let mut got: Vec<char> = set.into_iter().collect();
        got.sort();
        assert_eq!(got, vec!['A', 'b', 'c']);
    }

    #[test]
    fn decode_options_choice() {
        assert!(!DecodeOptions::default().beam);
        assert!(!DecodeOptions::for_hotwords(false).beam);
        let o = DecodeOptions::for_hotwords(true);
        assert!(o.beam);
        assert_eq!(o.max_active_paths, 2);
    }

    #[test]
    fn bpe_vocab_from_tokens_format() {
        let tokens = "<unk> 0\n\u{2581}t 1\nin 4\n<blk> 1024\nbroken\n";
        assert_eq!(
            bpe_vocab_from_tokens(tokens),
            "<unk>\t0\n\u{2581}t\t-1\nin\t-4\n<blk>\t0\n"
        );
    }

    fn read_wav(path: &Path) -> Vec<f32> {
        let bytes = std::fs::read(path).unwrap();
        let pos = bytes.windows(4).position(|w| w == b"data").unwrap() + 8;
        bytes[pos..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0)
            .collect()
    }

    fn load(options: DecodeOptions) -> SherpaEngine {
        let id = super::super::models::DEFAULT_MODEL_ID;
        let mut e = SherpaEngine::with_options(
            id,
            super::super::models::model_dir(id).unwrap(),
            4,
            options,
        );
        e.load().unwrap();
        e
    }

    /// Hotwords on real audio: "ChatGPT Astra" spoken by two Windows voices (testdata/), plus the
    /// bench clip with "ChatGPT" when it exists. Needs the installed model:
    /// cargo test --release hotwords_on_audio -- --ignored --nocapture
    #[test]
    #[ignore]
    fn hotwords_on_audio() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut clips: Vec<PathBuf> = ["vocab_sapi_0.wav", "vocab_sapi_1.wav"]
            .iter()
            .map(|n| root.join("testdata").join(n))
            .collect();
        let bench = root.join("../../bench/recordings/tech_terms_015.wav");
        if bench.is_file() {
            clips.push(bench);
        }
        let hotwords: Vec<String> = vec!["ChatGPT".into(), "Astra".into()];
        let greedy = load(DecodeOptions {
            beam: false,
            ..DecodeOptions::default()
        });
        let beam = load(DecodeOptions {
            beam: true,
            ..default_options()
        });
        for clip in &clips {
            let audio = read_wav(clip);
            let clip_ = AudioClip {
                samples: &audio,
                sample_rate: 16_000,
            };
            println!("{}:", clip.file_name().unwrap().to_string_lossy());
            let g = greedy.transcribe(clip_, &EngineCtx::default()).unwrap();
            println!("  greedy          {:>4} ms  {}", g.ms, g.text);
            let b = beam.transcribe(clip_, &EngineCtx::default()).unwrap();
            println!("  beam            {:>4} ms  {}", b.ms, b.text);
            let ctx = EngineCtx {
                hotwords: &hotwords,
                prev_text: None,
            };
            let h = beam.transcribe(clip_, &ctx).unwrap();
            println!("  beam + hotwords {:>4} ms  {}", h.ms, h.text);
            assert!(
                !h.words.is_empty(),
                "beam search must still give word times"
            );
            if clip.to_string_lossy().contains("vocab_sapi") {
                assert_eq!(h.text.matches("ChatGPT Astra").count(), 3, "{}", h.text);
            }
        }
    }

    /// Decode time of 2 s, 5 s and 15 s windows (bench audio): greedy vs beam vs beam + hotwords
    /// (the bench terms list). Median of 11 interleaved runs; FV_BEAM sets the beam width. Needs the installed model and bench recordings:
    /// cargo test --release decode_cost -- --ignored --nocapture
    #[test]
    #[ignore]
    fn decode_cost() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench");
        let mut audio = Vec::new();
        for n in [
            "tech_terms_001",
            "ai_prompts_056",
            "ai_prompts_060",
            "everyday_016",
        ] {
            audio.extend(read_wav(&root.join("recordings").join(format!("{n}.wav"))));
        }
        let terms: Vec<String> = std::fs::read_to_string(root.join("terms.txt"))
            .unwrap()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(String::from)
            .collect();
        let greedy = load(DecodeOptions {
            beam: false,
            ..DecodeOptions::default()
        });
        let beam = load(DecodeOptions {
            beam: true,
            ..default_options()
        });
        let ms = |e: &SherpaEngine, secs: usize, hw: &[String]| {
            let clip = AudioClip {
                samples: &audio[..(secs * 16_000).min(audio.len())],
                sample_rate: 16_000,
            };
            let ctx = EngineCtx {
                hotwords: hw,
                prev_text: None,
            };
            e.transcribe(clip, &ctx).unwrap().ms
        };
        let median = |v: &mut Vec<u32>| {
            v.sort();
            v[v.len() / 2]
        };
        println!(
            "{} hotwords, beam width {}",
            terms.len(),
            default_options().max_active_paths
        );
        for secs in [2, 5, 15] {
            // interleaved, so a busy machine slows all three alike
            let (mut g, mut b, mut h) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..11 {
                g.push(ms(&greedy, secs, &[]));
                b.push(ms(&beam, secs, &[]));
                h.push(ms(&beam, secs, &terms));
            }
            println!(
                "{secs:>2} s: greedy {} ms, beam {} ms, beam + hotwords {} ms",
                median(&mut g),
                median(&mut b),
                median(&mut h)
            );
        }
    }

    /// How often `term` occurs in `text` as a whole word or phrase, case-insensitive.
    fn count_term(text: &str, term: &str) -> usize {
        let (text, term) = (text.to_lowercase(), term.to_lowercase());
        let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        text.match_indices(&term)
            .filter(|(i, _)| {
                edge(text[..*i].chars().next_back()) && edge(text[i + term.len()..].chars().next())
            })
            .count()
    }

    /// Term accuracy and WER on the bench recordings (whole clips): greedy vs beam + hotwords
    /// (the bench terms list), each with and without the dictionary built from the same list.
    /// Needs the installed model and bench recordings:
    /// cargo test --release terms_on_bench -- --ignored --nocapture
    #[test]
    #[ignore]
    fn terms_on_bench() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench");
        let terms: Vec<String> = std::fs::read_to_string(root.join("terms.txt"))
            .unwrap()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(String::from)
            .collect();
        let dict: Vec<(String, String)> = terms.iter().map(|t| (t.clone(), t.clone())).collect();
        let mut names: Vec<PathBuf> = std::fs::read_dir(root.join("recordings"))
            .unwrap()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "wav"))
            .collect();
        names.sort();
        let greedy = load(DecodeOptions::for_hotwords(false));
        let beam = load(DecodeOptions {
            beam: true,
            ..default_options()
        });
        let words = |t: &str| {
            t.split_whitespace()
                .map(|w| {
                    w.chars()
                        .filter(|c| c.is_alphanumeric())
                        .collect::<String>()
                        .to_lowercase()
                })
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
        };
        let wer = |r: &str, h: &str| {
            let (r, h) = (words(r), words(h));
            let mut row: Vec<usize> = (0..=h.len()).collect();
            for (i, rw) in r.iter().enumerate() {
                let mut next = vec![i + 1];
                for (j, hw) in h.iter().enumerate() {
                    next.push(
                        (row[j] + usize::from(rw != hw))
                            .min(row[j + 1] + 1)
                            .min(next[j] + 1),
                    );
                }
                row = next;
            }
            (row[h.len()], r.len())
        };
        // per config: (term hits, word errors); config order below
        let labels = [
            "greedy",
            "greedy + dictionary",
            "beam + hotwords",
            "beam + hotwords + dictionary",
        ];
        let mut score = [(0usize, 0usize); 4];
        let (mut term_total, mut word_total) = (0, 0);
        let mut ms = [0u32; 2];
        for path in &names {
            let Ok(reference) = std::fs::read_to_string(path.with_extension("txt")) else {
                continue;
            };
            let audio = read_wav(path);
            let clip = AudioClip {
                samples: &audio,
                sample_rate: 16_000,
            };
            let g = greedy.transcribe(clip, &EngineCtx::default()).unwrap();
            let ctx = EngineCtx {
                hotwords: &terms,
                prev_text: None,
            };
            let b = beam.transcribe(clip, &ctx).unwrap();
            ms[0] += g.ms;
            ms[1] += b.ms;
            let hyps = [
                g.text.clone(),
                crate::postprocess::dictionary::apply(&g.text, &dict),
                b.text.clone(),
                crate::postprocess::dictionary::apply(&b.text, &dict),
            ];
            word_total += wer(&reference, "").1;
            for t in &terms {
                let want = count_term(&reference, t);
                term_total += want;
                for (k, h) in hyps.iter().enumerate() {
                    score[k].0 += want.min(count_term(h, t));
                }
            }
            for (k, h) in hyps.iter().enumerate() {
                score[k].1 += wer(&reference, h).0;
            }
            if std::env::var("FV_TRACE").is_ok() && hyps[0] != hyps[3] {
                println!(
                    "{}\n  ref:    {reference}\n  greedy: {}\n  hw+dict: {}",
                    path.file_name().unwrap().to_string_lossy(),
                    hyps[0],
                    hyps[3]
                );
            }
        }
        println!(
            "{} clips, {} terms in references, {} words; decode total greedy {} ms, beam + hotwords {} ms",
            names.len(),
            term_total,
            word_total,
            ms[0],
            ms[1]
        );
        for (label, (hits, errs)) in labels.iter().zip(score) {
            println!(
                "{label:<30} terms {hits}/{term_total} ({:.1}%), WER {:.2}%",
                100.0 * hits as f32 / term_total as f32,
                100.0 * errs as f32 / word_total as f32
            );
        }
    }

    #[test]
    fn count_term_whole_words() {
        let cases = [
            ("Ask ChatGPT, then chatgpt.", "ChatGPT", 2),
            ("ChatGPTs", "ChatGPT", 0),
            ("use GitHub Actions now", "GitHub Actions", 1),
            ("Node.js", "Node", 1),
            ("", "x", 0),
        ];
        for (text, term, n) in cases {
            assert_eq!(count_term(text, term), n, "{text} / {term}");
        }
    }
}
