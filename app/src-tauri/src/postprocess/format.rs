//! Capitalization, spacing, filler removal, doubled words, spoken decimals & units (T10).
//!
//! Protects substrings inside backticks (`` `...` ``), preserves a single leading `' '` for live
//! mid-sentence chunks (unless output starts with closing punctuation or `\n`), and never
//! force-capitalizes index 0 when there is no preceding sentence end.

use std::collections::HashSet;

use super::{mask_backticks, tokenize, PostCtx, TrailingPeriodMode};

const MASK_OPEN: char = '\u{E000}';
const MASK_CLOSE: char = '\u{E001}';

const FILLERS: &[&str] = &["um", "uh", "erm", "er", "ah", "hmm"];
const DISCOURSE_MARKERS: &[&str] = &[
    "so",
    "well",
    "okay",
    "ok",
    "yes",
    "no",
    "yeah",
    "actually",
    "basically",
    "however",
    "therefore",
    "also",
    "meanwhile",
    "instead",
    "finally",
    "first",
    "second",
    "third",
    "now",
    "then",
    "anyway",
    "frankly",
    "honestly",
    "like",
];
const DOUBLED_ALLOWED: &[&str] = &["had", "that"];

#[derive(Debug, Clone)]
struct OwnTok {
    lead: String,
    core: String,
    trail: String,
    space: String,
}

fn is_masked(s: &str) -> bool {
    s.contains(MASK_OPEN) || s.contains(MASK_CLOSE)
}

fn is_pure_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_digits_or_decimal(s: &str) -> bool {
    if is_pure_digits(s) {
        return true;
    }
    if let Some((a, b)) = s.split_once('.') {
        return is_pure_digits(a) && is_pure_digits(b);
    }
    false
}

fn word_to_small_number(w: &str, allow_oh: bool) -> Option<u32> {
    match w {
        "zero" => Some(0),
        "oh" if allow_oh => Some(0),
        "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        "ten" => Some(10),
        "eleven" => Some(11),
        "twelve" => Some(12),
        "thirteen" => Some(13),
        "fourteen" => Some(14),
        "fifteen" => Some(15),
        "sixteen" => Some(16),
        "seventeen" => Some(17),
        "eighteen" => Some(18),
        "nineteen" => Some(19),
        _ => None,
    }
}

fn word_to_tens(w: &str) -> Option<u32> {
    match w {
        "twenty" => Some(20),
        "thirty" => Some(30),
        "forty" => Some(40),
        "fifty" => Some(50),
        "sixty" => Some(60),
        "seventy" => Some(70),
        "eighty" => Some(80),
        "ninety" => Some(90),
        _ => None,
    }
}

fn word_to_unit_digit(w: &str) -> Option<u32> {
    match w {
        "one" => Some(1),
        "two" => Some(2),
        "three" => Some(3),
        "four" => Some(4),
        "five" => Some(5),
        "six" => Some(6),
        "seven" => Some(7),
        "eight" => Some(8),
        "nine" => Some(9),
        _ => None,
    }
}

/// Parses an integer (digits or spoken words `zero`..`ninety nine`) starting at `toks[i]`.
fn parse_number_span(toks: &[OwnTok], i: usize, allow_oh: bool) -> Option<(String, usize)> {
    let t = toks.get(i)?;
    if is_masked(&t.core) || t.core.is_empty() {
        return None;
    }
    if is_pure_digits(&t.core) {
        if t.core.len() <= 6 {
            return Some((t.core.clone(), 1));
        }
        return None;
    }
    let lower = t.core.to_lowercase();
    if let Some((a, b)) = lower.split_once('-') {
        if let (Some(tens), Some(ones)) = (word_to_tens(a), word_to_unit_digit(b)) {
            return Some(((tens + ones).to_string(), 1));
        }
    }
    if let Some(n) = word_to_small_number(&lower, allow_oh) {
        return Some((n.to_string(), 1));
    }
    if let Some(tens) = word_to_tens(&lower) {
        if t.trail.is_empty() && !t.space.contains('\n') {
            if let Some(next) = toks.get(i + 1) {
                if next.lead.is_empty() && !is_masked(&next.core) {
                    if let Some(ones) = word_to_unit_digit(&next.core.to_lowercase()) {
                        return Some(((tens + ones).to_string(), 2));
                    }
                }
            }
        }
        return Some((tens.to_string(), 1));
    }
    None
}

fn canonical_unit(w: &str) -> Option<&'static str> {
    match w {
        "gb" | "gigabyte" | "gigabytes" => Some("GB"),
        "mb" | "megabyte" | "megabytes" => Some("MB"),
        "tb" | "terabyte" | "terabytes" => Some("TB"),
        "ghz" | "gigahertz" => Some("GHz"),
        "mhz" | "megahertz" => Some("MHz"),
        "ms" | "millisecond" | "milliseconds" => Some("ms"),
        _ => None,
    }
}

fn ends_sentence(s: &str) -> bool {
    s.chars().any(|c| matches!(c, '.' | '?' | '!'))
}

fn is_filler(t: &OwnTok) -> bool {
    !t.core.is_empty() && !is_masked(&t.core) && FILLERS.contains(&t.core.to_lowercase().as_str())
}

fn remove_fillers_pass(toks: Vec<OwnTok>, lead_ws: &mut String) -> Vec<OwnTok> {
    let mut out: Vec<OwnTok> = Vec::with_capacity(toks.len());
    for t in toks {
        if is_filler(&t) {
            let had_sentence = ends_sentence(&t.trail);
            let had_nl = t.space.contains('\n');
            if let Some(prev) = out.last_mut() {
                if had_sentence {
                    // Replace a preceding comma with the sentence-ending punctuation.
                    while prev.trail.ends_with(',') {
                        prev.trail.pop();
                    }
                    for c in t.trail.chars() {
                        if matches!(c, '.' | '?' | '!') && !prev.trail.ends_with(c) {
                            prev.trail.push(c);
                        }
                    }
                } else if prev.trail.ends_with(',') {
                    let prev_lower = prev.core.to_lowercase();
                    if !DISCOURSE_MARKERS.contains(&prev_lower.as_str()) {
                        prev.trail.pop();
                    }
                }
                if had_nl && !prev.space.contains('\n') {
                    prev.space.push_str(&t.space);
                } else if prev.space.is_empty() {
                    prev.space.push(' ');
                }
            } else if had_nl && !lead_ws.contains('\n') {
                lead_ws.push_str(&t.space);
            }
            continue;
        }
        out.push(t);
    }
    out
}

fn collapse_stutters(toks: Vec<OwnTok>) -> Vec<OwnTok> {
    let mut out: Vec<OwnTok> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        // Immediate 2-word stutter: "it is it is" -> "it is".
        if i + 3 < toks.len()
            && !toks[i].core.is_empty()
            && !toks[i + 1].core.is_empty()
            && !is_masked(&toks[i].core)
            && !is_masked(&toks[i + 1].core)
            && !is_masked(&toks[i + 2].core)
            && !is_masked(&toks[i + 3].core)
            && !is_pure_digits(&toks[i].core)
            && !is_pure_digits(&toks[i + 1].core)
            && toks[i].trail.is_empty()
            && toks[i + 1].lead.is_empty()
            && toks[i + 1].trail.is_empty()
            && toks[i + 2].lead.is_empty()
            && toks[i + 2].trail.is_empty()
            && toks[i + 3].lead.is_empty()
            && !toks[i].space.contains('\n')
            && !toks[i + 1].space.contains('\n')
            && !toks[i + 2].space.contains('\n')
            && toks[i].core.eq_ignore_ascii_case(&toks[i + 2].core)
            && toks[i + 1].core.eq_ignore_ascii_case(&toks[i + 3].core)
        {
            let first = toks[i].clone();
            let mut second = toks[i + 1].clone();
            second.trail = toks[i + 3].trail.clone();
            second.space = toks[i + 3].space.clone();
            i += 4;
            // Collapse any further identical 2-word repeats right after.
            while i + 1 < toks.len()
                && second.trail.is_empty()
                && !second.space.contains('\n')
                && toks[i].lead.is_empty()
                && toks[i].trail.is_empty()
                && !toks[i].space.contains('\n')
                && toks[i + 1].lead.is_empty()
                && toks[i].core.eq_ignore_ascii_case(&first.core)
                && toks[i + 1].core.eq_ignore_ascii_case(&second.core)
            {
                second.trail = toks[i + 1].trail.clone();
                second.space = toks[i + 1].space.clone();
                i += 2;
            }
            out.push(first);
            out.push(second);
            continue;
        }

        // Immediate 1-word repeat: "and and" -> "and" (excluding "had had", "that that").
        let mut cur = toks[i].clone();
        i += 1;
        if !cur.core.is_empty()
            && !is_masked(&cur.core)
            && !is_pure_digits(&cur.core)
            && !DOUBLED_ALLOWED.contains(&cur.core.to_lowercase().as_str())
        {
            while i < toks.len()
                && cur.trail.is_empty()
                && !cur.space.contains('\n')
                && toks[i].lead.is_empty()
                && !is_masked(&toks[i].core)
                && toks[i].core.eq_ignore_ascii_case(&cur.core)
            {
                cur.trail = toks[i].trail.clone();
                cur.space = toks[i].space.clone();
                i += 1;
            }
        }
        out.push(cur);
    }
    out
}

fn convert_decimals(toks: Vec<OwnTok>) -> Vec<OwnTok> {
    let mut out: Vec<OwnTok> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        if let Some((lhs, n1)) = parse_number_span(&toks, i, false) {
            let lhs_last = &toks[i + n1 - 1];
            let pt_idx = i + n1;
            if lhs_last.trail.is_empty() && !lhs_last.space.contains('\n') && pt_idx < toks.len() {
                let pt = &toks[pt_idx];
                if pt.core.eq_ignore_ascii_case("point")
                    && pt.lead.is_empty()
                    && pt.trail.is_empty()
                    && !pt.space.contains('\n')
                {
                    if let Some((rhs, n2)) = parse_number_span(&toks, pt_idx + 1, true) {
                        let rhs_first = &toks[pt_idx + 1];
                        if rhs_first.lead.is_empty() {
                            let rhs_last = &toks[pt_idx + n2];
                            out.push(OwnTok {
                                lead: toks[i].lead.clone(),
                                core: format!("{lhs}.{rhs}"),
                                trail: rhs_last.trail.clone(),
                                space: rhs_last.space.clone(),
                            });
                            i = pt_idx + 1 + n2;
                            continue;
                        }
                    }
                }
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

fn convert_units(toks: Vec<OwnTok>) -> Vec<OwnTok> {
    let mut out: Vec<OwnTok> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let num_opt = if !is_masked(&toks[i].core) && is_digits_or_decimal(&toks[i].core) {
            Some((toks[i].core.clone(), 1))
        } else {
            parse_number_span(&toks, i, false)
        };
        if let Some((num_str, n)) = num_opt {
            let num_last = &toks[i + n - 1];
            let u_idx = i + n;
            if num_last.trail.is_empty() && !num_last.space.contains('\n') && u_idx < toks.len() {
                let u = &toks[u_idx];
                if u.lead.is_empty() && !is_masked(&u.core) {
                    if let Some(canon) = canonical_unit(&u.core.to_lowercase()) {
                        out.push(OwnTok {
                            lead: toks[i].lead.clone(),
                            core: num_str,
                            trail: String::new(),
                            space: " ".to_string(),
                        });
                        out.push(OwnTok {
                            lead: String::new(),
                            core: canon.to_string(),
                            trail: u.trail.clone(),
                            space: u.space.clone(),
                        });
                        i = u_idx + 1;
                        continue;
                    }
                }
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    out
}

fn is_i_word(core: &str) -> bool {
    let lower = core.to_lowercase();
    matches!(
        lower.as_str(),
        "i" | "i'm" | "i've" | "i'll" | "i'd" | "i’m" | "i’ve" | "i’ll" | "i’d"
    )
}

fn is_simple_titlecase(core: &str) -> bool {
    let mut chars = core.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_uppercase() {
        return false;
    }
    let rest: Vec<char> = chars.collect();
    !rest.is_empty()
        && rest
            .iter()
            .all(|c| !c.is_alphabetic() || c.is_ascii_lowercase())
}

fn uppercase_first(s: &mut str) {
    if let Some(first) = s.get_mut(0..1) {
        if first.is_ascii() {
            first.make_ascii_uppercase();
        }
    }
}

fn lowercase_first(s: &mut str) {
    if let Some(first) = s.get_mut(0..1) {
        if first.is_ascii() {
            first.make_ascii_lowercase();
        }
    }
}

fn build_case_sets(ctx: &PostCtx) -> (HashSet<String>, HashSet<String>) {
    let mut lower_starts = HashSet::new();
    let mut proper_cased = HashSet::new();

    let mut register = |term: &str| {
        let t = term.trim();
        if t.is_empty() {
            return;
        }
        if let Some(first) = t.chars().next() {
            if first.is_ascii_uppercase() {
                proper_cased.insert(t.to_lowercase());
                if let Some(first_word) = t.split_whitespace().next() {
                    proper_cased.insert(first_word.to_lowercase());
                }
            } else {
                lower_starts.insert(t.to_lowercase());
            }
        }
    };

    for term in &ctx.vocabulary {
        register(term);
    }
    for (_, to) in &ctx.dictionary {
        register(to);
    }
    for r in &ctx.context_rules {
        register(&r.to);
    }

    (lower_starts, proper_cased)
}

fn apply_capitalization(toks: &mut [OwnTok], lead_ws: &str, ctx: &PostCtx) {
    let (lower_starts, proper_cased) = build_case_sets(ctx);

    let prev_raw = ctx.prev_text.as_deref().filter(|p| !p.trim().is_empty());
    let prev_trimmed = prev_raw.map(str::trim_end);
    let mut fix_first_word_case = prev_trimmed
        .is_some_and(|p| !matches!(p.chars().last(), Some('.' | '?' | '!' | ':' | '\n')));

    // A previous chunk that ended with a newline starts a new line: the first word of this chunk
    // is a sentence start and must be capitalized (T17).
    let mut after_sentence_end =
        lead_ws.contains('\n') || prev_raw.is_some_and(|p| p.ends_with('\n'));
    if after_sentence_end {
        fix_first_word_case = false;
    }
    let mut seen_first = false;

    for t in toks.iter_mut() {
        if !seen_first {
            if ends_sentence(&t.lead) {
                fix_first_word_case = false;
                if t.core.is_empty() {
                    after_sentence_end = true;
                    seen_first = true;
                    continue;
                }
            } else if fix_first_word_case && !t.core.is_empty() && !is_masked(&t.core) {
                let lower = t.core.to_lowercase();
                if is_simple_titlecase(&t.core)
                    && !is_i_word(&t.core)
                    && !proper_cased.contains(&lower)
                {
                    lowercase_first(&mut t.core);
                }
            }
            seen_first = true;
        }

        if !t.core.is_empty() && !is_masked(&t.core) {
            if is_i_word(&t.core) && !t.lead.ends_with('.') {
                uppercase_first(&mut t.core);
            } else if after_sentence_end {
                let lower = t.core.to_lowercase();
                if !t.lead.ends_with('.') && !lower_starts.contains(&lower) {
                    uppercase_first(&mut t.core);
                }
                after_sentence_end = false;
            }
        } else if is_masked(&t.core) && after_sentence_end {
            after_sentence_end = false;
        }

        if t.space.contains('\n')
            || (t.core.is_empty() && ends_sentence(&t.lead))
            || ends_sentence(&t.trail)
        {
            after_sentence_end = true;
        }
    }
}

/// True when `rest` starts a dot-term: a `.` immediately followed by word characters
/// (".env", ".gitignore", ".toml"). The dot opens the term, so it is not closing punctuation.
fn is_dot_term_start(rest: &str) -> bool {
    let after = rest.strip_prefix('.').unwrap_or(rest);
    let word: String = after
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    !word.is_empty() && word.chars().next().is_some_and(|c| c.is_alphabetic())
}

fn tidy_whitespace_and_punct(input: &str, had_leading_space: bool, dot_terms: &[String]) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_mask = false;
    let mut pending_space = false;
    let mut pending_nl = 0usize;
    for (idx, ch) in input.char_indices() {
        if ch == MASK_OPEN {
            if pending_nl > 0 {
                let count = pending_nl.min(2);
                for _ in 0..count {
                    out.push('\n');
                }
                pending_nl = 0;
                pending_space = false;
            } else if pending_space {
                out.push(' ');
                pending_space = false;
            }
            in_mask = true;
            out.push(ch);
            continue;
        }
        if in_mask {
            out.push(ch);
            if ch == MASK_CLOSE {
                in_mask = false;
            }
            continue;
        }

        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            pending_nl += 1;
            pending_space = false;
            continue;
        }
        if ch == ' ' || ch == '\t' {
            if pending_nl == 0 {
                pending_space = true;
            }
            continue;
        }

        // Non-whitespace character.
        let is_closing = matches!(ch, ',' | '?' | '!' | ':' | ';' | ')');
        // A '.' that opens a dot-term (".env", ".gitignore") is not closing punctuation: it
        // must keep the space that separates it from the previous word (T17).
        let is_closing = if ch == '.' {
            let dot_term = is_dot_term_start(&input[idx..])
                || dot_terms
                    .iter()
                    .any(|t| input[idx..].starts_with(t.as_str()));
            !dot_term
        } else {
            is_closing
        };
        if pending_nl > 0 {
            let count = pending_nl.min(2);
            for _ in 0..count {
                out.push('\n');
            }
            pending_nl = 0;
            pending_space = false;
        } else if pending_space {
            if !is_closing && !out.is_empty() && !out.ends_with('(') {
                out.push(' ');
            }
            pending_space = false;
        }

        out.push(ch);
    }

    if pending_nl > 0 {
        let count = pending_nl.min(2);
        for _ in 0..count {
            out.push('\n');
        }
    }

    if had_leading_space && !out.is_empty() {
        let starts_closing_or_nl = matches!(
            out.chars().next(),
            Some('.' | ',' | '?' | '!' | ':' | ';' | '\n')
        );
        if !starts_closing_or_nl {
            out.insert(0, ' ');
        }
    }

    out
}

/// Formats `text` according to `ctx`. Text inside backticks is never touched.
pub fn apply(text: &str, ctx: &PostCtx) -> String {
    if text.is_empty() {
        return String::new();
    }
    let had_leading_space = text.starts_with(' ');
    let masked = mask_backticks(text);
    let (raw_lead_ws, raw_toks) = tokenize(&masked.text);
    if raw_toks.is_empty() {
        return if raw_lead_ws.contains('\n') {
            raw_lead_ws.replace('\r', "")
        } else {
            String::new()
        };
    }

    let mut lead_ws = raw_lead_ws.replace('\r', "");
    let mut toks: Vec<OwnTok> = raw_toks
        .into_iter()
        .map(|t| OwnTok {
            lead: t.lead.to_string(),
            core: t.core.to_string(),
            trail: t.trail.to_string(),
            space: t.space.replace('\r', ""),
        })
        .collect();

    if ctx.remove_fillers {
        toks = remove_fillers_pass(toks, &mut lead_ws);
    }
    toks = collapse_stutters(toks);
    toks = convert_decimals(toks);
    toks = convert_units(toks);
    apply_capitalization(&mut toks, &lead_ws, ctx);

    let mut joined = String::with_capacity(masked.text.len());
    joined.push_str(&lead_ws);
    for t in &toks {
        joined.push_str(&t.lead);
        joined.push_str(&t.core);
        joined.push_str(&t.trail);
        joined.push_str(&t.space);
    }

    let dot_terms: Vec<String> = ctx
        .vocabulary
        .iter()
        .filter(|v| v.starts_with('.') && v.len() > 1)
        .cloned()
        .collect();
    let tidied = tidy_whitespace_and_punct(&joined, had_leading_space, &dot_terms);
    let tidied = strip_leading_punctuation(&tidied, ctx.prev_text.is_none(), &dot_terms);
    let tidied = apply_trailing_period_mode(&tidied, ctx);
    masked.restore(&tidied)
}

/// Strips the punctuation a breath or a pause left at the start of an utterance, so a new
/// sentence never begins with ". " (T17). A dot-term (".env", ".gitignore") is kept.
fn strip_leading_punctuation(text: &str, at_start: bool, dot_terms: &[String]) -> String {
    if !at_start {
        return text.to_string();
    }
    let trimmed = text.trim_start();
    let stripped = trimmed.trim_start_matches(['.', ',', ';', ':', '?', '!']);
    if stripped.len() == trimmed.len() {
        // Nothing to strip.
        return text.to_string();
    }
    // Keep a dot-term: ".env file" must survive. Look at the original text, because the dot is
    // gone by the time the punctuation was stripped.
    let dots = trimmed.len() - trimmed.trim_start_matches('.').len();
    if dots > 0 {
        let after_dots = &trimmed[dots..];
        let word: String = after_dots
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let is_dot_term = (!word.is_empty()
            && word.chars().next().is_some_and(|c| c.is_alphabetic()))
            || dot_terms.iter().any(|t| after_dots.starts_with(t.as_str()));
        if is_dot_term {
            return text.to_string();
        }
    }
    // Keep the whitespace the text started with, minus the punctuation.
    let lead_len = text.len() - trimmed.len();
    let mut out = String::with_capacity(text.len());
    out.push_str(&text[..lead_len]);
    out.push_str(stripped.trim_start());
    out
}

/// Applies the user's choice for the period at the end of an utterance (T17).
fn apply_trailing_period_mode(text: &str, ctx: &PostCtx) -> String {
    if !ctx.at_end {
        return text.to_string();
    }
    let trimmed = text.trim_end();
    let Some(core) = trimmed.strip_suffix('.') else {
        return text.to_string();
    };
    // Keep an ellipsis ("...") and a dot-term (".env").
    if core.ends_with('.') {
        return text.to_string();
    }
    if ctx.vocabulary.iter().any(|v| v == core.trim()) {
        return text.to_string();
    }
    let keep = match ctx.trailing_period {
        TrailingPeriodMode::Always => true,
        TrailingPeriodMode::Never => false,
        // Auto: a short phrase without an inner sentence boundary keeps no period.
        TrailingPeriodMode::Auto => {
            let words = core.split_whitespace().count();
            let has_inner_boundary = core.contains(['.', '?', '!', '\n']);
            !(words <= 3 && !has_inner_boundary)
        }
    };
    if keep {
        return text.to_string();
    }
    let mut out = core.to_string();
    out.push_str(&text[trimmed.len()..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(remove_fillers: bool) -> PostCtx {
        PostCtx {
            remove_fillers,
            ..PostCtx::default()
        }
    }

    #[test]
    fn fillers_table() {
        let c = ctx(true);
        let cases: &[(&str, &str)] = &[
            (
                "I um do research I do prompt .",
                "I do research I do prompt.",
            ),
            ("I, um, do research", "I do research"),
            ("So, uh, yes", "So, yes"),
            ("well, erm, maybe", "well, maybe"),
            ("um hello", "hello"),
            ("hello um.", "hello."),
            ("hmm ah er ok", "ok"),
            ("I um, uh, think", "I think"),
        ];
        for (input, want) in cases {
            assert_eq!(apply(input, &c), *want, "input: {input:?}");
        }
        // When remove_fillers is false, fillers stay.
        assert_eq!(apply("I um do", &ctx(false)), "I um do");
    }

    #[test]
    fn stutters_and_doubles_table() {
        let c = ctx(false);
        let cases: &[(&str, &str)] = &[
            ("and and another", "and another"),
            ("is is is fine", "is fine"),
            ("the the cat", "the cat"),
            ("I I agree", "I agree"),
            ("it is it is great", "it is great"),
            ("we had had enough", "we had had enough"),
            ("I know that that works", "I know that that works"),
            ("code 5 5", "code 5 5"),
            ("go. Go now", "go. Go now"),
        ];
        for (input, want) in cases {
            assert_eq!(apply(input, &c), *want, "input: {input:?}");
        }
    }

    #[test]
    fn decimals_and_units_table() {
        let c = ctx(false);
        let cases: &[(&str, &str)] = &[
            ("Four point eight", "4.8"),
            ("Opus five point five", "Opus 5.5"),
            ("zero point one", "0.1"),
            ("three point twelve", "3.12"),
            ("two point oh", "2.0"),
            ("make a point", "make a point"),
            ("good point", "good point"),
            ("8   gb", "8 GB"),
            ("sixteen gigabytes", "16 GB"),
            ("250 milliseconds", "250 ms"),
            ("one point five gigahertz", "1.5 GHz"),
            ("thirty two megabytes", "32 MB"),
            ("four terabytes", "4 TB"),
            ("five hundred mhz", "five hundred mhz"),
            ("twenty-five ms", "25 ms"),
        ];
        for (input, want) in cases {
            assert_eq!(apply(input, &c), *want, "input: {input:?}");
        }
    }

    #[test]
    fn spacing_and_capitalization_table() {
        let c = PostCtx {
            vocabulary: vec![
                "pnpm".into(),
                ".env".into(),
                "sherpa-onnx".into(),
                "async".into(),
                "Claude".into(),
                "Windows".into(),
                "Puku".into(),
            ],
            ..PostCtx::default()
        };
        let cases: &[(&str, &str)] = &[
            // No forced cap at index 0
            ("hello world", "hello world"),
            (" left", " left"),
            // Single leading space preserved for live chunks unless closing punct or newline
            (" hello   world", " hello world"),
            // A stray leading comma from a breath is dropped (T17).
            (" , next", "next"),
            (" \nhello", "\nHello"),
            // Punctuation & parens tidy
            ("I do prompt .", "I do prompt."),
            ("( hello )", "(hello)"),
            ("a   b\n\n\nc", "a b\n\nC"),
            // Standalone I and contractions
            (
                "i think i'm sure i've got it i'll go i'd wait",
                "I think I'm sure I've got it I'll go I'd wait",
            ),
            // Capitalize after sentence end unless vocab starts lowercase/symbol
            ("done. next sentence", "done. Next sentence"),
            ("why? because", "why? Because"),
            ("yay! cool", "yay! Cool"),
            ("first\nsecond", "first\nSecond"),
            ("run it. pnpm install", "run it. pnpm install"),
            ("open it. .env file", "open it. .env file"),
            ("use it. sherpa-onnx works", "use it. sherpa-onnx works"),
            ("mark it. async function", "mark it. async function"),
            // Do not capitalize right after decimal dot
            ("version 4.8 works", "version 4.8 works"),
            // Backtick protection
            ("check `I um  do ( x )` here", "check `I um  do ( x )` here"),
        ];
        for (input, want) in cases {
            assert_eq!(apply(input, &c), *want, "input: {input:?}");
        }
    }

    #[test]
    fn prev_text_false_capital_table() {
        let base = PostCtx {
            vocabulary: vec!["Claude".into(), "Windows".into(), "Puku".into()],
            ..PostCtx::default()
        };
        let cases: &[(&str, Option<&str>, &str)] = &[
            (" The currently", Some("something"), " the currently"),
            (" It works", Some("yes and"), " it works"),
            (" Your code", Some("fix"), " your code"),
            (" Claude is", Some("ask"), " Claude is"),
            (" Windows app", Some("build a"), " Windows app"),
            (" Puku model", Some("try the"), " Puku model"),
            (" I think", Some("and"), " I think"),
            (" I'm ready", Some("so"), " I'm ready"),
            (" GPU memory", Some("needs"), " GPU memory"),
            (" The currently", Some("hello."), " The currently"),
            (" The currently", Some("why?"), " The currently"),
            (" The currently", Some("note:"), " The currently"),
            (" The currently", Some("line\n"), " The currently"),
            (". Then we", Some("something"), ". Then we"),
            (" The currently", Some(""), " The currently"),
            (" The currently", None, " The currently"),
        ];
        for (input, prev, want) in cases {
            let mut c = base.clone();
            c.prev_text = prev.map(String::from);
            assert_eq!(apply(input, &c), *want, "input: {input:?}, prev: {prev:?}");
        }
    }

    /// T17: an utterance never starts with a leftover "." or "," from a breath or a pause, but a
    /// dot-term like ".env" stays.
    #[test]
    fn leading_punctuation_guard_table() {
        let base = PostCtx {
            vocabulary: vec![".env".into(), ".gitignore".into(), "Claude".into()],
            ..PostCtx::default()
        };
        let cases: &[(&str, &str)] = &[
            (". Free voice", "Free voice"),
            (". Free voice", "Free voice"),
            (", next", "next"),
            ("! yes", "Yes"),
            ("? really", "Really"),
            (".. hello", "Hello"),
            ("; wait", "wait"),
            (": ok", "ok"),
            // A dot-term is a word, not punctuation.
            (".env file", ".env file"),
            (".gitignore", ".gitignore"),
        ];
        for (input, want) in cases {
            let mut c = base.clone();
            c.prev_text = None; // start of an utterance
            assert_eq!(apply(input, &c), *want, "input: {input:?}");
        }
    }

    /// T17: the user decides what happens to the period at the end of an utterance.
    #[test]
    fn trailing_period_mode_table() {
        let cases: &[(&str, TrailingPeriodMode, &str)] = &[
            // Always keeps the period the engine produced.
            ("hello world.", TrailingPeriodMode::Always, "hello world."),
            ("hi.", TrailingPeriodMode::Always, "hi."),
            // Never drops it.
            ("hello world.", TrailingPeriodMode::Never, "hello world"),
            ("hi.", TrailingPeriodMode::Never, "hi"),
            // Auto: a short phrase loses it, a full sentence keeps it.
            ("hi.", TrailingPeriodMode::Auto, "hi"),
            (
                "this is a full sentence.",
                TrailingPeriodMode::Auto,
                "this is a full sentence.",
            ),
        ];
        for (input, mode, want) in cases {
            let mut c = PostCtx {
                trailing_period: *mode,
                at_end: true,
                ..PostCtx::default()
            };
            let _ = &mut c;
            assert_eq!(apply(input, &c), *want, "input: {input:?}, mode: {mode:?}");
        }
    }

    /// T17: "?" and "!" are never touched by the trailing period mode.
    #[test]
    fn trailing_period_keeps_question_and_bang() {
        for mode in [
            TrailingPeriodMode::Auto,
            TrailingPeriodMode::Always,
            TrailingPeriodMode::Never,
        ] {
            let c = PostCtx {
                trailing_period: mode,
                at_end: true,
                ..PostCtx::default()
            };
            assert_eq!(apply("really?", &c), "really?", "mode: {mode:?}");
            assert_eq!(apply("yes!", &c), "yes!", "mode: {mode:?}");
        }
    }
}
