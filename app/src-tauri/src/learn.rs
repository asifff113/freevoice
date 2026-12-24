//! "Learn this fix" (T12): compare a past dictation with the user's corrected text and propose
//! what to remember. Nothing is saved until the user confirms the proposals.
//!
//! A remembered fix runs on every later dictation, so the guards matter more than the diff:
//! - an everyday word on its own ("get", "cloud") is never rewritten everywhere; the fix is tied
//!   to the word next to it ("get commit" → "git commit"), or refused;
//! - only longer, unusual terms become hotwords. A short or common hotword makes the engine
//!   hear it where it wasn't said ("zip zip zip zip", T22);
//! - every proposal is tried on the dictation it came from, and refused if it doesn't work there.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::postprocess::dictionary::{self, key_of};
use crate::postprocess::{phonetic, run_pipeline, tokenize};
use crate::settings::{DictEntry, Settings};

/// The longest phrase that can be learned, in words.
const MAX_WORDS: usize = 3;
/// Above this many word pairs the texts are too long to compare (~5000 changed words each).
const MAX_DIFF_CELLS: usize = 25_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixKind {
    /// A replacement: `heard` becomes `meant` from now on.
    Replace,
    /// A term for "My words": right letters, wrong spacing or capitals ("deep seek").
    Word,
    /// Can't be learned; `note` says why.
    Blocked,
}

/// One proposed "heard → meant" pair.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fix {
    pub heard: String,
    pub meant: String,
    pub kind: FixKind,
    /// Also add this term to "My words", so it is recognised better.
    pub add_word: Option<String>,
    /// Ticked by default. False when it looks like the user reworded the text.
    pub recommended: bool,
    /// A hint for the user, may be empty.
    pub note: String,
    /// How many other dictations in the history contain `heard`.
    pub seen_in: usize,
}

/// A proposal the user accepted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Accepted {
    pub heard: String,
    pub meant: String,
}

// ---------------------------------------------------------------- words

/// Words that carry no meaning of their own; next to one, a phrase is still too general.
const FUNCTION_WORDS: &str = "a an the and or but if so as at by for from in into of off on onto \
    out over to up down with without about after before i me my you your he him his she her it its \
    we us our they them their this that these those who what which when where why how is am are was \
    were be been being do does did have has had will would can could shall should may might must \
    not no yes there here then than too very just also all any some each every both one ones more \
    most much many few such own same other another again now only even still yet ever never";

fn function_words() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&str>> = OnceLock::new();
    SET.get_or_init(|| FUNCTION_WORDS.split_whitespace().collect())
}

fn common_words() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&str>> = OnceLock::new();
    SET.get_or_init(|| {
        include_str!("postprocess/common_words.txt")
            .split_whitespace()
            .chain(FUNCTION_WORDS.split_whitespace())
            .collect()
    })
}

fn is_function(w: &str) -> bool {
    let w = w.to_lowercase();
    function_words().contains(w.as_str()) || is_contraction(&w)
}

fn is_contraction(w: &str) -> bool {
    let w = w.replace('’', "'");
    ["n't", "'re", "'ll", "'ve", "'m", "'d"]
        .iter()
        .any(|e| w.ends_with(e))
}

/// An everyday English word, including its usual endings ("branches", "merging", "stopped").
pub fn is_common(w: &str) -> bool {
    let w = w.to_lowercase().replace('’', "'");
    let set = common_words();
    if set.contains(w.as_str()) || is_contraction(&w) {
        return true;
    }
    let has = |s: &str| set.contains(s);
    let stem = |s: &str| {
        // "stopp" → "stop", "us" → "use"
        let mut doubled = s.chars().rev();
        let twice = matches!((doubled.next(), doubled.next()), (Some(a), Some(b)) if a == b);
        has(&format!("{s}e")) || (s.len() >= 3 && (has(s) || (twice && has(&s[..s.len() - 1]))))
    };
    w.strip_suffix("'s").is_some_and(has)
        || w.strip_suffix('s').is_some_and(|s| s.len() >= 3 && has(s))
        || w.strip_suffix("es").is_some_and(|s| s.len() >= 3 && has(s))
        || w.strip_suffix("ies")
            .or_else(|| w.strip_suffix("ied"))
            .is_some_and(|s| has(&format!("{s}y")))
        || w.strip_suffix("ly").is_some_and(|s| s.len() >= 3 && has(s))
        || ["ed", "ing", "er"]
            .iter()
            .any(|e| w.strip_suffix(e).is_some_and(stem))
}

/// Safe to give the engine as a hotword: at least one word that is not everyday English and has
/// four letters or more. "zip", "git" and "zip file" are not.
pub fn hotword_safe(term: &str) -> bool {
    term.split_whitespace()
        .any(|w| w.chars().filter(|c| c.is_alphanumeric()).count() >= 4 && !is_common(w))
}

fn is_number(w: &str) -> bool {
    const NUMBERS: &str = "zero one two three four five six seven eight nine ten eleven twelve \
        thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty thirty forty fifty \
        sixty seventy eighty ninety hundred thousand million point";
    let w = w.to_lowercase();
    w.chars().next().is_some_and(|c| c.is_ascii_digit())
        && w.chars()
            .all(|c| c.is_ascii_digit() || ".,:%-/".contains(c))
        || NUMBERS.split_whitespace().any(|n| n == w)
}

fn letters(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Edit distance between two texts, letter by letter.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let sub = diagonal + usize::from(ca != *cb);
            diagonal = row[j + 1];
            row[j + 1] = sub.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// Could `heard` be a mishearing of `meant`? Compares consonants, as the phonetic matcher does.
fn sounds_alike(heard: &str, meant: &str) -> bool {
    let (a, b) = (phonetic::phonetic_key(heard), phonetic::phonetic_key(meant));
    let longest = a.chars().count().max(b.chars().count());
    let d = distance(&a, &b);
    let same_start = a.chars().next() == b.chars().next();
    d * 3 <= longest || (same_start && d * 2 <= longest)
}

// ---------------------------------------------------------------- diff

/// A word of a text without the punctuation around it, and whether punctuation follows it.
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    ends: bool,
}

fn words(text: &str) -> Vec<Word<'_>> {
    tokenize(text)
        .1
        .into_iter()
        .filter(|t| !t.core.is_empty())
        .map(|t| Word {
            text: t.core,
            ends: !t.trail.is_empty(),
        })
        .collect()
}

fn join(ws: &[Word<'_>]) -> String {
    ws.iter().map(|w| w.text).collect::<Vec<_>>().join(" ")
}

/// Pairs `(i, j)` of a longest common subsequence of `0..n` and `0..m`. None if too long.
fn common(n: usize, m: usize, eq: impl Fn(usize, usize) -> bool) -> Option<Vec<(usize, usize)>> {
    let head = (0..n.min(m)).take_while(|&i| eq(i, i)).count();
    let tail = (0..n.min(m) - head)
        .take_while(|&k| eq(n - 1 - k, m - 1 - k))
        .count();
    let (h, w) = (n - head - tail, m - head - tail);
    if h.checked_mul(w)? > MAX_DIFF_CELLS {
        return None;
    }
    let mut pairs: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    // len[i][j]: the longest common subsequence of what is left from (i, j).
    let mut len = vec![0u16; (h + 1) * (w + 1)];
    let at = |i: usize, j: usize| i * (w + 1) + j;
    for i in (0..h).rev() {
        for j in (0..w).rev() {
            len[at(i, j)] = if eq(head + i, head + j) {
                len[at(i + 1, j + 1)].saturating_add(1)
            } else {
                len[at(i + 1, j)].max(len[at(i, j + 1)])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < h && j < w {
        if eq(head + i, head + j) {
            pairs.push((head + i, head + j));
            i += 1;
            j += 1;
        } else if len[at(i + 1, j)] >= len[at(i, j + 1)] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs.extend((0..tail).rev().map(|k| (n - 1 - k, m - 1 - k)));
    Some(pairs)
}

/// The stretches where `a` and `b` differ, as word ranges. Words only added or only removed are
/// left out: there is nothing to replace them with.
fn changes(a: &[Word<'_>], b: &[Word<'_>]) -> Vec<(Range<usize>, Range<usize>)> {
    let Some(mut pairs) = common(a.len(), b.len(), |i, j| a[i].text == b[j].text) else {
        return Vec::new();
    };
    pairs.push((a.len(), b.len()));
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    for (pi, pj) in pairs {
        if pi > i && pj > j {
            if pi - i == pj - j && pi - i > MAX_WORDS {
                // a long stretch with the same number of words: word by word
                out.extend((0..pi - i).map(|k| (i + k..i + k + 1, j + k..j + k + 1)));
            } else {
                out.push((i..pi, j..pj));
            }
        }
        (i, j) = (pi + 1, pj + 1);
    }
    out
}

/// Where the words `range` of the final text came from in the raw transcript. Rules match the raw
/// words, and post-processing may have changed them since.
/// `pairs`: the words both texts share, `raw_len`: how many words the raw transcript has.
fn raw_range(
    pairs: &[(usize, usize)],
    raw_len: usize,
    range: &Range<usize>,
) -> Option<Range<usize>> {
    let from = pairs
        .iter()
        .rev()
        .find(|p| p.1 < range.start)
        .map_or(0, |p| p.0 + 1 + (range.start - p.1 - 1));
    let to = pairs
        .iter()
        .find(|p| p.1 >= range.end)
        .map_or(raw_len, |p| p.0.saturating_sub(p.1 - range.end));
    (from < to).then_some(from..to)
}

// ---------------------------------------------------------------- proposals

/// The dictation being corrected.
pub struct Correction<'a> {
    /// The engine's words, before post-processing.
    pub raw: &'a str,
    /// The text as it is in History.
    pub before: &'a str,
    pub after: &'a str,
}

/// What can be learned from a correction. `others`: the texts of the other dictations.
pub fn propose(c: &Correction<'_>, settings: &Settings, others: &[String]) -> Vec<Fix> {
    let (raw, before, after) = (words(c.raw), words(c.before), words(c.after));
    let texts = Texts {
        shared: common(raw.len(), before.len(), |i, j| {
            raw[i].text.eq_ignore_ascii_case(before[j].text)
        })
        .unwrap_or_default(),
        known: settings
            .post_ctx()
            .vocabulary
            .iter()
            .map(|v| v.to_lowercase())
            .collect(),
        raw: &raw,
        before: &before,
        after: &after,
    };
    let mut out: Vec<Fix> = Vec::new();
    for (old, new) in changes(&before, &after) {
        let Some(mut fix) = propose_one(&texts, old, new) else {
            continue;
        };
        if out.iter().any(|f| f.heard.eq_ignore_ascii_case(&fix.heard)) {
            continue;
        }
        if fix.kind != FixKind::Blocked && !works(c, &fix, settings) {
            fix = blocked(
                &fix.heard,
                &fix.meant,
                "Another rule or punctuation gets in the way, so this fix would not work.",
            );
        }
        if fix.kind == FixKind::Replace {
            fix.seen_in = others.iter().filter(|t| contains(t, &fix.heard)).count();
        }
        out.push(fix);
    }
    out
}

fn blocked(heard: &str, meant: &str, note: &str) -> Fix {
    Fix {
        heard: heard.into(),
        meant: meant.into(),
        kind: FixKind::Blocked,
        add_word: None,
        recommended: false,
        note: note.into(),
        seen_in: 0,
    }
}

/// The words of the texts being compared.
struct Texts<'a> {
    raw: &'a [Word<'a>],
    before: &'a [Word<'a>],
    after: &'a [Word<'a>],
    /// Which words of `raw` and `before` belong together.
    shared: Vec<(usize, usize)>,
    /// Terms FreeVoice already spells on purpose (lowercase), so hearing one is often right.
    known: HashSet<String>,
}

fn propose_one(t: &Texts<'_>, old: Range<usize>, new: Range<usize>) -> Option<Fix> {
    let (raw, before, after) = (t.raw, t.before, t.after);
    let (shown, meant) = (join(&before[old.clone()]), join(&after[new.clone()]));
    if letters(&shown) == letters(&meant) && old.len() == new.len() {
        return None; // only punctuation inside words
    }
    let same_letters = key_of(&shown) == key_of(&meant);
    if same_letters && old.len() == new.len() {
        // Only capitals changed. Everyday words and words put in lowercase are about where the
        // word stands in the sentence, not about how it is spelled.
        let words_changed = before[old.clone()].iter().zip(&after[new.clone()]);
        if words_changed
            .filter(|(b, a)| b.text != a.text)
            .all(|(_, a)| is_common(a.text) || a.text == a.text.to_lowercase())
        {
            return None;
        }
    }
    if old.len() > MAX_WORDS || new.len() > MAX_WORDS {
        return Some(blocked(
            &shown,
            &meant,
            "This change is too long to learn from. Correct one or two words at a time.",
        ));
    }

    let origin = raw_range(&t.shared, raw.len(), &old).filter(|r| r.len() <= MAX_WORDS + 1);
    let Some(origin) = origin else {
        return Some(blocked(
            &shown,
            &meant,
            "The words that were heard here can't be told apart.",
        ));
    };
    let heard_words = &raw[origin.clone()];
    let heard = join(heard_words).to_lowercase();
    let (heard_key, meant_key) = (key_of(&heard), key_of(&meant));
    if heard_key == meant_key && !same_letters {
        return Some(blocked(
            &shown,
            &meant,
            "It was heard correctly, but a replacement rule changed it. See Settings, My words.",
        ));
    }
    if heard_words.iter().all(|w| is_number(w.text))
        || after[new.clone()].iter().all(|w| is_number(w.text))
    {
        return Some(blocked(
            &shown,
            &meant,
            "Numbers are different every time, so they are not learned.",
        ));
    }
    if heard_words.iter().rev().skip(1).any(|w| w.ends) {
        return Some(blocked(
            &shown,
            &meant,
            "The change runs across punctuation, so it can't be learned.",
        ));
    }

    // Everyday words that got a capital from their place in the sentence are stored without it.
    let meant = if new.len() == 1 && is_common(&meant) && !has_inner_capital(&meant) {
        meant.to_lowercase()
    } else {
        meant
    };
    let everyday = |w: &str| is_common(w) || t.known.contains(&w.to_lowercase());
    let meant_common = meant.split_whitespace().all(is_common);

    if heard_key == meant_key {
        if meant_common && !has_inner_capital(&meant) {
            return Some(blocked(
                &heard,
                &meant,
                "Both spellings are ordinary English, so neither can always be right.",
            ));
        }
        let safe = hotword_safe(&meant);
        return Some(Fix {
            heard,
            kind: if safe {
                FixKind::Word
            } else {
                FixKind::Replace
            },
            add_word: None,
            recommended: true,
            note: String::new(),
            seen_in: 0,
            meant,
        });
    }

    let alike = sounds_alike(&heard, &meant);
    let reworded = "This looks like a rewording, not a misheard word.";
    let mut fix = Fix {
        add_word: (is_name(&meant) && !t.known.contains(&meant.to_lowercase()))
            .then(|| meant.clone()),
        kind: FixKind::Replace,
        recommended: true,
        note: String::new(),
        seen_in: 0,
        heard: heard.clone(),
        meant: meant.clone(),
    };
    if heard_words.len() > 1 {
        if heard_words.iter().all(|w| is_function(w.text)) {
            return Some(blocked(
                &heard,
                &meant,
                "These words are too common to replace everywhere.",
            ));
        }
        if is_common(&heard_key) {
            return Some(blocked(
                &heard,
                &meant,
                &format!("This would also change the ordinary word \"{heard_key}\"."),
            ));
        }
        if heard_words.iter().all(|w| everyday(w.text)) && !alike {
            fix.recommended = false;
            fix.note = reworded.into();
        }
        return Some(fix);
    }

    let fragment = heard.chars().count() <= 2;
    if !everyday(&heard) && !fragment {
        if !alike && meant_common {
            fix.recommended = false;
            fix.note = reworded.into();
        }
        return Some(fix);
    }

    // One everyday word: tie the fix to a telling word next to it.
    let next = raw
        .get(origin.end)
        .filter(|w| !heard_words[0].ends && !is_function(w.text) && !is_number(w.text))
        .zip(after.get(new.end))
        .filter(|(r, a)| r.text.eq_ignore_ascii_case(a.text));
    let prev = origin
        .start
        .checked_sub(1)
        .and_then(|i| raw.get(i))
        .filter(|w| !w.ends && !is_function(w.text) && !is_number(w.text))
        .zip(new.start.checked_sub(1).and_then(|i| after.get(i)))
        .filter(|(r, a)| r.text.eq_ignore_ascii_case(a.text));
    let neighbour = |w: &str| {
        if is_common(w) {
            w.to_lowercase()
        } else {
            w.to_string()
        }
    };
    if let Some((r, a)) = next {
        fix.heard = format!("{heard} {}", r.text.to_lowercase());
        fix.meant = format!("{meant} {}", neighbour(a.text));
    } else if let Some((r, a)) = prev {
        fix.heard = format!("{} {heard}", r.text.to_lowercase());
        fix.meant = format!("{} {meant}", neighbour(a.text));
    } else {
        return Some(blocked(
            &heard,
            &meant,
            &format!(
                "\"{heard}\" is an everyday word, and nothing next to it tells when \"{meant}\" is meant."
            ),
        ));
    }
    let joined = key_of(&fix.heard);
    if is_common(&joined) {
        return Some(blocked(
            &fix.heard,
            &fix.meant,
            &format!("This would also change the ordinary word \"{joined}\"."),
        ));
    }
    fix.note = format!("Only in this phrase, because \"{heard}\" alone is an everyday word.");
    if !alike && !fragment {
        fix.recommended = false;
        fix.note = reworded.into();
    }
    Some(fix)
}

/// A capital after the first letter ("GitHub", "API").
fn has_inner_capital(s: &str) -> bool {
    s.split_whitespace()
        .any(|w| w.chars().skip(1).any(char::is_uppercase))
}

/// A name or term worth adding to "My words": has a capital, is a safe hotword, and the phonetic
/// matcher would not mistake an everyday word for it.
fn is_name(meant: &str) -> bool {
    let key = phonetic::phonetic_key(meant);
    meant.chars().any(char::is_uppercase)
        && hotword_safe(meant)
        && (key.chars().count() < phonetic::MIN_KEY_LEN
            || !common_words()
                .iter()
                .any(|w| phonetic::phonetic_key(w) == key))
}

/// Would a rule for `heard` fire in `text`?
fn contains(text: &str, heard: &str) -> bool {
    const MARK: &str = "\u{E002}";
    dictionary::apply(text, &[(heard.to_string(), MARK.to_string())]).contains(MARK)
}

/// Try the fix on the dictation it came from: does the corrected spelling show up more often?
fn works(c: &Correction<'_>, fix: &Fix, settings: &Settings) -> bool {
    let run = |s: &Settings| {
        let mut ctx = s.post_ctx();
        ctx.at_end = true;
        run_pipeline(c.raw, &ctx)
    };
    let ignore_case = fix.meant == fix.meant.to_lowercase();
    let count = |text: &str| {
        let ws = words(text);
        let want: Vec<&str> = fix.meant.split_whitespace().collect();
        ws.windows(want.len())
            .filter(|w| {
                w.iter()
                    .zip(&want)
                    .all(|(a, b)| a.text == *b || (ignore_case && a.text.eq_ignore_ascii_case(b)))
            })
            .count()
    };
    let mut learned = settings.clone();
    apply(&mut learned, fix);
    count(&run(&learned)) > count(&run(settings))
}

/// Add a confirmed fix to the settings. A rule for the same words is updated, not doubled.
pub fn apply(settings: &mut Settings, fix: &Fix) {
    let mut add_word = |term: &str| {
        let known = settings
            .vocabulary
            .iter_mut()
            .find(|v| v.trim().eq_ignore_ascii_case(term));
        match known {
            Some(v) => *v = term.to_string(),
            None => settings.vocabulary.push(term.to_string()),
        }
    };
    if let Some(term) = &fix.add_word {
        add_word(term);
    }
    if fix.kind == FixKind::Word {
        add_word(&fix.meant);
    }
    let key = key_of(&fix.heard);
    let rule = settings
        .dictionary
        .iter_mut()
        .find(|e| e.require_nearby.is_empty() && key_of(&e.from) == key);
    match (rule, fix.kind) {
        (_, FixKind::Blocked) => {}
        (Some(e), _) => e.to = fix.meant.clone(),
        (None, FixKind::Word) => {}
        (None, FixKind::Replace) => settings.dictionary.push(DictEntry {
            from: fix.heard.clone(),
            to: fix.meant.clone(),
            require_nearby: Vec::new(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bare() -> Settings {
        Settings {
            default_pack_on: false,
            ..Settings::default()
        }
    }

    fn fixes(before: &str, after: &str, s: &Settings) -> Vec<Fix> {
        let c = Correction {
            raw: before,
            before,
            after,
        };
        propose(&c, s, &[])
    }

    fn show(f: &Fix) -> String {
        let kind = match f.kind {
            FixKind::Replace => "replace",
            FixKind::Word => "word",
            FixKind::Blocked => "blocked",
        };
        let ask = if f.kind != FixKind::Blocked && !f.recommended {
            "?"
        } else {
            ""
        };
        let add = f
            .add_word
            .as_ref()
            .map(|w| format!(" +{w}"))
            .unwrap_or_default();
        format!("{kind}{ask}: {} -> {}{add}", f.heard, f.meant)
    }

    #[test]
    fn proposals_table() {
        // (before, after, proposals); "?" = not ticked, "+X" = also goes into My words
        let cases: &[(&str, &str, &[&str])] = &[
            // nothing to learn
            ("same text here", "same text here", &[]),
            ("hello world", "Hello, world.", &[]),
            ("I said The house", "I said the house", &[]),
            ("the tokenizer works", "The tokenizer works.", &[]),
            ("a trade off now", "a trade off right now", &[]),
            ("remove this extra word", "remove this word", &[]),
            ("we dont know", "we don't know", &[]),
            // spacing and capitals of a term go to My words
            (
                "ask deep seek now",
                "ask DeepSeek now",
                &["word: deep seek -> DeepSeek"],
            ),
            (
                "ask chat gpt now",
                "ask ChatGPT now",
                &["word: chat gpt -> ChatGPT"],
            ),
            (
                "push to github now",
                "push to GitHub now",
                &["word: github -> GitHub"],
            ),
            // ...unless the term is too short for a hotword
            (
                "call the api now",
                "call the API now",
                &["replace: api -> API"],
            ),
            // sound-alikes
            (
                "try deep sick flush now",
                "try DeepSeek Flash now",
                &["replace: deep sick flush -> DeepSeek Flash +DeepSeek Flash"],
            ),
            (
                "I like Pokemon a lot",
                "I like Puku a lot",
                &["replace: pokemon -> Puku +Puku"],
            ),
            (
                "ask estra about it",
                "ask Astra about it",
                &["replace: estra -> Astra +Astra"],
            ),
            // everyday words are tied to a neighbour
            (
                "run get commit now",
                "run git commit now",
                &["replace: get commit -> git commit"],
            ),
            (
                "my vice typing app",
                "my voice typing app",
                &["replace: vice typing -> voice typing"],
            ),
            (
                "ask cloud for it",
                "ask Claude for it",
                &["replace: ask cloud -> ask Claude +Claude"],
            ),
            (
                "open the g file",
                "open the zip file",
                &["replace: g file -> zip file"],
            ),
            (
                "Vice typing is on",
                "Voice typing is on",
                &["replace: vice typing -> voice typing"],
            ),
            // ...or refused
            ("I get it", "I git it", &["blocked: get -> git"]),
            (
                "take a cross it",
                "take across it",
                &["blocked: a cross -> across"],
            ),
            (
                "do it every day",
                "do it everyday",
                &["blocked: every day -> everyday"],
            ),
            ("it is on the", "it is in a", &["blocked: on the -> in a"]),
            (
                "we go a cross to it",
                "we go a class to it",
                &["blocked: cross -> class"],
            ),
            // numbers
            (
                "version 4.8 is out",
                "version 4.9 is out",
                &["blocked: 4.8 -> 4.9"],
            ),
            (
                "I have five cats",
                "I have nine cats",
                &["blocked: five -> nine"],
            ),
            // rewording is offered, not ticked
            (
                "a good morning walk",
                "a good evening walk",
                &["replace?: morning walk -> evening walk"],
            ),
            // two fixes at once, and the same one twice
            (
                "ask estra and deep seek then estra",
                "ask Astra and DeepSeek then Astra",
                &[
                    "replace: estra -> Astra +Astra",
                    "word: deep seek -> DeepSeek",
                ],
            ),
            // too much changed
            (
                "one big red house here",
                "some entirely different kind of thing here",
                &["blocked: one big red house -> some entirely different kind of thing"],
            ),
            // a sentence break inside the change
            (
                "use deep. seek now",
                "use DeepSeek now",
                &["blocked: deep seek -> DeepSeek"],
            ),
            ("", "", &[]),
        ];
        for (before, after, want) in cases {
            let got: Vec<String> = fixes(before, after, &bare()).iter().map(show).collect();
            assert_eq!(got, *want, "{before:?} → {after:?}");
        }
    }

    #[test]
    fn a_learned_fix_works_next_time_and_leaves_ordinary_words_alone() {
        // (before, after, a later dictation, what it becomes)
        let cases: &[(&str, &str, &str, &str)] = &[
            (
                "run get commit now",
                "run git commit now",
                "I get it, so get commit done",
                "I get it, so git commit done",
            ),
            (
                "ask estra about it",
                "ask Astra about it",
                "is estra there",
                "is Astra there",
            ),
            (
                "ask deep seek now",
                "ask DeepSeek now",
                "deep seek is a deep topic",
                "DeepSeek is a deep topic",
            ),
            (
                "open the g file",
                "open the zip file",
                "the g file and a g string",
                "the zip file and a g string",
            ),
        ];
        for (before, after, later, want) in cases {
            let mut s = bare();
            let found = fixes(before, after, &s);
            assert_eq!(found.len(), 1);
            apply(&mut s, &found[0]);
            assert!(s.validate().is_ok());
            assert_eq!(run_pipeline(later, &s.post_ctx()), *want);
            // learning it again proposes nothing that isn't there already
            apply(&mut s, &found[0]);
            assert!(s.dictionary.len() + s.vocabulary.len() <= 2, "{s:?}");
        }
    }

    #[test]
    fn learned_short_words_are_not_hotwords() {
        let mut s = bare();
        for (before, after) in [
            ("open the g file", "open the zip file"),
            ("run get commit now", "run git commit now"),
            ("call the api now", "call the API now"),
        ] {
            for f in fixes(before, after, &s) {
                apply(&mut s, &f);
            }
        }
        assert_eq!(s.dictionary.len(), 3);
        assert_eq!(s.hotwords(), Vec::<String>::new());
        for f in fixes("ask estra about it", "ask Astra about it", &s) {
            apply(&mut s, &f);
        }
        assert_eq!(s.hotwords(), ["Astra"]);
    }

    #[test]
    fn hotword_safe_table() {
        for (term, safe) in [
            ("zip", false),
            ("zip file", false),
            ("git", false),
            ("git commit", false),
            ("voice", false),
            ("API", false),
            ("Astra", true),
            ("Puku", true),
            ("JSON", true),
            ("Claude Code", true),
            ("DeepSeek", true),
            ("", false),
        ] {
            assert_eq!(hotword_safe(term), safe, "{term}");
        }
    }

    #[test]
    fn is_common_table() {
        for w in [
            "get", "Cloud", "branches", "merging", "stopped", "using", "stories", "don't", "it's",
            "quickly", "models", "I",
        ] {
            assert!(is_common(w), "{w}");
        }
        for w in [
            "estra",
            "opus",
            "kubernetes",
            "pokemon",
            "tauri",
            "redis",
            "opas",
        ] {
            assert!(!is_common(w), "{w}");
        }
    }

    #[test]
    fn rules_match_what_was_heard_not_what_was_shown() {
        // The built-in pack turned "cloud" into "Claude"; the user really meant the sky.
        let s = Settings::default();
        let raw = "the cloud model is white";
        let before = "the Claude model is white";
        let c = Correction {
            raw,
            before,
            after: "the cloud model is white",
        };
        let f = propose(&c, &s, &[]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].kind, FixKind::Blocked);
        assert!(f[0].note.contains("replacement rule"), "{}", f[0].note);

        // Post-processing moved the words: "um" is gone and "and and" is one "and".
        let c = Correction {
            raw: "um ask and and estra about it",
            before: "ask and estra about it",
            after: "ask and Astra about it",
        };
        let f = propose(&c, &bare(), &[]);
        assert_eq!(show(&f[0]), "replace: estra -> Astra +Astra");
    }

    #[test]
    fn a_word_the_app_knows_is_treated_as_everyday() {
        // "Opus" is often right: don't rewrite it everywhere.
        let f = fixes(
            "open Opus files now",
            "open Octopus files now",
            &Settings::default(),
        );
        assert_eq!(f.len(), 1);
        assert!(f[0].heard.contains(' '), "{:?}", f[0]);
    }

    #[test]
    fn counts_other_dictations_with_the_same_words() {
        let c = Correction {
            raw: "my vice typing app",
            before: "my vice typing app",
            after: "my voice typing app",
        };
        let others = ["Vice typing again".to_string(), "a vice".to_string()];
        assert_eq!(propose(&c, &bare(), &others)[0].seen_in, 1);
    }

    #[test]
    fn long_texts_are_quick() {
        let before = "please run get commit and then ask estra about it ".repeat(150);
        let after = before.replace("get", "git").replace("estra", "Astra");
        let t = std::time::Instant::now();
        let f = fixes(&before, &after, &Settings::default());
        assert_eq!(f.len(), 2);
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }
}
