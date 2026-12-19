import pytest

from scoring import (
    WerCounts,
    corpus_wer,
    load_terms,
    normalize,
    raw_tokens,
    raw_wer_counts,
    term_accuracy,
    wer_counts,
)


@pytest.mark.parametrize(
    "a,b",
    [
        ("Hi Sarah, can we meet at 3 PM?", "hi sarah can we meet at three p.m."),
        ("I don't know.", "I do not know"),
        ("I'm late, let's go!", "I am late let us go"),
        ("It's fine, we can't.", "it is fine we cannot"),
        ("I am getting an error on line 42.", "I am getting an error on line forty two"),
        ("My flight lands at 7:45.", "my flight lands at seven forty five"),
        ("Our team grew from 4 people to 12 people.", "our team grew from four people to twelve people"),
        ("Um, so, uh, fix the test.", "so fix the test"),
        ("Fix  the\ttest", "fix the test"),
        ("Colour", "color"),
    ],
)
def test_normalize_equivalent(a, b):
    assert normalize(a) == normalize(b)


@pytest.mark.parametrize(
    "a,b",
    [
        ("Claude", "cloud"),
        ("pnpm", "p npm"),
        ("Fix the test.", "Fix the tests."),
    ],
)
def test_normalize_keeps_real_differences(a, b):
    assert normalize(a) != normalize(b)


def test_raw_tokens_keep_case_and_split_punctuation():
    assert raw_tokens("Deploy the Next.js app, don't wait!") == [
        "Deploy", "the", "Next.js", "app", ",", "don't", "wait", "!",
    ]
    assert raw_tokens("Port 3000 at 7:45 costs $249.99.") == [
        "Port", "3000", "at", "7:45", "costs", "$249.99", ".",
    ]
    assert raw_tokens("Use sherpa-onnx and the .env file") == [
        "Use", "sherpa-onnx", "and", "the", ".", "env", "file",
    ]


def test_wer_perfect_and_counts():
    assert wer_counts("Fix the failing test.", "fix the failing test").wer == 0.0
    c = wer_counts("fix the failing test", "fix a failing test now")
    assert (c.errors, c.ref_words) == (2, 4)


def test_raw_wer_counts_case_and_punctuation():
    assert raw_wer_counts("Fix the test.", "Fix the test.").wer == 0.0
    c = raw_wer_counts("Fix the test.", "fix the test")
    assert (c.errors, c.ref_words) == (2, 4)  # case of "Fix" + missing "."


def test_wer_empty_hypothesis_and_reference():
    assert wer_counts("fix the test", "").wer == 1.0
    assert wer_counts("", "").wer == 0.0
    assert wer_counts("", "hello").errors == 1


def test_corpus_wer_weights_by_length():
    assert corpus_wer([WerCounts(1, 10), WerCounts(1, 2)]) == pytest.approx(2 / 12)
    assert corpus_wer([]) == 0.0


def test_term_accuracy():
    terms = load_terms()
    r = term_accuracy(
        "Deploy the Next.js app to Vercel and push it to GitHub.",
        "deploy the next js app to vercel and push it to github.",
        terms,
    )
    assert (r.total, r.hits, r.missed) == (3, 2, ("Next.js",))


def test_term_accuracy_word_boundaries():
    terms = ["ONNX", "Rust", "sherpa-onnx", "GitHub", "GitHub Actions"]
    r = term_accuracy("Use sherpa-onnx, not trust.", "use Sherpa-ONNX, not trust.", terms)
    assert (r.total, r.hits) == (1, 1)
    r = term_accuracy("Add a GitHub Actions workflow.", "Add a GitHub actions workflow.", terms)
    assert (r.total, r.hits) == (2, 2)


def test_term_counted_per_occurrence():
    r = term_accuracy("Claude and Claude", "Claude and cloud", ["Claude"])
    assert (r.total, r.hits, r.missed) == (2, 1, ("Claude",))


def test_terms_file_loads_longest_first():
    terms = load_terms()
    assert "GitHub" in terms and "Claude" in terms
    assert terms.index("GitHub Actions") < terms.index("GitHub")
