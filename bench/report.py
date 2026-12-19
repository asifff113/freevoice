"""Build results/latest.md from the newest result of every engine.

Engines are compared on the SAME recordings: only recordings that every engine finished are counted,
so one engine can't look better just because it skipped the hard files.

Usage:
  uv run report.py                                   rebuild latest.md from all results
  uv run report.py --engines parakeet_v2,manual:windows_voice_typing
  uv run report.py --make-manual-template windows_voice_typing
"""

from __future__ import annotations

import argparse
import csv
import json
import statistics
import sys
from collections import Counter
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path

from rich.console import Console
from rich.table import Table

from scoring import WerCounts, corpus_wer

HERE = Path(__file__).resolve().parent
RESULTS = HERE / "results"
SET_ORDER = ["ai_prompts", "tech_terms", "everyday", "free"]
WORST_N = 20
console = Console()


@dataclass
class EngineResult:
    name: str
    run: str
    meta: dict
    rows: list[dict]
    ok: dict[str, dict] = field(default_factory=dict)  # id -> row, status ok only

    def __post_init__(self) -> None:
        self.ok = {r["id"]: r for r in self.rows if r["status"] == "ok"}


def collect(results: Path, engines: set[str] | None = None) -> dict[str, EngineResult]:
    """Newest result per engine, scanning results/<run>/<engine>.json in run order."""
    found: dict[str, EngineResult] = {}
    for run_dir in sorted(p for p in results.iterdir() if p.is_dir() and p.name[:1].isdigit()):
        for meta_path in sorted(run_dir.glob("*.json")):
            meta = json.loads(meta_path.read_text(encoding="utf-8"))
            name = meta.get("engine", meta_path.stem)
            if engines and name not in engines:
                continue
            csv_path = meta_path.with_suffix(".csv")
            if not csv_path.exists():
                continue
            with csv_path.open(newline="", encoding="utf-8") as f:
                found[name] = EngineResult(name, run_dir.name, meta, list(csv.DictReader(f)))
    return found


@dataclass
class Summary:
    name: str
    files: int
    wer: float
    raw_wer: float
    term_acc: float | None
    terms_total: int
    rtf: float | None
    median_ms: float | None
    per_set: dict[str, float]
    missed: Counter
    worst: list[dict]


def summarize(res: EngineResult, ids: list[str]) -> Summary:
    rows = [res.ok[i] for i in ids]
    wer = corpus_wer([WerCounts(int(r["wer_errors"]), int(r["wer_words"])) for r in rows])
    raw = corpus_wer([WerCounts(int(r["raw_errors"]), int(r["raw_words"])) for r in rows])
    t_total = sum(int(r["terms_total"]) for r in rows)
    t_hit = sum(int(r["terms_hit"]) for r in rows)
    timed = res.meta.get("timed", True)
    audio_s = sum(float(r["duration_s"]) for r in rows)
    proc_s = sum(float(r["ms"]) for r in rows) / 1000
    per_set: dict[str, float] = {}
    for s in sorted({r["set"] for r in rows}, key=lambda s: (SET_ORDER.index(s) if s in SET_ORDER else 99, s)):
        sub = [r for r in rows if r["set"] == s]
        per_set[s] = corpus_wer([WerCounts(int(r["wer_errors"]), int(r["wer_words"])) for r in sub])
    missed = Counter(t for r in rows for t in r["missed_terms"].split("; ") if t)
    worst = sorted(rows, key=lambda r: (float(r["wer"]), float(r["raw_wer"])), reverse=True)[:WORST_N]
    return Summary(
        name=res.name,
        files=len(rows),
        wer=wer,
        raw_wer=raw,
        term_acc=t_hit / t_total if t_total else None,
        terms_total=t_total,
        rtf=proc_s / audio_s if timed and audio_s else None,
        median_ms=statistics.median(float(r["ms"]) for r in rows) if timed and rows else None,
        per_set=per_set,
        missed=missed,
        worst=[w for w in worst if float(w["wer"]) > 0 or float(w["raw_wer"]) > 0],
    )


def pct(x: float | None) -> str:
    return "n/a" if x is None else f"{x * 100:.1f}%"


def cell(text: str) -> str:
    return text.replace("|", "\\|").replace("\n", " ") or "*(empty)*"


def build_report(results: Path = RESULTS, engines: set[str] | None = None) -> Path | None:
    found = collect(results, engines) if results.exists() else {}
    with_ok = {n: r for n, r in found.items() if r.ok}
    empty = sorted(set(found) - set(with_ok))
    if not with_ok:
        console.print("[yellow]No results to report yet.")
        return None

    all_ids = set().union(*(r.ok.keys() for r in with_ok.values()))
    common = sorted(set.intersection(*(set(r.ok) for r in with_ok.values())))
    excluded = len(all_ids) - len(common)
    if not common:
        console.print("[red]The engines have no recording in common; use --engines to compare a subset.")
        return None
    sums = sorted((summarize(r, common) for r in with_ok.values()), key=lambda s: (s.wer, s.raw_wer))
    # every engine > 100% WER on a file almost always means the recording doesn't match its .txt
    suspect = [i for i in common if all(float(r.ok[i]["wer"]) > 1.0 for r in with_ok.values())]

    md: list[str] = [
        "# FreeVoice benchmark",
        "",
        f"Generated {datetime.now():%Y-%m-%d %H:%M}. "
        f"**{len(common)} recordings** compared, the ones every engine below finished."
        + (f" {excluded} recording(s) left out because not every engine has them." if excluded else ""),
        "",
    ]
    if suspect:
        md += [
            f"> **Check these recordings:** {', '.join(suspect)}. Every engine got more than 100% WER on them, which "
            "usually means the audio doesn't match the reference text (wrong take, free speech saved under a prompt "
            "id). They distort the totals. Re-record with `uv run record.py --only " + ",".join(suspect) + "`.",
            "",
        ]
    md += [
        "| # | Engine | WER | Raw WER | Term accuracy | RTF | Median latency |",
        "|---|---|---|---|---|---|---|",
    ]
    for i, s in enumerate(sums, 1):
        md.append(
            f"| {i} | {s.name} | **{pct(s.wer)}** | {pct(s.raw_wer)} | {pct(s.term_acc)} | "
            f"{'n/a' if s.rtf is None else f'{s.rtf:.3f}'} | "
            f"{'n/a' if s.median_ms is None else f'{s.median_ms:.0f} ms'} |"
        )
    sets = [st for st in SET_ORDER if any(st in s.per_set for s in sums)]
    sets += sorted({st for s in sums for st in s.per_set} - set(sets))
    md += [
        "",
        "- **WER**: word error rate, lower is better. Case, punctuation, fillers and number formats ignored.",
        "- **Raw WER**: what you'd see when dictating. Case and punctuation count.",
        f"- **Term accuracy**: tech terms from `terms.txt` spelled exactly right ({sums[0].terms_total} in this set).",
        "- **RTF**: processing time / audio length (0.05 = 1 s of audio in 50 ms). Latency is per recording,"
        " model already loaded. Cloud latency includes the network.",
        "",
        "## WER by prompt set",
        "",
        "| Engine | " + " | ".join(sets) + " |",
        "|---|" + "---|" * len(sets),
    ]
    for s in sums:
        md.append(f"| {s.name} | " + " | ".join(pct(s.per_set.get(st)) for st in sets) + " |")

    md += ["", "## Engines", "", "| Engine | Details | Run | Load time | Errors | Missing |", "|---|---|---|---|---|---|"]
    for s in sums:
        m = with_ok[s.name].meta
        md.append(
            f"| {s.name} | {cell(m.get('details', ''))} | {with_ok[s.name].run} | {m.get('load_s', 0)} s | "
            f"{m.get('errors', 0)} | {m.get('missing', 0)} |"
        )
    if empty:
        md += ["", "No usable results (all files failed or missing): " + ", ".join(empty)]

    md += ["", "## Most missed terms", ""]
    for s in sums:
        top = ", ".join(f"{t} ×{n}" for t, n in s.missed.most_common(12)) or "none"
        md.append(f"- **{s.name}**: {top}")

    md += ["", f"## Worst transcripts (up to {WORST_N} per engine)"]
    for s in sums:
        md += ["", f"### {s.name}", ""]
        if not s.worst:
            md.append("No errors.")
            continue
        md += ["| ID | WER | Reference | Transcript |", "|---|---|---|---|"]
        for r in s.worst:
            md.append(f"| {r['id']} | {pct(float(r['wer']))} | {cell(r['ref'])} | {cell(r['hyp'])} |")

    out = results / "latest.md"
    out.write_text("\n".join(md) + "\n", encoding="utf-8")

    table = Table(title=f"{len(common)} recordings")
    for col in ("Engine", "WER", "Raw WER", "Terms", "RTF", "Median"):
        table.add_column(col, justify="left" if col == "Engine" else "right")
    for s in sums:
        table.add_row(
            s.name, pct(s.wer), pct(s.raw_wer), pct(s.term_acc),
            "n/a" if s.rtf is None else f"{s.rtf:.3f}",
            "n/a" if s.median_ms is None else f"{s.median_ms:.0f} ms",
        )
    console.print(table)
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description="Build results/latest.md, or make a manual results sheet.")
    ap.add_argument("--engines", default="", help="only these engines")
    ap.add_argument("--results", default=str(RESULTS))
    ap.add_argument("--make-manual-template", metavar="NAME", help="create/extend results/manual/NAME.txt")
    ap.add_argument("--recordings", default=str(HERE / "recordings"))
    args = ap.parse_args()

    if args.make_manual_template:
        from dataset import load_recordings
        from engines.manual import make_sheet

        recs, _ = load_recordings(Path(args.recordings))
        if not recs:
            console.print("[red]No recordings yet. Record some with record.py first.")
            return 1
        path, added = make_sheet(args.make_manual_template, [(r.id, r.ref) for r in recs])
        console.print(f"{path}: {added} new block(s). Fill in the OUT: lines, then run:\n"
                      f"  uv run run.py --engines manual:{args.make_manual_template}")
        return 0

    engines = {e.strip() for e in args.engines.split(",") if e.strip()} or None
    path = build_report(Path(args.results), engines)
    if path:
        console.print(f"Report: {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
