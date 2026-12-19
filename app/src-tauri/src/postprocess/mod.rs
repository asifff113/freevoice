//! Text clean-up after the engine. Contract: docs/ARCHITECTURE.md §5.
//! T10: the dictionary step is in; spoken commands and formatting are still to do. The LLM step is T13.

pub mod commands;
pub mod dictionary;
pub mod format;
pub mod llm;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostCtx {
    /// (from, to) replacements.
    pub dictionary: Vec<(String, String)>,
    pub commands_on: bool,
    pub remove_fillers: bool,
    pub llm: Option<LlmConfig>,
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

/// Settings for the optional AI clean-up step (T13). Stored in settings.json; API keys are NOT stored here.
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

/// Non-LLM steps (dictionary → commands → format). Must stay under 2 ms. Only the dictionary step
/// exists so far (T10).
pub fn run_pipeline(raw: &str, ctx: &PostCtx) -> String {
    dictionary::apply(raw, &ctx.dictionary)
}

/// Optional AI clean-up. Implemented in T13.
pub async fn run_llm(text: &str, cfg: &LlmConfig) -> anyhow::Result<String> {
    llm::clean(text, cfg).await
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
}
