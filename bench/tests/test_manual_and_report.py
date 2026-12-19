import csv
import json

from engines.manual import parse_sheet
from report import build_report
from run import CSV_FIELDS


def test_parse_sheet():
    text = (
        "# header\n\n"
        "### a_001\nREF: Fix the test.\nOUT: fix the test\n\n"
        "### a_002\nREF: Hello there.\nOUT: \n\n"
        "### a_003\nREF: Two lines.\nOUT: first line\nsecond line\n\n"
    )
    assert parse_sheet(text) == {"a_001": "fix the test", "a_002": "", "a_003": "first line second line"}


def _write_run(results, run, engine, rows, timed=True):
    d = results / run
    d.mkdir(parents=True, exist_ok=True)
    stem = engine.replace(":", "-")
    with (d / f"{stem}.csv").open("w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=CSV_FIELDS)
        w.writeheader()
        for r in rows:
            w.writerow(r)
    (d / f"{stem}.json").write_text(json.dumps({"engine": engine, "details": "x", "timed": timed}), encoding="utf-8")


def _row(rec_id, errors, words, status="ok", missed=""):
    return {
        "id": rec_id, "set": rec_id.rsplit("_", 1)[0], "duration_s": "2.0", "ms": "100", "status": status,
        "error": "", "ref": "ref text", "hyp": "hyp text", "wer": f"{errors / words:.4f}", "wer_errors": errors,
        "wer_words": words, "raw_wer": f"{errors / words:.4f}", "raw_errors": errors, "raw_words": words,
        "terms_total": 1, "terms_hit": 0 if missed else 1, "missed_terms": missed,
    }


def test_report_compares_only_common_recordings_and_uses_newest_run(tmp_path):
    _write_run(tmp_path, "2026-01-01_000000", "good", [_row("a_001", 5, 10)])  # older, replaced below
    _write_run(tmp_path, "2026-01-02_000000", "good", [_row("a_001", 0, 10), _row("a_002", 0, 10)])
    _write_run(
        tmp_path, "2026-01-02_000000", "manual:win",
        [_row("a_001", 2, 10, missed="Claude"), _row("a_002", 0, 10, status="missing")], timed=False,
    )
    out = build_report(tmp_path)
    text = out.read_text(encoding="utf-8")
    assert "**1 recordings**" in text and "1 recording(s) left out" in text
    lines = [line for line in text.splitlines() if line.startswith("| 1 |") or line.startswith("| 2 |")]
    assert lines[0].startswith("| 1 | good | **0.0%**")
    assert lines[1].startswith("| 2 | manual:win | **20.0%**") and "n/a" in lines[1]
    assert "Claude ×1" in text


def test_report_with_no_results(tmp_path):
    assert build_report(tmp_path) is None
