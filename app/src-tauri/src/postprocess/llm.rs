//! Optional AI clean-up via Ollama or Claude. Implemented in T13.

use super::LlmConfig;

pub async fn clean(_text: &str, _cfg: &LlmConfig) -> anyhow::Result<String> {
    anyhow::bail!("AI clean-up is not implemented yet (T13)")
}
