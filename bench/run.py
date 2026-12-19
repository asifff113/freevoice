"""Run speech-to-text engines on your recordings and score them.

Usage:
  uv run run.py --engines parakeet_v2,whisper_turbo
  uv run run.py --engines parakeet_v2 --sets tech_terms --limit 10      quick check
  uv run run.py --engines manual:windows_voice_typing                   hand-made results
  uv run run.py --list                                                  show engines

Each run writes results/<date_time>/<engine>.csv (one row per recording) and <engine>.json, then
rebuilds results/latest.md from the newest result of every engine (see report.py).
"""

from __future__ import annotations

import argparse
import csv
import gc
import json
import statistics
import sys
import time
from datetime import datetime
from pathlib import Path

from rich.console import Console
from rich.progress import BarColumn, MofNCompleteColumn, Progress, TimeRemainingColumn

import report
from dataset import Recording, load_recordings
from engines import Engine, EngineUnavailable, MissingOutput, create, engine_names
from scoring import load_terms, raw_wer_counts, term_accuracy, wer_counts

HERE = Path(__file__).resolve().parent
RESULTS = HERE / "results"
console = Console()

CSV_FIELDS = [
    "id", "set", "duration_s", "ms", "status", "error", "ref", "hyp",
    "wer", "wer_errors", "wer_words", "raw_wer", "raw_errors", "raw_words",
    "terms_total", "terms_hit", "missed_terms",
]


def file_stem(engine_name: str) -> str:
    """Engine name -> file name (Windows doesn't allow ':' in file names)."""
    return engine_name.replace(":", "-")


def score_row(rec: Recording, hyp: str, ms: float, status: str, error: str, terms: list[str]) -> dict:
    row = {
        "id": rec.id, "set": rec.set, "duration_s": f"{rec.duration_s:.3f}", "ms": f"{ms:.1f}",
        "status": status, "error": error, "ref": rec.ref, "hyp": hyp,
    }
    if status == "ok":
        w, r, t = wer_counts(rec.ref, hyp), raw_wer_counts(rec.ref, hyp), term_accuracy(rec.ref, hyp, terms)
        row |= {
            "wer": f"{w.wer:.4f}", "wer_errors": w.errors, "wer_words": w.ref_words,
            "raw_wer": f"{r.wer:.4f}", "raw_errors": r.errors, "raw_words": r.ref_words,
            "terms_total": t.total, "terms_hit": t.hits, "missed_terms": "; ".join(t.missed),
        }
    return row


def run_engine(name: str, recs: list[Recording], run_dir: Path, terms: list[str], args: argparse.Namespace) -> str | None:
    """Run one engine. Returns None on success or the reason it was skipped."""
    console.rule(f"[bold]{name}")
    try:
        engine: Engine = create(name, threads=args.threads, device=args.device)
        t0 = time.perf_counter()
        engine.load()
        load_s = time.perf_counter() - t0
    except EngineUnavailable as e:
        return str(e)
    except Exception as e:  # noqa: BLE001 - report and continue with the next engine
        return f"failed to load: {type(e).__name__}: {e}"
    console.print(f"Loaded in {load_s:.1f} s: {engine.details}")

    if engine.warmup and recs:  # first call often initialises things; don't count it
        try:
            engine.transcribe(recs[0].wav)
        except Exception:  # noqa: BLE001 - the real call below reports it
            pass

    rows: list[dict] = []
    abort = None
    with Progress("{task.description}", BarColumn(), MofNCompleteColumn(), TimeRemainingColumn(), console=console) as prog:
        task = prog.add_task(name, total=len(recs))
        for rec in recs:
            hyp, status, error = "", "ok", ""
            t = time.perf_counter()
            try:
                hyp = engine.transcribe(rec.wav)
            except MissingOutput:
                status = "missing"
            except EngineUnavailable as e:
                abort = str(e)
                break
            except Exception as e:  # noqa: BLE001 - one bad file must not stop the run
                status, error = "error", f"{type(e).__name__}: {e}"
            ms = (time.perf_counter() - t) * 1000
            rows.append(score_row(rec, hyp, ms, status, error, terms))
            prog.advance(task)
    details = engine.details
    timed = engine.timed
    engine.close()
    del engine
    gc.collect()
    if abort:
        return abort

    stem = file_stem(name)
    with (run_dir / f"{stem}.csv").open("w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=CSV_FIELDS)
        w.writeheader()
        w.writerows(rows)
    ok = [r for r in rows if r["status"] == "ok"]
    meta = {
        "engine": name,
        "details": details,
        "load_s": round(load_s, 2),
        "files": len(rows),
        "ok": len(ok),
        "errors": sum(r["status"] == "error" for r in rows),
        "missing": sum(r["status"] == "missing" for r in rows),
        "timed": timed,
        "date": datetime.now().isoformat(timespec="seconds"),
    }
    (run_dir / f"{stem}.json").write_text(json.dumps(meta, indent=2), encoding="utf-8")

    if ok:
        med = statistics.median(float(r["ms"]) for r in ok)
        console.print(f"{len(ok)} ok, {meta['errors']} errors, {meta['missing']} missing, median {med:.0f} ms/file")
    for r in rows:
        if r["status"] == "error":
            console.print(f"  [red]{r['id']}: {r['error']}")
    return None


def parse_args() -> argparse.Namespace:
    ap = argparse.ArgumentParser(description="Score speech-to-text engines on your recordings.")
    ap.add_argument("--engines", default="", help="comma list, e.g. parakeet_v2,whisper_turbo")
    ap.add_argument("--recordings", default=str(HERE / "recordings"), help="folder with <id>.wav + <id>.txt")
    ap.add_argument("--sets", default="", help="only these sets, e.g. tech_terms,everyday")
    ap.add_argument("--ids", default="", help="only these recording ids")
    ap.add_argument("--limit", type=int, default=0, help="only the first N recordings")
    ap.add_argument("--threads", type=int, default=4, help="CPU threads for local engines (app default: 4)")
    ap.add_argument("--device", default="auto", choices=["auto", "cpu", "cuda"], help="for GPU-capable engines")
    ap.add_argument("--results", default=str(RESULTS), help="results folder")
    ap.add_argument("--list", action="store_true", help="list engines and exit")
    return ap.parse_args()


def main() -> int:
    args = parse_args()
    if args.list or not args.engines:
        console.print("Engines: " + ", ".join(engine_names()))
        if not args.list:
            console.print("[red]Pass --engines, e.g. --engines parakeet_v2,whisper_turbo")
            return 2
        return 0

    split = lambda s: {x.strip() for x in s.split(",") if x.strip()}  # noqa: E731
    recs, no_ref = load_recordings(Path(args.recordings), split(args.sets) or None, split(args.ids) or None, args.limit or None)
    if no_ref:
        console.print(f"[yellow]Skipping {len(no_ref)} recording(s) with an empty .txt reference: {', '.join(no_ref[:10])}"
                      + (" ..." if len(no_ref) > 10 else ""))
    if not recs:
        console.print(f"[red]No recordings with reference text found in {args.recordings}. Record some with record.py first.")
        return 1
    total_audio = sum(r.duration_s for r in recs)
    console.print(f"{len(recs)} recordings, {total_audio / 60:.1f} min of audio")

    results = Path(args.results)
    run_dir = results / datetime.now().strftime("%Y-%m-%d_%H%M%S")
    run_dir.mkdir(parents=True, exist_ok=True)
    terms = load_terms()

    skipped: dict[str, str] = {}
    for name in [e.strip() for e in args.engines.split(",") if e.strip()]:
        reason = run_engine(name, recs, run_dir, terms, args)
        if reason:
            skipped[name] = reason
            console.print(f"[yellow]Skipped {name}: {reason}")

    if not any(run_dir.iterdir()):
        run_dir.rmdir()
    if skipped:
        console.rule("[yellow]Skipped engines")
        for name, reason in skipped.items():
            console.print(f"[yellow]{name}[/]: {reason}")

    path = report.build_report(results)
    if path:
        console.print(f"\nReport: {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
