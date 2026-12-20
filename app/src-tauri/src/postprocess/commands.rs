//! Spoken punctuation and layout commands ("new line", "full stop", "question mark", ...) (T10).
//!
//! Guards against mid-sentence false triggers in literal prose ("the question mark operator",
//! "use a backtick character", "the comma in this list", "time period"). Text inside backticks
//! (`` `...` ``) is never touched.

use super::{mask_backticks, tokenize, Tok};

const MASK_OPEN: char = '\u{E000}';
const MASK_CLOSE: char = '\u{E001}';

const GUARD_BEFORE: &[&str] = &["a", "an", "the", "every", "any"];
const GUARD_AFTER: &[&str] = &["operator", "character", "key", "symbol", "mark", "in", "is"];
const PERIOD_COLLOCATIONS_BEFORE: &[&str] = &[
    "time", "grace", "trial", "pay", "billing", "notice", "waiting", "cooling", "holding",
    "return", "study", "class", "free", "lunch", "rest", "warm", "long", "short", "entire",
    "whole", "same", "brief", "this", "that", "first", "second", "third", "last", "next", "each",
    "no", "one",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CmdKind {
    Layout,
    Punctuation,
    IsolatedPunct,
}

#[derive(Debug, Clone, Copy)]
struct Command {
    words: &'static [&'static str],
    out: &'static str,
    kind: CmdKind,
    attach_left: bool,
    attach_right: bool,
    drop_trailing_punct: bool,
}

const COMMANDS: &[Command] = &[
    // Multi-word commands first.
    Command {
        words: &["new", "paragraph"],
        out: "\n\n",
        kind: CmdKind::Layout,
        attach_left: true,
        attach_right: true,
        drop_trailing_punct: true,
    },
    Command {
        words: &["new", "line"],
        out: "\n",
        kind: CmdKind::Layout,
        attach_left: true,
        attach_right: true,
        drop_trailing_punct: true,
    },
    Command {
        words: &["bullet", "point"],
        out: "\n- ",
        kind: CmdKind::Layout,
        attach_left: true,
        attach_right: true,
        drop_trailing_punct: true,
    },
    Command {
        words: &["full", "stop"],
        out: ".",
        kind: CmdKind::Punctuation,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: true,
    },
    Command {
        words: &["question", "mark"],
        out: "?",
        kind: CmdKind::Punctuation,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: true,
    },
    Command {
        words: &["exclamation", "mark"],
        out: "!",
        kind: CmdKind::Punctuation,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: true,
    },
    Command {
        words: &["exclamation", "point"],
        out: "!",
        kind: CmdKind::Punctuation,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: true,
    },
    Command {
        words: &["open", "quote"],
        out: "\"",
        kind: CmdKind::Punctuation,
        attach_left: false,
        attach_right: true,
        drop_trailing_punct: false,
    },
    Command {
        words: &["close", "quote"],
        out: "\"",
        kind: CmdKind::Punctuation,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: false,
    },
    Command {
        words: &["open", "parenthesis"],
        out: "(",
        kind: CmdKind::Punctuation,
        attach_left: false,
        attach_right: true,
        drop_trailing_punct: false,
    },
    Command {
        words: &["open", "bracket"],
        out: "(",
        kind: CmdKind::Punctuation,
        attach_left: false,
        attach_right: true,
        drop_trailing_punct: false,
    },
    Command {
        words: &["close", "parenthesis"],
        out: ")",
        kind: CmdKind::Punctuation,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: false,
    },
    Command {
        words: &["close", "bracket"],
        out: ")",
        kind: CmdKind::Punctuation,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: false,
    },
    // Single-word commands.
    Command {
        words: &["backtick"],
        out: "`",
        kind: CmdKind::Punctuation,
        attach_left: false,
        attach_right: false,
        drop_trailing_punct: false,
    },
    Command {
        words: &["comma"],
        out: ",",
        kind: CmdKind::IsolatedPunct,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: true,
    },
    Command {
        words: &["colon"],
        out: ":",
        kind: CmdKind::IsolatedPunct,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: true,
    },
    Command {
        words: &["period"],
        out: ".",
        kind: CmdKind::IsolatedPunct,
        attach_left: true,
        attach_right: false,
        drop_trailing_punct: true,
    },
];

fn is_masked(s: &str) -> bool {
    s.contains(MASK_OPEN) || s.contains(MASK_CLOSE)
}

fn is_pause_punct(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, ',' | '.' | ';' | ':' | '?' | '!'))
}

fn trim_trailing_horiz_ws(s: &mut String) {
    while s.ends_with(' ') || s.ends_with('\t') {
        s.pop();
    }
}

fn match_command(toks: &[Tok<'_>], i: usize, prev_was_cmd: bool) -> Option<&'static Command> {
    'outer: for cmd in COMMANDS {
        let n = cmd.words.len();
        if i + n > toks.len() {
            continue;
        }
        // Check words match, no masking, and no internal punctuation.
        for k in 0..n {
            let t = &toks[i + k];
            if is_masked(t.core)
                || !t.core.eq_ignore_ascii_case(cmd.words[k])
                || (k > 0 && !t.lead.is_empty())
                || (k + 1 < n && !t.trail.is_empty())
            {
                continue 'outer;
            }
        }
        let first = &toks[i];
        let last = &toks[i + n - 1];

        if cmd.kind != CmdKind::Layout {
            // Literal-prose guard on preceding word (when no pause punctuation separates them).
            if i > 0 && toks[i - 1].trail.is_empty() && first.lead.is_empty() {
                let prev_lower = toks[i - 1].core.to_lowercase();
                if GUARD_BEFORE.contains(&prev_lower.as_str()) {
                    continue;
                }
                if cmd.words == ["period"]
                    && PERIOD_COLLOCATIONS_BEFORE.contains(&prev_lower.as_str())
                {
                    continue;
                }
            }
            // Literal-prose guard on following word (when no pause punctuation separates them).
            if i + n < toks.len() && last.trail.is_empty() && toks[i + n].lead.is_empty() {
                let next_lower = toks[i + n].core.to_lowercase();
                if GUARD_AFTER.contains(&next_lower.as_str()) {
                    continue;
                }
            }
        }

        if cmd.kind == CmdKind::IsolatedPunct {
            let isolated_left = i == 0 || prev_was_cmd || is_pause_punct(toks[i - 1].trail);
            let isolated_right = i + n == toks.len() || is_pause_punct(last.trail);
            let at_end = i + n == toks.len();
            if !(isolated_left && isolated_right) && !at_end {
                continue;
            }
        }

        return Some(cmd);
    }
    None
}

/// Applies spoken punctuation and layout commands to `text`.
/// Text inside backticks is never touched.
pub fn apply(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let masked = mask_backticks(text);
    let (lead_ws, toks) = tokenize(&masked.text);
    if toks.is_empty() {
        return text.to_string();
    }

    let mut out = String::with_capacity(masked.text.len());
    out.push_str(lead_ws);
    let mut i = 0;
    let mut prev_was_cmd = false;

    while i < toks.len() {
        if let Some(cmd) = match_command(&toks, i, prev_was_cmd) {
            let n = cmd.words.len();
            let first = &toks[i];
            let last = &toks[i + n - 1];

            if cmd.attach_left {
                trim_trailing_horiz_ws(&mut out);
                // Avoid ",." or double identical punctuation when an isolated command follows a pause comma.
                if cmd.kind == CmdKind::IsolatedPunct && out.ends_with(',') && cmd.out == "," {
                    // keep single comma
                } else if matches!(cmd.out, "." | "?" | "!" | ":") && out.ends_with(',') {
                    out.pop();
                }
            }
            out.push_str(first.lead);
            // Don't double an already-emitted identical single-char punctuation.
            let skip_dup =
                cmd.kind == CmdKind::IsolatedPunct && cmd.out.len() == 1 && out.ends_with(cmd.out);
            if !skip_dup {
                out.push_str(cmd.out);
            }
            let kept_trail = if cmd.drop_trailing_punct {
                last.trail
                    .trim_start_matches([',', '.', ';', ':', '?', '!'])
            } else {
                last.trail
            };
            out.push_str(kept_trail);
            if !cmd.attach_right {
                out.push_str(last.space);
            }
            i += n;
            prev_was_cmd = true;
        } else {
            let t = &toks[i];
            out.push_str(t.lead);
            out.push_str(t.core);
            out.push_str(t.trail);
            out.push_str(t.space);
            i += 1;
            prev_was_cmd = false;
        }
    }

    masked.restore(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_table() {
        let cases: &[(&str, &str)] = &[
            // Layout commands
            ("hello new line world", "hello\nworld"),
            ("first new paragraph second", "first\n\nsecond"),
            (
                "items bullet point one bullet point two",
                "items\n- one\n- two",
            ),
            ("first new line, second", "first\nsecond"),
            // Punctuation commands
            ("hello full stop next", "hello. next"),
            ("how are you question mark", "how are you?"),
            ("wow exclamation mark", "wow!"),
            ("nice exclamation point", "nice!"),
            ("say open quote hi close quote", "say \"hi\""),
            ("foo open parenthesis bar close parenthesis", "foo (bar)"),
            ("foo open bracket bar close bracket", "foo (bar)"),
            ("wrap with backtick here", "wrap with ` here"),
            // Isolated comma / colon / period
            ("hello, comma, world", "hello, world"),
            ("hello, period.", "hello."),
            ("done, period", "done."),
            ("hello period", "hello."),
            ("options colon", "options:"),
            ("hello comma world", "hello comma world"),
            ("hello colon world", "hello colon world"),
            // Literal-prose guards
            ("the question mark operator", "the question mark operator"),
            ("use a backtick character", "use a backtick character"),
            ("the comma in this list", "the comma in this list"),
            ("time period", "time period"),
            ("what a long period", "what a long period"),
            ("every open bracket key", "every open bracket key"),
            ("an exclamation mark symbol", "an exclamation mark symbol"),
            ("any full stop is fine", "any full stop is fine"),
            // Backtick protection
            (
                "say `new line` and `full stop`",
                "say `new line` and `full stop`",
            ),
            ("run `question mark` now", "run `question mark` now"),
            // Case insensitivity
            ("Hello New Line World", "Hello\nWorld"),
            ("Stop FULL STOP", "Stop."),
            // Empty / passthrough
            ("", ""),
            ("plain text", "plain text"),
        ];
        for (input, want) in cases {
            assert_eq!(apply(input), *want, "input: {input:?}");
        }
    }
}
