//! Built-in Vibe-Coding & AI Pack: ~120 essential AI/developer terms plus sound-alike and
//! context-gated rules. Enabled by `Settings.default_pack_on` (default: true).
//! User "My words", dictionary entries and vocabulary always come first, so they override
//! anything here.

use super::ContextRule;

fn rule(from: &str, to: &str, nearby: &[&str]) -> ContextRule {
    ContextRule {
        from: from.to_string(),
        to: to.to_string(),
        require_nearby: nearby.iter().map(|w| w.to_string()).collect(),
    }
}

/// AI / agent and developer vocabulary. Used as hotwords, proper-noun case protection, and as
/// phonetic-match candidates (multi-syllable terms only).
pub fn vocabulary() -> &'static [&'static str] {
    &[
        // AI / agents
        "Anthropic",
        "Antigravity",
        "Astra",
        "ChatGPT",
        "Claude",
        "Claude Code",
        "Copilot",
        "Cursor",
        "DeepSeek",
        "DeepSeek Flash",
        "ElevenLabs",
        "Gemini",
        "Groq",
        "Haiku",
        "Hugging Face",
        "Llama",
        "MCP",
        "Nemotron",
        "Ollama",
        "OpenAI",
        "OpenRouter",
        "Opus",
        "Parakeet",
        "Puku",
        "Puku AI",
        "Qwen",
        "Scribe",
        "Silero",
        "Sonnet",
        "Whisper",
        // Dev / stack
        ".env",
        "API",
        "async",
        "await",
        "Bash",
        "Cargo",
        "Clippy",
        "Cloudflare",
        "Core i3",
        "Core i5",
        "Core i7",
        "Core i9",
        "CPU",
        "CSS",
        "CSV",
        "CUDA",
        "DirectML",
        "Docker",
        "ESLint",
        "FastAPI",
        "GB",
        "GHz",
        "GitHub",
        "GitHub Actions",
        "GPU",
        "GraphQL",
        "gRPC",
        "HTML",
        "HTTP",
        "HTTPS",
        "iGPU",
        "JavaScript",
        "JSON",
        "JWT",
        "Kubernetes",
        "Linux",
        "localhost",
        "Markdown",
        "MB",
        "MHz",
        "MSVC",
        "Next.js",
        "Node.js",
        "npm",
        "NSIS",
        "NVIDIA",
        "NVMe",
        "OAuth",
        "ONNX",
        "pnpm",
        "Postgres",
        "PostgreSQL",
        "PowerShell",
        "Prisma",
        "PyTorch",
        "Python",
        "RAM",
        "React",
        "Redis",
        "regex",
        "REST",
        "RTX",
        "Rust",
        "rustup",
        "Ryzen",
        "serde",
        "sherpa-onnx",
        "SQL",
        "SQLite",
        "SSD",
        "Supabase",
        "Tailwind",
        "Tauri",
        "TB",
        "Tokio",
        "TOML",
        "TypeScript",
        "URL",
        "uv",
        "VAD",
        "Vercel",
        "Vite",
        "VRAM",
        "VS Code",
        "WASAPI",
        "WebAssembly",
        "WebSocket",
        "WebView2",
        "Win32",
        "Windows",
        "x64",
        "x86",
        "YAML",
    ]
}

/// Sound-alike replacements. Unconditional rules have an empty `require_nearby`; gated rules
/// only fire when one of their domain words appears in the text or earlier in the dictation.
pub fn rules() -> Vec<ContextRule> {
    let ai_context = [
        "model", "models", "ai", "ide", "opus", "deepseek", "claude", "gemini", "agent", "code",
        "flash",
    ];
    let deepseek_context = [
        "model", "models", "ai", "gemini", "chatgpt", "claude", "opus", "answer", "answers",
    ];
    let claude_context = [
        "opus",
        "sonnet",
        "haiku",
        "code",
        "ai",
        "model",
        "models",
        "prompt",
        "agent",
        "anthropic",
        "chatgpt",
        "gemini",
        "deepseek",
        "limit",
    ];
    let tauri_context = [
        "app",
        "rust",
        "backend",
        "webview",
        "webview2",
        "window",
        "vite",
        "cargo",
        "installer",
    ];
    let vite_context = [
        "react",
        "vue",
        "svelte",
        "build",
        "bundle",
        "frontend",
        "dev",
        "typescript",
    ];
    let json_context = [
        "file", "api", "parse", "schema", "object", "data", "config", "settings", "format",
    ];
    vec![
        // Unconditional sound-alikes.
        rule("deep sick", "DeepSeek", &[]),
        rule("deep sick flush", "DeepSeek Flash", &[]),
        rule("deep seek flush", "DeepSeek Flash", &[]),
        rule("dipsy", "DeepSeek", &[]),
        rule("drip seek", "DeepSeek", &[]),
        rule("pucu", "Puku", &[]),
        rule("opa's", "Opus", &[]),
        rule("opas", "Opus", &[]),
        rule("cloud code", "Claude Code", &[]),
        rule("11 laps", "ElevenLabs", &[]),
        rule("eleven labs", "ElevenLabs", &[]),
        rule("wave view 2", "WebView2", &[]),
        rule("wave view two", "WebView2", &[]),
        rule("web view two", "WebView2", &[]),
        rule("post graceql", "PostgreSQL", &[]),
        rule("post grace ql", "PostgreSQL", &[]),
        rule("cilero", "Silero", &[]),
        rule("sharper onnx", "sherpa-onnx", &[]),
        rule("sherpa onnx", "sherpa-onnx", &[]),
        rule("x lint", "ESLint", &[]),
        rule("thalwin", "Tailwind", &[]),
        rule("type skipped", "TypeScript", &[]),
        rule("dot env", ".env", &[]),
        rule("pee npm", "pnpm", &[]),
        rule("p npm", "pnpm", &[]),
        rule("next js", "Next.js", &[]),
        rule("get hub", "GitHub", &[]),
        rule("local host", "localhost", &[]),
        rule("in vidia", "NVIDIA", &[]),
        rule("invidia", "NVIDIA", &[]),
        rule("en vidia", "NVIDIA", &[]),
        rule("n vidia", "NVIDIA", &[]),
        rule("core i three", "Core i3", &[]),
        rule("core i 3", "Core i3", &[]),
        rule("cori 3", "Core i3", &[]),
        rule("cori3", "Core i3", &[]),
        rule("core i five", "Core i5", &[]),
        rule("core i 5", "Core i5", &[]),
        rule("cori 5", "Core i5", &[]),
        rule("cori5", "Core i5", &[]),
        rule("cori five", "Core i5", &[]),
        rule("core i seven", "Core i7", &[]),
        rule("core i 7", "Core i7", &[]),
        rule("cori 7", "Core i7", &[]),
        rule("cori7", "Core i7", &[]),
        rule("core i nine", "Core i9", &[]),
        rule("core i 9", "Core i9", &[]),
        rule("cori 9", "Core i9", &[]),
        rule("cori9", "Core i9", &[]),
        rule("g p u", "GPU", &[]),
        rule("c p u", "CPU", &[]),
        rule("v ram", "VRAM", &[]),
        // The owner's "zip" is heard as the letter "g" (T22).
        rule("g file", "zip file", &[]),
        rule("g files", "zip files", &[]),
        // Context-gated homophones.
        rule("pokemon", "Puku", &ai_context),
        rule("deep secret", "DeepSeek", &deepseek_context),
        rule("cloud", "Claude", &claude_context),
        rule("clawed", "Claude", &claude_context),
        rule("tower", "Tauri", &tauri_context),
        rule("towery", "Tauri", &tauri_context),
        rule("byte", "Vite", &vite_context),
        rule("jason", "JSON", &json_context),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vocabulary_is_deduplicated_and_large() {
        assert!(vocabulary().len() >= 100, "{}", vocabulary().len());
        let mut seen: Vec<String> = Vec::new();
        for term in vocabulary() {
            let lower = term.to_lowercase();
            assert!(!term.trim().is_empty());
            assert!(!seen.contains(&lower), "duplicate term {term}");
            seen.push(lower);
        }
    }

    #[test]
    fn rules_have_no_empty_fields() {
        for r in rules() {
            assert!(!r.from.trim().is_empty());
            assert!(!r.to.trim().is_empty());
            assert!(
                r.require_nearby.iter().all(|n| !n.trim().is_empty()),
                "{}",
                r.from
            );
        }
    }
}
