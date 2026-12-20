//! Text clean-up after the engine. Contract: docs/ARCHITECTURE.md §5.
//! T10: dictionary + context rules -> phonetic matcher -> spoken commands -> formatting.
//! The optional LLM step is T13.

pub mod commands;
pub mod defaults;
pub mod dictionary;
pub mod format;
pub mod llm;
pub mod phonetic;

use serde::{Deserialize, Serialize};

/// A replacement rule that only fires when one of `require_nearby` appears in the text or
/// in the already-typed text of this dictation (empty = always active).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextRule {
    pub from: String,
    pub to: String,
    pub require_nearby: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostCtx {
    /// (from, to) replacements.
    pub dictionary: Vec<(String, String)>,
    pub context_rules: Vec<ContextRule>,
    /// Terms eligible for accent-tolerant phonetic matching and proper-noun case protection.
    pub vocabulary: Vec<String>,
    /// Already-typed text earlier in this dictation (for live chunks & cross-chunk context).
    pub prev_text: Option<String>,
    pub commands_on: bool,
    pub remove_fillers: bool,
    pub llm: Option<LlmConfig>,
    /// What to do with the period at the end of an utterance (T17).
    pub trailing_period: TrailingPeriodMode,
    /// True when this text is the end of an utterance (so the trailing period can be decided).
    pub at_end: bool,
}

/// How the period at the end of an utterance is handled (T17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TrailingPeriodMode {
    /// Keep the period on a full sentence (4+ words), drop it on a short phrase.
    #[default]
    Auto,
    /// Always keep the period the engine produced.
    Always,
    /// Always drop the period (keep "?" and "!").
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LlmProvider {
    #[default]
    Off,
    Ollama,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LlmMode {
    /// Fix errors, fillers, self-corrections only.
    #[default]
    Light,
    /// Also structure a long spoken prompt.
    Prompt,
}

/// Settings for the optional AI clean-up step (T13). Stored in settings.json; API keys are NOT
/// stored here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LlmConfig {
    pub provider: LlmProvider,
    pub model: String,
    pub mode: LlmMode,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            provider: LlmProvider::Off,
            model: String::new(),
            mode: LlmMode::Light,
        }
    }
}

/// Non-LLM steps (dictionary → context rules → phonetic → commands → format). Must stay under
/// 2 ms for 500 words.
pub fn run_pipeline(raw: &str, ctx: &PostCtx) -> String {
    let mut text = dictionary::apply(raw, &ctx.dictionary);
    text = dictionary::apply_context(&text, &ctx.context_rules, ctx.prev_text.as_deref());
    text = phonetic::apply(&text, &ctx.vocabulary);
    if ctx.commands_on {
        text = commands::apply(&text);
    }
    format::apply(&text, ctx)
}

/// Optional AI clean-up. Implemented in T13.
pub async fn run_llm(text: &str, cfg: &LlmConfig) -> anyhow::Result<String> {
    llm::clean(text, cfg).await
}

// ---------------------------------------------------------------------------
// Shared text helpers (word tokens and backtick protection) used by the rules.
// ---------------------------------------------------------------------------

/// One word of a text: wrapping punctuation, the word core, its closing punctuation and the
/// whitespace that followed it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Tok<'a> {
    pub lead: &'a str,
    pub core: &'a str,
    pub trail: &'a str,
    pub space: &'a str,
}

/// Characters that may wrap a word without being part of it.
pub(crate) fn is_wrap(c: char) -> bool {
    matches!(
        c,
        '.' | ','
            | '!'
            | '?'
            | ';'
            | ':'
            | '"'
            | '\''
            | '('
            | ')'
            | '['
            | ']'
            | '“'
            | '”'
            | '‘'
            | '’'
    )
}

/// Splits `text` into leading whitespace and word tokens (same shape as `dictionary.rs`).
pub(crate) fn tokenize(text: &str) -> (&str, Vec<Tok<'_>>) {
    let start = text.len() - text.trim_start().len();
    let lead_ws = &text[..start];
    let mut toks = Vec::new();
    let mut rest = &text[start..];
    while !rest.is_empty() {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = &rest[..end];
        let after = &rest[end..];
        let ws_end = after.len() - after.trim_start().len();
        let space = &after[..ws_end];
        rest = &after[ws_end..];
        let core_start = word.len() - word.trim_start_matches(is_wrap).len();
        let core_end = word.trim_end_matches(is_wrap).len().max(core_start);
        toks.push(Tok {
            lead: &word[..core_start],
            core: &word[core_start..core_end],
            trail: &word[core_end..],
            space,
        });
    }
    (lead_ws, toks)
}

const MASK_OPEN: char = '\u{E000}';
const MASK_CLOSE: char = '\u{E001}';

/// Backtick spans (`` `...` ``) are replaced by placeholder tokens while rules run, then restored
/// verbatim. Unpaired backticks protect everything to the end of the text.
pub(crate) struct Masked {
    pub text: String,
    saved: Vec<String>,
}

pub(crate) fn mask_backticks(input: &str) -> Masked {
    let mut out = String::with_capacity(input.len());
    let mut saved = Vec::new();
    let mut rest = input;
    while let Some(start) = rest.find('`') {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let span_len = match after[1..].find('`') {
            Some(rel) => 1 + rel + 1,
            None => after.len(),
        };
        let span = &after[..span_len];
        saved.push(span.to_string());
        out.push(MASK_OPEN);
        out.push_str(&saved.len().to_string());
        out.push(MASK_CLOSE);
        rest = &after[span_len..];
    }
    out.push_str(rest);
    Masked { text: out, saved }
}

impl Masked {
    pub(crate) fn restore(&self, text: &str) -> String {
        let mut out = text.to_string();
        for (i, span) in self.saved.iter().enumerate().rev() {
            let token = format!("{MASK_OPEN}{}{MASK_CLOSE}", i + 1);
            out = out.replace(&token, span);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_runs_the_dictionary() {
        assert_eq!(
            run_pipeline("hello world", &PostCtx::default()),
            "hello world"
        );
        let ctx = PostCtx {
            dictionary: vec![("ChatGPT".into(), "ChatGPT".into())],
            ..PostCtx::default()
        };
        assert_eq!(run_pipeline("ask chat GPT", &ctx), "ask ChatGPT");
    }

    #[test]
    fn pipeline_t10_targets_and_end_to_end() {
        let ctx = crate::settings::Settings::default().post_ctx();
        let cases: &[(&str, &str)] = &[
            (
                "Four point eight and another  deep sick flush model and and another is Pokemon",
                "4.8 and another DeepSeek Flash model and another is Puku",
            ),
            (
                "I um do research I do prompt .",
                "I do research I do prompt.",
            ),
            (
                "it has 8   gb and core i five processor without invidia gpu or cori5",
                "it has 8 GB and Core i5 processor without NVIDIA GPU or Core i5",
            ),
            (
                "build a tower app with rust and web view two",
                "build a Tauri app with Rust and WebView2",
            ),
            (
                "use cloud code with opus five point five new line run pee npm install",
                "use Claude Code with Opus 5.5\nRun pnpm install",
            ),
            (
                "check `deep sick flush` and the question mark operator full stop",
                "check `deep sick flush` and the question mark operator.",
            ),
            (
                "use post graceql with cilero and x lint",
                "use PostgreSQL with Silero and ESLint",
            ),
            (
                "connect 11 laps and open next js on local host",
                "connect ElevenLabs and open Next.js on localhost",
            ),
        ];
        for (input, want) in cases {
            assert_eq!(run_pipeline(input, &ctx), *want, "input: {input:?}");
        }
    }

    #[test]
    fn pipeline_500_words_is_fast() {
        let ctx = crate::settings::Settings::default().post_ctx();
        let sample =
            "Four point eight and another deep sick flush model and and another is Pokemon. \
            I um do research on post graceql and web view two with 8 gb ram and core i five gpu. ";
        let text = sample.repeat(20);
        let words = text.split_whitespace().count();
        assert!(words >= 500, "expected >= 500 words, got {words}");

        let start = std::time::Instant::now();
        let out = run_pipeline(&text, &ctx);
        let elapsed = start.elapsed();
        println!("run_pipeline on {words} words: {elapsed:?}");
        assert!(out.contains("DeepSeek Flash"));
        assert!(out.contains("Puku"));
        assert!(out.contains("Core i5"));
        assert!(out.contains("8 GB"));
        #[cfg(not(debug_assertions))]
        assert!(elapsed.as_micros() < 2_000, "release took {elapsed:?}");
        #[cfg(debug_assertions)]
        assert!(elapsed.as_millis() < 50, "debug took {elapsed:?}");
    }
}
