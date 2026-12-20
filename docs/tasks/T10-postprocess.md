# T10: Post-processing v2: Vibe-Coding Pack, Phonetic Matcher, Commands & Formatting

**Depends on:** T03. **Assigned Builder Model:** **DeepSeek Flash** (in Puku AI) or **Gemini Helium**.
**Files:**
- `app/src-tauri/src/postprocess/mod.rs`
- `app/src-tauri/src/postprocess/defaults.rs` (new)
- `app/src-tauri/src/postprocess/dictionary.rs`
- `app/src-tauri/src/postprocess/phonetic.rs` (new)
- `app/src-tauri/src/postprocess/commands.rs`
- `app/src-tauri/src/postprocess/format.rs`
- `app/src-tauri/src/settings.rs`
- `app/src/api.ts`
- `app/src/windows/Settings.tsx`

*(Do **not** modify `engine/sherpa.rs` or `dictation.rs` in this ticket.)*

## What Already Exists (Do Not Break)
- `engine/sherpa.rs` already implements dynamic Beam-2 hotword biasing.
- `postprocess/dictionary.rs` already implements `apply(text, dict)` (space-insensitive whole-word/phrase matching) and `open_tail(text, dict)` (live-typing tail hold-back). Keep all existing tests in `dictionary.rs` passing.
- `commands.rs` and `format.rs` are currently 1-line stubs.

## Goal
Make dictated output read like clean typed text and recognize AI/developer terms out of the box—even when spoken with vowel shifts or pauses. Specifically, an input like:
> `"Four point eight and another  deep sick flush model and and another is Pokemon"`

must deterministically transform in `< 1 ms` into:
> `"4.8 and another DeepSeek Flash model and another is Puku"`

and `"I um do research I do prompt ."` must become `"I do research I do prompt."`.

## Specification

### 1. Upgraded `PostCtx` Contract (`app/src-tauri/src/postprocess/mod.rs`)
Keep `#[derive(Debug, Clone, Default, PartialEq)]` on `PostCtx` so existing callers using `..Default::default()` continue to compile without changes:

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextRule {
    pub from: String,
    pub to: String,
    pub require_nearby: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PostCtx {
    pub dictionary: Vec<(String, String)>,
    pub context_rules: Vec<ContextRule>,
    /// Terms eligible for accent-tolerant phonetic matching and proper-noun case protection.
    pub vocabulary: Vec<String>,
    /// Already-typed text earlier in this dictation (for live chunks & cross-chunk context).
    pub prev_text: Option<String>,
    pub commands_on: bool,
    pub remove_fillers: bool,
    pub llm: Option<LlmConfig>,
}
```

Pipeline execution order in `run_pipeline(raw: &str, ctx: &PostCtx) -> String`:
1. `dictionary::apply(text, &ctx.dictionary)`
2. `dictionary::apply_context(text, &ctx.context_rules, ctx.prev_text.as_deref())`
3. `phonetic::apply(text, &ctx.vocabulary)`
4. If `ctx.commands_on`: `commands::apply(text)`
5. `format::apply(text, ctx)`

Total runtime for 500 words with 120+ terms must stay `< 2 ms` in release builds.

### 2. Built-in Vibe-Coding & AI Pack (`app/src-tauri/src/postprocess/defaults.rs` + `settings.rs`)
- Add `pub default_pack_on: bool` to `Settings` in `settings.rs` (default: `true`), `app/src/api.ts`, and a checkbox `"Built-in AI & developer vocabulary"` under **My words** in `app/src/windows/Settings.tsx`.
- In `defaults.rs`, define:
  - `pub fn vocabulary() -> &'static [&'static str]`: ~100–120 essential AI & developer terms:
    - **AI / Agents:** `Anthropic`, `Antigravity`, `Astra`, `ChatGPT`, `Claude`, `Claude Code`, `Copilot`, `Cursor`, `DeepSeek`, `DeepSeek Flash`, `ElevenLabs`, `Gemini`, `Groq`, `Haiku`, `Hugging Face`, `Llama`, `MCP`, `Nemotron`, `Ollama`, `OpenAI`, `OpenRouter`, `Opus`, `Parakeet`, `Puku`, `Puku AI`, `Qwen`, `Scribe`, `Silero`, `Sonnet`, `Whisper`
    - **Dev / Stack & Hardware:** `.env`, `API`, `async`, `await`, `Bash`, `Cargo`, `Clippy`, `Cloudflare`, `Core i3`, `Core i5`, `Core i7`, `Core i9`, `CPU`, `CSS`, `CSV`, `CUDA`, `DirectML`, `Docker`, `ESLint`, `FastAPI`, `GB`, `GHz`, `GitHub`, `GitHub Actions`, `GPU`, `GraphQL`, `gRPC`, `HTML`, `HTTP`, `HTTPS`, `iGPU`, `JavaScript`, `JSON`, `JWT`, `Kubernetes`, `Linux`, `localhost`, `Markdown`, `MB`, `MHz`, `MSVC`, `Next.js`, `Node.js`, `npm`, `NSIS`, `NVIDIA`, `NVMe`, `OAuth`, `ONNX`, `pnpm`, `Postgres`, `PostgreSQL`, `PowerShell`, `Prisma`, `PyTorch`, `Python`, `RAM`, `React`, `Redis`, `regex`, `REST`, `RTX`, `Rust`, `rustup`, `Ryzen`, `serde`, `sherpa-onnx`, `SQL`, `SQLite`, `SSD`, `Supabase`, `Tailwind`, `Tauri`, `TB`, `Tokio`, `TOML`, `TypeScript`, `URL`, `uv`, `VAD`, `Vercel`, `Vite`, `VRAM`, `VS Code`, `WASAPI`, `WebAssembly`, `WebSocket`, `WebView2`, `Win32`, `Windows`, `x64`, `x86`, `YAML`
  - `pub fn rules() -> Vec<ContextRule>`:
    - **Unconditional sound-alikes (`require_nearby` empty):**
      `"deep sick" → "DeepSeek"`, `"deep sick flush" → "DeepSeek Flash"`, `"deep seek flush" → "DeepSeek Flash"`, `"dipsy" → "DeepSeek"`, `"drip seek" → "DeepSeek"`, `"pucu" → "Puku"`, `"opa's" → "Opus"`, `"opas" → "Opus"`, `"cloud code" → "Claude Code"`, `"11 laps" → "ElevenLabs"`, `"eleven labs" → "ElevenLabs"`, `"wave view 2" → "WebView2"`, `"wave view two" → "WebView2"`, `"web view two" → "WebView2"`, `"post graceql" → "PostgreSQL"`, `"post grace ql" → "PostgreSQL"`, `"cilero" → "Silero"`, `"sharper onnx" → "sherpa-onnx"`, `"sherpa onnx" → "sherpa-onnx"`, `"x lint" → "ESLint"`, `"thalwin" → "Tailwind"`, `"type skipped" → "TypeScript"`, `"dot env" → ".env"`, `"pee npm" → "pnpm"`, `"p npm" → "pnpm"`, `"next js" → "Next.js"`, `"get hub" → "GitHub"`, `"local host" → "localhost"`, `"in vidia" → "NVIDIA"`, `"invidia" → "NVIDIA"`, `"en vidia" → "NVIDIA"`, `"n vidia" → "NVIDIA"`, `"core i three" → "Core i3"`, `"core i 3" → "Core i3"`, `"cori 3" → "Core i3"`, `"cori3" → "Core i3"`, `"core i five" → "Core i5"`, `"core i 5" → "Core i5"`, `"cori 5" → "Core i5"`, `"cori5" → "Core i5"`, `"cori five" → "Core i5"`, `"core i seven" → "Core i7"`, `"core i 7" → "Core i7"`, `"cori 7" → "Core i7"`, `"cori7" → "Core i7"`, `"core i nine" → "Core i9"`, `"core i 9" → "Core i9"`, `"cori 9" → "Core i9"`, `"cori9" → "Core i9"`, `"g p u" → "GPU"`, `"c p u" → "CPU"`, `"v ram" → "VRAM"`
    - **Context-gated rules (`require_nearby` non-empty):**
      - `"pokemon" → "Puku"` near `["model", "models", "ai", "ide", "opus", "deepseek", "claude", "gemini", "agent", "code", "flash"]`
      - `"deep secret" → "DeepSeek"` near `["model", "models", "ai", "gemini", "chatgpt", "claude", "opus", "answer", "answers"]`
      - `"cloud" → "Claude"` and `"clawed" → "Claude"` near `["opus", "sonnet", "haiku", "code", "ai", "model", "models", "prompt", "agent", "anthropic", "chatgpt", "gemini", "deepseek", "limit"]`
      - `"tower" → "Tauri"` and `"towery" → "Tauri"` near `["app", "rust", "backend", "webview", "webview2", "window", "vite", "cargo", "installer"]`
      - `"byte" → "Vite"` near `["react", "vue", "svelte", "build", "bundle", "frontend", "dev", "typescript"]`
      - `"jason" → "JSON"` near `["file", "api", "parse", "schema", "object", "data", "config", "settings", "format"]`
- In `Settings::hotwords()` and `Settings::post_ctx()`:
  - Put user `dictionary` and user `vocabulary` **first** (so user rules override defaults), then append `defaults::vocabulary()` and `defaults::rules()` when `self.default_pack_on` is `true` (deduplicating case-insensitively).
  - Include user `dictionary` entries that have non-empty `require_nearby` in `PostCtx.context_rules`.

### 3. Context Rules in `dictionary.rs`
- Add `pub fn apply_context(text: &str, rules: &[ContextRule], prev_text: Option<&str>) -> String`:
  - A rule is active if `require_nearby` is empty OR any word in `require_nearby` matches (case-insensitive whole word, stripping outer punctuation) any word in `text` or `prev_text`.
  - Active rules are applied using the existing `apply()` longest-match whole-word logic.
- Do not touch text inside backticks (`` `...` ``).

### 4. Accent-Tolerant Phonetic Matcher (`app/src-tauri/src/postprocess/phonetic.rs`)
Solves non-US vowel shifts (`seek ↔ sick`, `flash ↔ flush`, `Silero ↔ Cilero`, `PostgreSQL ↔ Post GraceQL`) automatically for any multi-syllable vocabulary term:
- `pub fn phonetic_key(s: &str) -> String`:
  1. Lowercase; normalize standalone number words `"zero".."twelve"` to `"0".."12"`.
  2. Across characters (ignoring spaces, hyphens, dots, apostrophes):
     - `ph` → `'f'`, `sh` → `'S'`, `ch` → `'C'`, `th` → `'T'`, `ck` / `q` → `'k'`
     - `c` before `e, i, y` → `'s'`; other `c` → `'k'`
     - Keep digits `'0'..='9'`; drop vowels (`a, e, i, o, u, y`) and non-initial `h` / `w`; collapse adjacent duplicate skeleton characters (`ss` → `s`, `ll` → `l`, `tt` → `t`).
- `pub fn apply(text: &str, vocabulary: &[String]) -> String`:
  - Only compile vocabulary entries whose `phonetic_key` length is **`>= 5` characters** (strict guard so short common English words are never false-matched).
  - Over tokenized word spans `1..=(term_words + 2)` (respecting backtick protection and stopping at internal sentence punctuation just like `dictionary.rs`), if a span's `phonetic_key` **exactly equals** a compiled vocabulary entry's `phonetic_key` AND their leading sound class matches, replace the span with the vocabulary entry while preserving outer punctuation and whitespace.

### 5. Spoken Commands (`app/src-tauri/src/postprocess/commands.rs`)
- Protect text inside backticks (`` `...` ``).
- Replace spoken command phrases (case-insensitive):
  - `"new line"` → `"\n"`, `"new paragraph"` → `"\n\n"`, `"bullet point"` → `"\n- "`
  - `"full stop"` → `"."`
  - `"question mark"` → `"?"`, `"exclamation mark"` / `"exclamation point"` → `"!"`
  - `"open quote"` → `"\""`, `"close quote"` → `"\""`
  - `"open parenthesis"` / `"open bracket"` → `"("`, `"close parenthesis"` / `"close bracket"` → `")"`
  - `"backtick"` → `` "`" ``
- **Literal-prose guard:** Do **not** trigger a punctuation command when immediately preceded by `"a"`, `"an"`, `"the"`, `"every"`, `"any"` or immediately followed by `"operator"`, `"character"`, `"key"`, `"symbol"`, `"mark"`, `"in"`, `"is"` (e.g., `"the question mark operator"` and `"use a backtick character"` must remain literal words). Only replace `"comma"`, `"colon"`, or `"period"` when isolated by surrounding pause punctuation or at the very end of the text, never inside phrases like `"the comma in this list"` or `"time period"`.

### 6. Smart Formatting (`app/src-tauri/src/postprocess/format.rs`)
- **Backtick protection:** Never modify substrings inside `` `...` ``.
- **Chunk leading-space preservation:** If `raw` begins with `' '` (a live mid-sentence chunk such as `" chat GPT is"`), preserve that single leading `' '` unless the output starts with closing punctuation (`.`, `,`, `?`, `!`, `:`, `;`) or `\n`.
- **Filler removal (`ctx.remove_fillers`):** Remove standalone whole-word fillers `um`, `uh`, `erm`, `er`, `ah`, `hmm` (case-insensitive) and any redundant adjacent comma (`"I, um, do"` → `"I do"`, `"So, uh, yes"` → `"So, yes"`).
- **Doubled-word & stutter collapse:** Collapse immediate case-insensitive word repeats (`"and and"` → `"and"`, `"is is"` → `"is"`, `"the the"` → `"the"`, `"I I"` → `"I"`, excluding `"had had"` and `"that that"`), plus immediate 2-word stutters (`"it is it is"` → `"it is"`).
- **Spoken decimals & versions:** Convert `<num> point <num>` → `<d1>.<d2>` (`"Four point eight"` → `"4.8"`, `"Opus five point five"` → `"Opus 5.5"`, `"zero point one"` → `"0.1"`, `"three point twelve"` → `"3.12"`) when both sides are digits or number words (`zero`/`oh` through `ninety nine`). Never touch `"make a point"` or `"good point"`.
- **Spoken numbers + hardware/time units:** Convert `<num> <unit>` → `<digits> <UNIT>` when `<num>` is digits or a number word (`zero` through `ninety nine`) and `<unit>` matches case-insensitively: `"gb"` / `"gigabyte"` / `"gigabytes"` → `"GB"`, `"mb"` / `"megabyte"` / `"megabytes"` → `"MB"`, `"tb"` / `"terabyte"` / `"terabytes"` → `"TB"`, `"ghz"` / `"gigahertz"` → `"GHz"`, `"mhz"` / `"megahertz"` → `"MHz"`, `"ms"` / `"millisecond"` / `"milliseconds"` → `"ms"` (e.g., `"8   gb"` → `"8 GB"`, `"sixteen gigabytes"` → `"16 GB"`, `"250 milliseconds"` → `"250 ms"`).
- **Whitespace & punctuation tidy:**
  - Collapse multiple horizontal spaces (`"   "` → `" "`) while preserving `\n` and `\n\n`.
  - Remove space before `.,?!:;` (`"I do prompt ."` → `"I do prompt."`).
  - Remove space immediately inside `(` / `)` (`"( hello )"` → `"(hello)"`).
- **Capitalization & `ctx.prev_text` false-capital fix:**
  - Standalone `"i"` and contractions `"i'm"`, `"i've"`, `"i'll"`, `"i'd"` → `"I"`, `"I'm"`, `"I've"`, `"I'll"`, `"I'd"`.
  - Capitalize the first word after `.`, `?`, `!`, or `\n` (unless that word starts intentionally lowercase/symbol in `ctx.vocabulary`, e.g., `pnpm`, `.env`, `sherpa-onnx`, `async`).
  - When `ctx.prev_text` is `Some(prev)`: if `prev.trim_end()` is non-empty and does **not** end with `.`, `?`, `!`, `:`, or `\n`, and the chunk's first word is simple Titlecase (`"The"`, `"It"`, `"Your"` — Parakeet's decode-window artifact), lowercase its first letter **unless** it is `"I"`/`"I'*"` or matches a capitalized term in `ctx.vocabulary` or `ctx.dictionary` (`"Claude"`, `"Windows"`, `"Puku"`).

## Acceptance criteria
- [x] Table-driven unit tests (≥ 60 cases across `dictionary`, `phonetic`, `commands`, `format`, and full `run_pipeline`) all pass, including `"Four point eight and another  deep sick flush model and and another is Pokemon"` → `"4.8 and another DeepSeek Flash model and another is Puku"`, `"I um do research I do prompt ."` → `"I do research I do prompt."`, and `"it has 8   gb and core i five processor without invidia gpu or cori5"` → `"it has 8 GB and Core i5 processor without NVIDIA GPU or Core i5"`
- [x] Live chunk spacing test (`" chat GPT is"` → `" ChatGPT is"`) and mid-sentence `prev_text` false-capital tests (`prev = "something"`, raw = `" The currently"` → `" the currently"`) pass
- [x] Full `run_pipeline` benchmark test runs 500+ words with default pack enabled in `< 2 ms` (release) / `< 50 ms` (debug)
- [x] `default_pack_on` setting defaults to `true`, round-trips in `settings.rs` / `Settings.tsx`, and feeds `Settings::hotwords()`
- [x] `cargo fmt --check`, `cargo clippy -- -D warnings` (zero warnings), `cargo test --lib postprocess` + `cargo test --lib settings`, and `pnpm lint` all pass

## Questions

## Done notes

### 2026-12-19 (Phase 1 — already in repo): basic `dictionary.rs` + engine hotwords ("My words")
- Built `engine/sherpa.rs` Beam-2 per-stream hotwords + `bpe.vocab` generation, `postprocess/dictionary.rs` (`apply` + `open_tail`), and `Settings.vocabulary`. Bench term accuracy rose from 65.8% → 78.1% with 60 terms before phonetic matching, context rules, spoken commands, or formatting.

### 2026-12-20 (Phase 2 — this session): full post-processing pipeline (v0.1.2)
- **What was built:**
  - `postprocess/defaults.rs`: built-in Vibe-Coding & AI Pack — 116 vocabulary terms (AI/agents, dev/stack, hardware) plus unconditional sound-alike rules (`deep sick flush` → `DeepSeek Flash`, `post graceql` → `PostgreSQL`, `core i five` → `Core i5`, `invidia` → `NVIDIA`, `cori5` → `Core i5`, `g p u` → `GPU`, ...) and context-gated homophones (`pokemon` → `Puku` near AI words, `cloud` → `Claude` near `code`/`model`, `tower` → `Tauri` near `app`/`rust`, ...).
  - `postprocess/dictionary.rs`: added `ContextRule` (`apply_context(text, rules, prev_text)`) reusing the longest-match whole-word engine, plus backtick protection for `apply`/`apply_context`; still exposes `open_tail` for live typing.
  - `postprocess/phonetic.rs`: vowel-invariant consonant-skeleton matcher (`phonetic_key`, `apply`) with 5-char minimum skeleton, leading-sound class check, backtick protection, and the `ng` word-final vs medial rule (`Hugging Face` → `hgngfs`).
  - `postprocess/commands.rs`: spoken commands (`new line`, `new paragraph`, `bullet point`, `full stop`, `question mark`, `exclamation mark/point`, `open/close quote`, `open/close parenthesis/bracket`, `backtick`, and isolated `comma`/`colon`/`period`) with literal-prose guards (`the question mark operator`, `a backtick character`, `time period`).
  - `postprocess/format.rs`: filler removal, doubled-word + 2-word stutter collapse (`had had` / `that that` preserved), spoken decimals (`four point eight` → `4.8`), spoken numbers + hardware/time units (`eight gb` → `8 GB`, `250 milliseconds` → `250 ms`), parentheses/spacing tidy, `I`/contractions casing, sentence-start capitalization with lowercase/symbol vocabulary protection (`.env`, `pnpm`, `sherpa-onnx`, `async`), and `prev_text`-aware false mid-sentence capital lowering.
  - `postprocess/mod.rs`: `PostCtx` extended with `context_rules`, `vocabulary`, `prev_text`; `run_pipeline` now runs dictionary → context rules → phonetic → commands → format; shared `Tok`/`tokenize`/`mask_backticks` helpers.
  - `settings.rs` / `api.ts` / `Settings.tsx`: `default_pack_on` (default `true`) round-trips and feeds `Settings::hotwords()` and `Settings::post_ctx()` (user entries shadow built-in rules); "Built-in AI & developer vocabulary" checkbox in Settings.
- **Files touched:** `app/src-tauri/src/postprocess/{mod.rs,defaults.rs,dictionary.rs,phonetic.rs,commands.rs,format.rs}`, `app/src-tauri/src/settings.rs`, `app/src/api.ts`, `app/src/windows/Settings.tsx`, `docs/tasks/T10-postprocess.md`.
- **Checks run:** `cargo fmt --check` (pass), `cargo clippy -- -D warnings` (pass, 0 warnings), `cargo test --lib` (70 passed, 0 failed, 6 ignored), `cargo test --lib postprocess` (19 passed), `cargo test --lib settings` (9 passed), `pnpm lint` (pass).
- **Not verified:** post-`T10` `bench/run.py` / `bench/report.py` re-run and the 95% term-accuracy target — the benchmark lab was not re-run in this session, so no new WER/term-accuracy numbers are claimed here.
- **Surprise / note:** `strip_tentative_period` in `dictation.rs` now takes `&[&str]` and returns `Vec<String>` (was `&str`); the earlier partial `T17` edits in `dictation.rs`/`ll_hook.rs`/`silero.rs` did not compile and were moved out of the working tree to a stash (`partial T17 WIP (out of T10 scope)`) so `T10` ships alone, per the one-ticket-at-a-time rule.
