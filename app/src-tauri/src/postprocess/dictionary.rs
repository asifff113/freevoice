//! User dictionary replacements ("cloud code" → "Claude Code", "chat GPT" → "ChatGPT") (T10).
//!
//! Matching is whole words, case-insensitive, and ignores the spaces between words, so one entry
//! `from = "ChatGPT"` also fixes "chat GPT", "Chat G P T" and "chatgpt". That is how a "My words"
//! term works: it is the entry (term → term). The longest match wins. Punctuation before the first
//! and after the last matched word is kept ("chat GPT," → "ChatGPT,"). A word with punctuation
//! inside a match ends it ("chat. GPT" is two sentences, not "ChatGPT").

/// Longest run of words one entry may match: an entry's own word count plus this, so spelled-out
/// letters ("G P T") still fit.
const EXTRA_WORDS: usize = 3;

/// A compiled entry: `key` is `from` lowercased with spaces removed.
#[derive(Debug, Clone, PartialEq)]
struct Rule {
    key: String,
    to: String,
    max_words: usize,
}

fn key_of(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_lowercase()
}

fn compile(dict: &[(String, String)]) -> Vec<Rule> {
    dict.iter()
        .filter_map(|(from, to)| {
            let key = key_of(from);
            (!key.is_empty() && !to.trim().is_empty()).then(|| Rule {
                key,
                to: to.trim().to_string(),
                max_words: from.split_whitespace().count() + EXTRA_WORDS,
            })
        })
        .collect()
}

/// One word of the text: leading punctuation, core, trailing punctuation, and the whitespace that
/// followed it.
#[derive(Debug, Clone, Copy)]
struct Tok<'a> {
    lead: &'a str,
    core: &'a str,
    trail: &'a str,
    space: &'a str,
}

/// Characters that may wrap a word without being part of it.
fn is_wrap(c: char) -> bool {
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

fn tokenize(text: &str) -> (&str, Vec<Tok<'_>>) {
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

/// The rule matching words `toks[i..i + n]` with the largest `n`, as (rule, n).
fn best_match<'r>(toks: &[Tok], i: usize, rules: &'r [Rule]) -> Option<(&'r Rule, usize)> {
    let mut best: Option<(&Rule, usize)> = None;
    let mut joined = String::new();
    let limit = rules.iter().map(|r| r.max_words).max().unwrap_or(0);
    for n in 1..=limit.min(toks.len() - i) {
        let t = &toks[i + n - 1];
        // inner words must not carry punctuation: it would be lost or mean a sentence break
        if t.core.is_empty() || (n > 1 && !t.lead.is_empty()) {
            break;
        }
        joined.push_str(&t.core.to_lowercase());
        if let Some(r) = rules.iter().find(|r| r.key == joined && n <= r.max_words) {
            best = Some((r, n));
        }
        if !t.trail.is_empty() || !rules.iter().any(|r| r.key.starts_with(&joined)) {
            break;
        }
    }
    best
}

/// Applies the dictionary to `text`. Text with no match comes back unchanged.
pub fn apply(text: &str, dict: &[(String, String)]) -> String {
    let rules = compile(dict);
    if rules.is_empty() {
        return text.to_string();
    }
    let (lead_ws, toks) = tokenize(text);
    let mut out = String::with_capacity(text.len() + 16);
    out.push_str(lead_ws);
    let mut i = 0;
    while i < toks.len() {
        match best_match(&toks, i, &rules) {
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

/// Byte offset in `text` where a tail starts that may be the beginning of a longer dictionary
/// match (" Chat" when "ChatGPT" is an entry and "GPT" may come next), or `text.len()` if none.
/// The tail includes the whitespace before it, so the held words keep their leading space.
/// Live typing can hold that tail back until the next words arrive, because typed text is never
/// taken back. Only the last few words are checked; a tail ending in punctuation or shorter than
/// three letters is never held.
pub fn open_tail(text: &str, dict: &[(String, String)]) -> usize {
    let rules = compile(dict);
    let (_, toks) = tokenize(text);
    if rules.is_empty() || toks.is_empty() || !toks[toks.len() - 1].trail.is_empty() {
        return text.len();
    }
    // byte offset of each token's start
    let mut starts = Vec::with_capacity(toks.len());
    let mut pos = text.len() - text.trim_start().len();
    for t in &toks {
        starts.push(pos);
        pos += t.lead.len() + t.core.len() + t.trail.len() + t.space.len();
    }
    let limit = rules.iter().map(|r| r.max_words).max().unwrap_or(0);
    let first = toks.len().saturating_sub(limit.saturating_sub(1));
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
        // short words ("a", "as") start many terms; holding them back would only slow typing
        if ok
            && joined.chars().count() >= 3
            && rules.iter().any(|r| {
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
        ];
        for (input, want) in cases {
            assert_eq!(apply(input, &d), *want, "input: {input:?}");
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
