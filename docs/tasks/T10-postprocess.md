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
- [ ] Bench term accuracy goes up after the dictionary (numbers in Done notes)
- [ ] < 2 ms for 500 words (simple benchmark test)

## Questions

## Done notes
