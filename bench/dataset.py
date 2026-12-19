"""Load the recordings made by record.py: <id>.wav + <id>.txt pairs."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

import soundfile as sf


@dataclass(frozen=True)
class Recording:
    id: str
    set: str  # ai_prompts, tech_terms, everyday, free, ...
    wav: Path
    ref: str
    duration_s: float


def set_of(rec_id: str) -> str:
    return rec_id.rsplit("_", 1)[0] if "_" in rec_id else rec_id


def load_recordings(
    folder: Path,
    sets: set[str] | None = None,
    ids: set[str] | None = None,
    limit: int | None = None,
) -> tuple[list[Recording], list[str]]:
    """Returns (recordings, ids skipped because their .txt is missing or empty)."""
    recs: list[Recording] = []
    no_ref: list[str] = []
    for wav in sorted(folder.glob("*.wav")):
        rec_id = wav.stem
        if ids and rec_id not in ids:
            continue
        if sets and set_of(rec_id) not in sets:
            continue
        txt = wav.with_suffix(".txt")
        ref = " ".join(txt.read_text(encoding="utf-8").split()) if txt.exists() else ""
        if not ref:
            no_ref.append(rec_id)
            continue
        recs.append(Recording(rec_id, set_of(rec_id), wav, ref, round(sf.info(wav).duration, 3)))
    if limit:
        recs = recs[:limit]
    return recs, no_ref
