//! Accent-tolerant vowel-invariant consonant-skeleton matcher (T10).
//!
//! Catches vowel shifts and homophones on multi-syllable vocabulary terms without needing a
//! manual rule for every spelling ("deep sick flush" → "DeepSeek Flash", "Post GraceQL" →
//! "PostgreSQL"). Only vocabulary terms whose skeleton length is at least `MIN_KEY_LEN` (5) are
//! eligible, and the span's leading sound class must match, so short common English words are
//! never false-matched. Text inside backticks (`` `...` ``) is never touched.

use std::collections::HashMap;

use super::{mask_backticks, tokenize, Tok};

/// Minimum consonant-skeleton length for a vocabulary term to participate in phonetic matching.
pub const MIN_KEY_LEN: usize = 5;

const MASK_OPEN: char = '\u{E000}';
const MASK_CLOSE: char = '\u{E001}';

fn number_word_to_digits(w: &str) -> Option<&'static str> {
    match w {
        "zero" => Some("0"),
        "one" => Some("1"),
        "two" => Some("2"),
        "three" => Some("3"),
        "four" => Some("4"),
        "five" => Some("5"),
        "six" => Some("6"),
        "seven" => Some("7"),
        "eight" => Some("8"),
        "nine" => Some("9"),
        "ten" => Some("10"),
        "eleven" => Some("11"),
        "twelve" => Some("12"),
        _ => None,
    }
}

/// Normalizes standalone number words (`"zero".."twelve"`) to digits and strips spaces, hyphens,
/// dots, and apostrophes into a lowercase character stream. A trailing space marks the end of
/// each word so the skeleton can tell word-final `"ng"` from a consonant inside a word.
fn push_normalized(s: &str, out: &mut String) {
    for part in s.split(|c: char| c.is_whitespace() || matches!(c, '-' | '.' | '\'' | '’')) {
        if part.is_empty() {
            continue;
        }
        let lower = part.to_lowercase();
        if let Some(d) = number_word_to_digits(&lower) {
            out.push_str(d);
        } else {
            out.push_str(&lower);
        }
        // A space after every word marks the word boundary.
        out.push(' ');
    }
}

fn flatten_normalized(s: &str, out: &mut String) {
    out.clear();
    push_normalized(s, out);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoundClass {
    Vowel,
    Digit(char),
    Cons(char),
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')
}

fn leading_sound_from_flat(flat: &str) -> Option<SoundClass> {
    let mut chars = flat.chars();
    let c = chars.next()?;
    let next = chars.next();
    if is_vowel(c) {
        return Some(SoundClass::Vowel);
    }
    if c.is_ascii_digit() {
        return Some(SoundClass::Digit(c));
    }
    let cons = match (c, next) {
        ('p', Some('h')) => 'f',
        ('s', Some('h')) => 'S',
        ('c', Some('h')) => 'C',
        ('t', Some('h')) => 'T',
        ('c', Some('k')) => 'k',
        ('q', _) => 'k',
        ('c', Some('e' | 'i' | 'y')) => 's',
        ('c', _) => 'k',
        _ => c,
    };
    Some(SoundClass::Cons(cons))
}

fn push_dedup(out: &mut String, ch: char) {
    if !out.ends_with(ch) {
        out.push(ch);
    }
}

fn skeleton_from_flat(flat: &str, out: &mut String) {
    out.clear();
    let chars: Vec<char> = flat.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        let is_initial = i == 0;
        match (c, next) {
            ('p', Some('h')) => {
                push_dedup(out, 'f');
                i += 2;
            }
            ('s', Some('h')) => {
                push_dedup(out, 'S');
                i += 2;
            }
            ('c', Some('h')) => {
                push_dedup(out, 'C');
                i += 2;
            }
            ('t', Some('h')) => {
                push_dedup(out, 'T');
                i += 2;
            }
            // "ng" is a nasal /ŋ/ at the end of a word ("hugging" -> "ng") and collapses to a
            // plain "g" in the middle of a word ("hung" -> "g").
            ('n', Some('g')) => {
                let after = chars.get(i + 2).copied();
                // Word-final "ng" keeps both letters; a medial "ng" is a plain "g".
                if after.is_none_or(|c| !c.is_alphanumeric()) {
                    push_dedup(out, 'n');
                    push_dedup(out, 'g');
                } else {
                    push_dedup(out, 'g');
                }
                i += 2;
            }
            ('c', Some('k')) => {
                push_dedup(out, 'k');
                i += 2;
            }
            ('q', _) => {
                push_dedup(out, 'k');
                i += 1;
            }
            ('c', Some('e' | 'i' | 'y')) => {
                push_dedup(out, 's');
                i += 1;
            }
            ('c', _) => {
                push_dedup(out, 'k');
                i += 1;
            }
            (d, _) if d.is_ascii_digit() => {
                push_dedup(out, d);
                i += 1;
            }
            (v, _) if is_vowel(v) => {
                i += 1;
            }
            ('h' | 'w', _) if !is_initial => {
                i += 1;
            }
            (ch, _) if ch.is_alphabetic() => {
                push_dedup(out, ch);
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
}

/// Computes the vowel-invariant consonant skeleton for `s`.
pub fn phonetic_key(s: &str) -> String {
    let mut flat = String::with_capacity(s.len());
    flatten_normalized(s, &mut flat);
    let mut key = String::with_capacity(flat.len());
    skeleton_from_flat(&flat, &mut key);
    key
}

struct Entry {
    term: String,
    lead: SoundClass,
    max_words: usize,
}

struct Compiled {
    entries: Vec<Entry>,
    by_key: HashMap<String, Vec<usize>>,
    max_span: usize,
}

fn compile(vocabulary: &[String]) -> Compiled {
    let mut entries = Vec::new();
    let mut by_key: HashMap<String, Vec<usize>> = HashMap::new();
    let mut max_span = 0usize;
    let mut flat = String::new();
    let mut key = String::new();

    for raw in vocabulary {
        let term = raw.trim();
        if term.is_empty() {
            continue;
        }
        flatten_normalized(term, &mut flat);
        skeleton_from_flat(&flat, &mut key);
        if key.chars().count() < MIN_KEY_LEN {
            continue;
        }
        let Some(lead) = leading_sound_from_flat(&flat) else {
            continue;
        };
        let max_words = term.split_whitespace().count() + 2;
        max_span = max_span.max(max_words);
        let idx = entries.len();
        entries.push(Entry {
            term: term.to_string(),
            lead,
            max_words,
        });
        by_key.entry(key.clone()).or_default().push(idx);
    }

    Compiled {
        entries,
        by_key,
        max_span,
    }
}

fn is_masked(s: &str) -> bool {
    s.contains(MASK_OPEN) || s.contains(MASK_CLOSE)
}

fn best_match<'c>(
    toks: &[Tok<'_>],
    i: usize,
    compiled: &'c Compiled,
    flat: &mut String,
    key: &mut String,
    tok_has_skel: &[bool],
) -> Option<(&'c Entry, usize)> {
    // Reject spans starting on a vowel-only word (empty skeleton) like "a" or "I".
    if !tok_has_skel[i] || is_masked(toks[i].core) {
        return None;
    }
    let mut best: Option<(&Entry, usize)> = None;
    let max_n = compiled.max_span.min(toks.len() - i);
    flat.clear();
    let mut lead_class: Option<SoundClass> = None;

    for n in 1..=max_n {
        let t = &toks[i + n - 1];
        if t.core.is_empty() || is_masked(t.core) || (n > 1 && !t.lead.is_empty()) {
            break;
        }
        // Append this token's normalized text into `flat`.
        push_normalized(t.core, flat);
        if n == 1 {
            lead_class = leading_sound_from_flat(flat);
        }
        // Only check spans whose final token contributes at least one skeleton character.
        if tok_has_skel[i + n - 1] {
            if let Some(lc) = lead_class {
                skeleton_from_flat(flat, key);
                if let Some(idxs) = compiled.by_key.get(key.as_str()) {
                    for &idx in idxs {
                        let e = &compiled.entries[idx];
                        if e.lead == lc && n <= e.max_words {
                            best = Some((e, n));
                            break;
                        }
                    }
                }
            }
        }
        if !t.trail.is_empty() {
            break;
        }
    }
    best
}

/// Applies phonetic matching for multi-syllable vocabulary terms (skeleton length >= 5).
/// Text inside backticks is never touched.
pub fn apply(text: &str, vocabulary: &[String]) -> String {
    if text.is_empty() || vocabulary.is_empty() {
        return text.to_string();
    }
    let compiled = compile(vocabulary);
    if compiled.entries.is_empty() {
        return text.to_string();
    }
    let masked = mask_backticks(text);
    let (lead_ws, toks) = tokenize(&masked.text);
    if toks.is_empty() {
        return text.to_string();
    }

    let mut flat = String::with_capacity(64);
    let mut key = String::with_capacity(32);
    let tok_has_skel: Vec<bool> = toks
        .iter()
        .map(|t| {
            if t.core.is_empty() || is_masked(t.core) {
                return false;
            }
            flatten_normalized(t.core, &mut flat);
            skeleton_from_flat(&flat, &mut key);
            !key.is_empty()
        })
        .collect();

    let mut out = String::with_capacity(masked.text.len() + 16);
    out.push_str(lead_ws);
    let mut i = 0;
    while i < toks.len() {
        match best_match(&toks, i, &compiled, &mut flat, &mut key, &tok_has_skel) {
            Some((entry, n)) => {
                let last = &toks[i + n - 1];
                out.push_str(toks[i].lead);
                out.push_str(&entry.term);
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
    masked.restore(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocab(terms: &[&str]) -> Vec<String> {
        terms.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn phonetic_key_table() {
        let cases: &[(&str, &str)] = &[
            ("DeepSeek Flash", "dpskflS"),
            ("deep sick flush", "dpskflS"),
            ("PostgreSQL", "pstgrskl"),
            ("Post GraceQL", "pstgrskl"),
            ("Silero", "slr"),
            ("Cilero", "slr"),
            ("Antigravity", "ntgrvt"),
            ("anti gravity", "ntgrvt"),
            ("TypeScript", "tpskrpt"),
            ("type script", "tpskrpt"),
            ("Kubernetes", "kbrnts"),
            ("Anthropic", "nTrpk"),
            ("Hugging Face", "hgngfs"),
            ("WebAssembly", "wbsmbl"),
            ("DirectML", "drktml"),
            ("JavaScript", "jvskrpt"),
            ("phish", "fS"),
            ("check", "Ck"),
            ("three", "3"),
            ("zero", "0"),
            ("twelve", "12"),
            ("WebView2", "wbv2"),
            ("DeepSeek", "dpsk"),
        ];
        for (input, want) in cases {
            assert_eq!(phonetic_key(input), *want, "input: {input:?}");
        }
    }

    #[test]
    fn apply_table() {
        let v = vocab(&[
            "DeepSeek Flash",
            "PostgreSQL",
            "Postgres",
            "Antigravity",
            "TypeScript",
            "Kubernetes",
            "Hugging Face",
            "DirectML",
            "JavaScript",
            "Anthropic",
            "WebAssembly",
            "HyperSearch",
            "Silero",   // key len 3 (< 5) -> skipped
            "DeepSeek", // key len 4 (< 5) -> skipped
            "Claude",   // key len 3 (< 5) -> skipped
            "Puku",     // key len 2 (< 5) -> skipped
            "OpenRouter",
        ]);
        let cases: &[(&str, &str)] = &[
            ("use deep sick flush model", "use DeepSeek Flash model"),
            ("connect to post graceql now", "connect to PostgreSQL now"),
            ("post grace ql database", "PostgreSQL database"),
            ("use post grass today", "use Postgres today"),
            ("open anti gravity ide", "open Antigravity ide"),
            ("write type script code", "write TypeScript code"),
            ("deploy to kuber netis.", "deploy to Kubernetes."),
            ("check (hugging face) hub", "check (Hugging Face) hub"),
            ("enable direct m l backend", "enable DirectML backend"),
            ("run java script tests", "run JavaScript tests"),
            ("use hiper serch engine", "use HyperSearch engine"),
            ("try web asembly soon", "try WebAssembly soon"),
            // The skeleton keeps 'th' ('T') distinct from plain 't', so a dropped 'h' is not
            // matched here: the built-in pack covers the common misspelling.
            ("antropic api", "antropic api"),
            // Leading sound class guard: "pen router" starts with 'p', not vowel like "OpenRouter"
            ("a pen router here", "a pen router here"),
            // Vowel-only boundary guard: do not swallow "a" before/after a match
            ("a kubernetes a", "a Kubernetes a"),
            // Short terms (skeleton < 5) are ignored by phonetic matcher
            ("cilero vad", "cilero vad"),
            ("deep sick", "deep sick"),
            // Sentence punctuation inside a span blocks merging
            ("deep. sick flush", "deep. sick flush"),
            // Backtick protection
            ("run `deep sick flush` here", "run `deep sick flush` here"),
            ("pass `post grace ql` to sql", "pass `post grace ql` to sql"),
            // Empty / passthrough
            ("", ""),
            ("plain English sentence", "plain English sentence"),
        ];
        for (input, want) in cases {
            assert_eq!(apply(input, &v), *want, "input: {input:?}");
        }
    }

    #[test]
    fn empty_inputs_passthrough() {
        assert_eq!(apply("deep sick flush", &[]), "deep sick flush");
        assert_eq!(apply("", &vocab(&["DeepSeek Flash"])), "");
    }
}
