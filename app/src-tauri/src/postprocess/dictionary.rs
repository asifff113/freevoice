//! User dictionary replacements ("cloud code" → "Claude Code", "chat GPT" → "ChatGPT") (T10).
//!
//! Matching is whole words, case-insensitive, and ignores the spaces between words, so one entry
//! `from = "ChatGPT"` also fixes "chat GPT", "Chat G P T" and "chatgpt". That is how a "My words"
//! term works: it is the entry (term → term). The longest match wins. Punctuation before the first
//! and after the last matched word is kept ("chat GPT," → "ChatGPT,"). A word with punctuation
//! inside a match ends it ("chat. GPT" is two sentences, not "ChatGPT"). Text inside backticks
//! (`` `...` ``) is never touched.

use std::collections::{HashMap, HashSet};

use super::{is_wrap, mask_backticks, tokenize, ContextRule, Tok};

/// Longest run of words one entry may match: an entry's own word count plus this, so spelled-out
/// letters ("G P T") still fit.
const EXTRA_WORDS: usize = 3;

/// A compiled entry: `key` is `from` lowercased with spaces removed.
#[derive(Debug, Clone, PartialEq)]
struct Rule {
    key: String,
    to: String,
    max_words: usize,
    /// The first word of a `from` with several words, lowercased.
    opener: Option<String>,
}

/// Pre-indexed rule set for O(1) exact and prefix lookup per token.
struct Compiled {
    rules: Vec<Rule>,
    /// Maps normalized key -> index of the first rule with that key (earlier rules win).
    exact: HashMap<String, usize>,
    /// All proper prefixes of all rule keys (used to continue searching for a longer match).
    prefixes: HashSet<String>,
    max_words: usize,
}

pub(crate) fn key_of(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_lowercase()
}

fn compile_iter<'a>(dict: impl Iterator<Item = (&'a str, &'a str)>) -> Compiled {
    let mut rules = Vec::new();
    let mut exact = HashMap::new();
    let mut prefixes = HashSet::new();
    let mut max_words = 0usize;

    for (from, to) in dict {
        let key = key_of(from);
        let to_trimmed = to.trim();
        if key.is_empty() || to_trimmed.is_empty() {
            continue;
        }
        let mw = from.split_whitespace().count() + EXTRA_WORDS;
        max_words = max_words.max(mw);
        let idx = rules.len();
        rules.push(Rule {
            key: key.clone(),
            to: to_trimmed.to_string(),
            max_words: mw,
            opener: from
                .split_whitespace()
                .nth(1)
                .and(from.split_whitespace().next())
                .map(str::to_lowercase),
        });
        exact.entry(key.clone()).or_insert(idx);
        for (byte_idx, ch) in key.char_indices() {
            let next_end = byte_idx + ch.len_utf8();
            if next_end < key.len() {
                prefixes.insert(key[..next_end].to_string());
            }
        }
    }

    Compiled {
        rules,
        exact,
        prefixes,
        max_words,
    }
}

fn compile(dict: &[(String, String)]) -> Compiled {
    compile_iter(dict.iter().map(|(f, t)| (f.as_str(), t.as_str())))
}

/// The rule matching words `toks[i..i + n]` with the largest `n`, as (rule, n).
fn best_match<'r>(toks: &[Tok], i: usize, compiled: &'r Compiled) -> Option<(&'r Rule, usize)> {
    let mut best: Option<(&Rule, usize)> = None;
    let mut joined = String::new();
    let max_n = compiled.max_words.min(toks.len() - i);
    for n in 1..=max_n {
        let t = &toks[i + n - 1];
        // inner words must not carry punctuation: it would be lost or mean a sentence break
        if t.core.is_empty() || (n > 1 && !t.lead.is_empty()) {
            break;
        }
        joined.push_str(&t.core.to_lowercase());
        if let Some(&idx) = compiled.exact.get(&joined) {
            let r = &compiled.rules[idx];
            if n <= r.max_words {
                best = Some((r, n));
            }
        }
        if !t.trail.is_empty() || !compiled.prefixes.contains(&joined) {
            break;
        }
    }
    best
}

fn apply_compiled(text: &str, compiled: &Compiled) -> String {
    if compiled.rules.is_empty() {
        return text.to_string();
    }
    let (lead_ws, toks) = tokenize(text);
    let mut out = String::with_capacity(text.len() + 16);
    out.push_str(lead_ws);
    let mut i = 0;
    while i < toks.len() {
        match best_match(&toks, i, compiled) {
            Some((rule, n)) => {
                let last = &toks[i + n - 1];
                out.push_str(toks[i].lead);
                out.push_str(&rule.to);
                out.push_str(last.trail);
                out.push_str(last.space);
                i += n;
            }
            None => {
                let t = &toks[i];
                out.push_str(t.lead);
                out.push_str(t.core);
                out.push_str(t.trail);
                out.push_str(t.space);
                i += 1;
            }
        }
    }
    out
}

/// Applies the dictionary to `text`. Text inside backticks and text with no match comes back
/// unchanged.
pub fn apply(text: &str, dict: &[(String, String)]) -> String {
    if dict.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let compiled = compile(dict);
    if compiled.rules.is_empty() {
        return text.to_string();
    }
    let masked = mask_backticks(text);
    let applied = apply_compiled(&masked.text, &compiled);
    masked.restore(&applied)
}

fn collect_words(text: &str, out: &mut HashSet<String>) {
    for raw in text.split_whitespace() {
        let trimmed = raw.trim_matches(is_wrap);
        if !trimmed.is_empty() {
            out.insert(trimmed.to_lowercase());
        }
    }
}

/// Applies context-gated rules to `text`. A rule is active if `require_nearby` is empty or any
/// word in `require_nearby` matches (case-insensitive whole word, stripping outer punctuation)
/// any word in `text` or `prev_text`. Text inside backticks is never touched and does not trigger
/// nearby checks.
pub fn apply_context(text: &str, rules: &[ContextRule], prev_text: Option<&str>) -> String {
    if rules.is_empty() || text.is_empty() {
        return text.to_string();
    }
    let masked = mask_backticks(text);
    let mut nearby = HashSet::new();
    collect_words(&masked.text, &mut nearby);
    if let Some(prev) = prev_text {
        let masked_prev = mask_backticks(prev);
        collect_words(&masked_prev.text, &mut nearby);
    }
    let active = compile_iter(
        rules
            .iter()
            .filter(|r| {
                r.require_nearby.is_empty()
                    || r.require_nearby
                        .iter()
                        .any(|w| nearby.contains(&w.trim().to_lowercase()))
            })
            .map(|r| (r.from.as_str(), r.to.as_str())),
    );
    if active.rules.is_empty() {
        return text.to_string();
    }
    let applied = apply_compiled(&masked.text, &active);
    masked.restore(&applied)
}

/// Byte offset in `text` where a tail starts that may be the beginning of a longer dictionary
/// match (" Chat" when "ChatGPT" is an entry and "GPT" may come next), or `text.len()` if none.
/// The tail includes the whitespace before it, so the held words keep their leading space.
/// Live typing can hold that tail back until the next words arrive, because typed text is never
/// taken back. Only the last few words are checked; a tail ending in punctuation, inside an open
/// backtick span, or shorter than three letters is never held.
pub fn open_tail(text: &str, dict: &[(String, String)]) -> usize {
    if text.bytes().filter(|&b| b == b'`').count() % 2 == 1 {
        return text.len();
    }
    let compiled = compile(dict);
    let (_, toks) = tokenize(text);
    if compiled.rules.is_empty() || toks.is_empty() || !toks[toks.len() - 1].trail.is_empty() {
        return text.len();
    }
    // byte offset of each token's start
    let mut starts = Vec::with_capacity(toks.len());
    let mut pos = text.len() - text.trim_start().len();
    for t in &toks {
        starts.push(pos);
        pos += t.lead.len() + t.core.len() + t.trail.len() + t.space.len();
    }
    let first = toks
        .len()
        .saturating_sub(compiled.max_words.saturating_sub(1));
    for i in first..toks.len() {
        let mut joined = String::new();
        let mut ok = true;
        for (k, t) in toks[i..].iter().enumerate() {
            if t.core.is_empty()
                || (k > 0 && !t.lead.is_empty())
                || (k + 1 < toks.len() - i && !t.trail.is_empty())
            {
                ok = false;
                break;
            }
            joined.push_str(&t.core.to_lowercase());
        }
        let n = toks.len() - i;
        // short words ("a", "as") start many terms; holding them back would only slow typing,
        // unless the word is itself the first word of an entry ("g" of "g file")
        let opens = || {
            n == 1
                && compiled
                    .rules
                    .iter()
                    .any(|r| r.opener.as_deref() == Some(joined.as_str()))
        };
        if ok
            && (joined.chars().count() >= 3 || opens())
            && compiled.rules.iter().any(|r| {
                r.key.len() > joined.len() && r.key.starts_with(&joined) && n < r.max_words
            })
        {
            return text[..starts[i]].trim_end().len();
        }
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dict(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    fn rule(from: &str, to: &str, nearby: &[&str]) -> ContextRule {
        ContextRule {
            from: from.to_string(),
            to: to.to_string(),
            require_nearby: nearby.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn apply_table() {
        let d = dict(&[
            ("ChatGPT", "ChatGPT"),
            ("Astra", "Astra"),
            ("cloud code", "Claude Code"),
            ("pee npm", "pnpm"),
            ("p npm", "pnpm"),
            ("open ai", "OpenAI"),
            ("next js", "Next.js"),
            ("estra", "Astra"),
        ]);
        let cases: &[(&str, &str)] = &[
            // the user's report
            (
                "Chat GPT Astra chat GPT Astra Chat GPT Estra",
                "ChatGPT Astra ChatGPT Astra ChatGPT Astra",
            ),
            ("chatgpt astra", "ChatGPT Astra"),
            ("CHATGPT", "ChatGPT"),
            ("Chat G P T", "ChatGPT"),
            ("chat g p t.", "ChatGPT."),
            // punctuation around a match is kept
            ("Ask chat GPT, then Astra.", "Ask ChatGPT, then Astra."),
            ("(chat GPT)", "(ChatGPT)"),
            ("\"Astra\"", "\"Astra\""),
            // punctuation inside a match stops it
            ("I said chat. GPT is next.", "I said chat. GPT is next."),
            ("chat, GPT", "chat, GPT"),
            // whole words only
            ("Astrachan and chatter", "Astrachan and chatter"),
            ("disaster", "disaster"),
            ("chat GPTs", "chat GPTs"),
            // phrases, longest first
            ("use cloud code now", "use Claude Code now"),
            ("Cloud Code.", "Claude Code."),
            ("cloud", "cloud"),
            ("run pee npm install", "run pnpm install"),
            ("run p npm install", "run pnpm install"),
            ("open AI and openai", "OpenAI and OpenAI"),
            ("a next js app", "a Next.js app"),
            // spacing and line breaks are kept
            ("  chat GPT\nAstra  ", "  ChatGPT\nAstra  "),
            ("", ""),
            ("   ", "   "),
            ("no match here", "no match here"),
            // backtick protection
            (
                "run `cloud code` in cloud code",
                "run `cloud code` in Claude Code",
            ),
            ("use `pee npm` here", "use `pee npm` here"),
        ];
        for (input, want) in cases {
            assert_eq!(apply(input, &d), *want, "input: {input:?}");
        }
    }

    #[test]
    fn apply_context_table() {
        let rules = vec![
            rule("cloud", "Claude", &["opus", "sonnet", "model", "ai"]),
            rule("cloud code", "Claude Code", &[]),
            rule("pokemon", "Puku", &["model", "ai", "ide"]),
            rule("tower", "Tauri", &["rust", "app", "webview2"]),
            rule("byte", "Vite", &["react", "build", "frontend"]),
            rule("jason", "JSON", &["api", "file", "config"]),
        ];
        let cases: &[(&str, Option<&str>, &str)] = &[
            // gated rule stays inactive without nearby word
            ("the cloud in the sky", None, "the cloud in the sky"),
            // gated rule activates with nearby word in text
            (
                "cloud is my favorite AI model",
                None,
                "Claude is my favorite AI model",
            ),
            // punctuation around nearby word is stripped
            ("Pokemon, model.", None, "Puku, model."),
            // nearby word comes from prev_text
            ("pokemon is fast", Some("Compare the AI"), "Puku is fast"),
            ("tower works well", Some("Our Rust app"), "Tauri works well"),
            ("tower is tall", Some("Look at that"), "tower is tall"),
            ("byte dev server", Some("In React,"), "Vite dev server"),
            ("jason is here", Some("parse the API"), "JSON is here"),
            ("jason is here", None, "jason is here"),
            // unconditional rule always fires and beats shorter rule
            (
                "open cloud code in the sky",
                None,
                "open Claude Code in the sky",
            ),
            // backticks are protected
            ("check `cloud` model", None, "check `cloud` model"),
            ("try `pokemon` model", None, "try `pokemon` model"),
        ];
        for (input, prev, want) in cases {
            assert_eq!(
                apply_context(input, &rules, *prev),
                *want,
                "input: {input:?}, prev: {prev:?}"
            );
        }
    }

    #[test]
    fn empty_dictionary_is_passthrough() {
        assert_eq!(apply("chat GPT", &[]), "chat GPT");
        // empty `from` or `to` entries are ignored
        let d = dict(&[("", "x"), ("chat", " ")]);
        assert_eq!(apply("chat GPT", &d), "chat GPT");
    }

    #[test]
    fn open_tail_table() {
        let d = dict(&[
            ("ChatGPT", "ChatGPT"),
            ("cloud code", "Claude Code"),
            ("Astra", "Astra"),
            ("g file", "zip file"),
        ]);
        // (text, held tail)
        let cases: &[(&str, &str)] = &[
            ("Ask Chat", " Chat"),
            ("Ask chat G", " chat G"),
            ("Ask Chat GPT", ""),
            ("Ask Chat.", ""),
            ("Ask about", ""),
            ("use cloud", " cloud"),
            ("use cloud code", ""),
            ("Chat ", "Chat "),
            ("I was as", ""),
            ("I said g", " g"),
            ("I said G", " G"),
            ("I said g.", ""),
            ("I said g file", ""),
            ("run `Chat", ""),
            ("", ""),
        ];
        for (text, held) in cases {
            let at = open_tail(text, &d);
            assert_eq!(&text[at..], *held, "text: {text:?}");
        }
        assert_eq!(open_tail("Ask Chat", &[]), "Ask Chat".len());
    }

    #[test]
    fn fast_enough() {
        let mut d = dict(&[
            ("ChatGPT", "ChatGPT"),
            ("cloud code", "Claude Code"),
            ("open ai", "OpenAI"),
        ]);
        // a realistic list size: 100 more entries
        d.extend((0..100).map(|i| (format!("term{i} word"), format!("Term{i}"))));
        let text = "please ask chat GPT about the cloud code plan and open ai models ".repeat(42);
        let t = std::time::Instant::now();
        let out = apply(&text, &d);
        println!(
            "dictionary on {} words: {:?}",
            text.split_whitespace().count(),
            t.elapsed()
        );
        assert!(out.contains("ChatGPT"));
        // generous for debug builds; the release target is < 2 ms for the whole pipeline
        assert!(t.elapsed().as_millis() < 50, "{:?}", t.elapsed());
    }
}
