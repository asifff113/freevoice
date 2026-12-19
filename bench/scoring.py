"""Scoring: word error rate (normalized and raw) and tech-term accuracy.

normalized WER: the standard ASR metric. Case, punctuation, fillers (um, uh) and number formats are
    ignored ("3 PM" == "three p.m."), using Whisper's English normalizer (the one the Hugging Face
    Open ASR leaderboard uses), plus a few extra rules below.
raw WER: what you actually see when dictating. Case matters and punctuation marks count as words,
    so "next js" vs "Next.js" or a missing full stop are errors.
term accuracy: share of tech terms from terms.txt that came out spelled exactly right (case-insensitive).
"""

from __future__ import annotations

import re
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path

import jiwer
from whisper_normalizer.english import EnglishTextNormalizer

TERMS_FILE = Path(__file__).resolve().parent / "terms.txt"

_CONTRACTIONS = [
    (r"\bcan't\b", "can not"),
    (r"\bcannot\b", "can not"),
    (r"\bwon't\b", "will not"),
    (r"\bshan't\b", "shall not"),
    (r"\blet's\b", "let us"),
    (r"\b(it|that|what|there|here|who|where|how|he|she)'s\b", r"\1 is"),
    (r"n't\b", " not"),
    (r"'m\b", " am"),
    (r"'re\b", " are"),
    (r"'ll\b", " will"),
    (r"'ve\b", " have"),
    (r"'d\b", " would"),
]


@lru_cache(maxsize=1)
def _whisper_normalizer() -> EnglishTextNormalizer:
    return EnglishTextNormalizer()


def _pre_normalize(text: str) -> str:
    t = text.replace("\u2019", "'").replace("\u2018", "'")
    for pattern, repl in _CONTRACTIONS:
        t = re.sub(pattern, repl, t, flags=re.IGNORECASE)
    # times: "7:45" -> "745", which is what the normalizer makes of "seven forty five"
    t = re.sub(r"\b(\d{1,2}):(\d{2})\b", r"\1\2", t)
    # "p.m." / "p m" / "P.M." -> "pm"
    t = re.sub(r"\b([ap])\.?\s?m\b\.?", r"\1m", t, flags=re.IGNORECASE)
    return t


def normalize(text: str) -> str:
    """Text for normalized WER: lowercase words, no punctuation, numbers as digits."""
    return " ".join(_whisper_normalizer()(_pre_normalize(text)).split())


_TOKEN = re.compile(r"\$?\w+(?:[.'\-:/@]\w+)*%?|[^\w\s]")


def raw_tokens(text: str) -> list[str]:
    """Tokens for raw WER: words keep their case and inner punctuation (Next.js, don't, 3:45);
    other punctuation marks become separate tokens."""
    return _TOKEN.findall(text.replace("\u2019", "'").replace("\u2018", "'"))


@dataclass(frozen=True)
class WerCounts:
    errors: int  # substitutions + deletions + insertions
    ref_words: int

    @property
    def wer(self) -> float:
        return self.errors / self.ref_words if self.ref_words else 0.0


def _counts(ref_words: list[str], hyp_words: list[str]) -> WerCounts:
    if not ref_words:
        return WerCounts(len(hyp_words), 0)
    if not hyp_words:
        return WerCounts(len(ref_words), len(ref_words))
    out = jiwer.process_words(" ".join(ref_words), " ".join(hyp_words))
    return WerCounts(out.substitutions + out.deletions + out.insertions, len(ref_words))


def wer_counts(ref: str, hyp: str) -> WerCounts:
    return _counts(normalize(ref).split(), normalize(hyp).split())


def raw_wer_counts(ref: str, hyp: str) -> WerCounts:
    return _counts(raw_tokens(ref), raw_tokens(hyp))


def corpus_wer(counts: list[WerCounts]) -> float:
    """Corpus-level WER: total errors / total reference words (long clips weigh more, as they should)."""
    words = sum(c.ref_words for c in counts)
    return sum(c.errors for c in counts) / words if words else 0.0


# ---------------------------------------------------------------- terms


def load_terms(path: Path = TERMS_FILE) -> list[str]:
    terms = []
    for line in path.read_text(encoding="utf-8").splitlines():
        t = line.strip()
        if t and not t.startswith("#"):
            terms.append(t)
    # longest first, so "GitHub Actions" is reported before "GitHub"
    return sorted(set(terms), key=lambda s: (-len(s), s.lower()))


@lru_cache(maxsize=512)
def _term_pattern(term: str) -> re.Pattern[str]:
    # not part of a longer word; a trailing "." is allowed only when it ends a sentence
    return re.compile(rf"(?<![\w.\-]){re.escape(term)}(?![\w\-]|\.\w)", re.IGNORECASE)


@dataclass(frozen=True)
class TermResult:
    total: int
    hits: int
    missed: tuple[str, ...]


def term_accuracy(ref: str, hyp: str, terms: list[str]) -> TermResult:
    total = hits = 0
    missed: list[str] = []
    for term in terms:
        pat = _term_pattern(term)
        n_ref = len(pat.findall(ref))
        if not n_ref:
            continue
        n_hit = min(n_ref, len(pat.findall(hyp)))
        total += n_ref
        hits += n_hit
        missed.extend([term] * (n_ref - n_hit))
    return TermResult(total, hits, tuple(missed))
