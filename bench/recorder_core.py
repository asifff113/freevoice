"""Pure helpers for record.py: prompts, audio conversion, level checks, metadata.

Kept free of sound-device and keyboard code so it can be unit tested.
"""

from __future__ import annotations

import csv
import re
from dataclasses import dataclass
from pathlib import Path

import numpy as np
import soxr

TARGET_SR = 16_000
PROMPT_SETS = ("ai_prompts", "tech_terms", "everyday")
META_FIELDS = (
    "id",
    "prompt_file",
    "duration_s",
    "mic",
    "date",
    "peak_dbfs",
    "speech_rms_dbfs",
    "warnings",
)

# Level thresholds (dBFS)
CLIP_LEVEL = 0.99  # sample magnitude counted as clipped
CLIP_MAX_SAMPLES = 10  # more clipped samples than this -> warning
SPEECH_GATE_DBFS = -50.0  # 50 ms frames quieter than this count as silence
QUIET_DBFS = -35.0  # loud part of speech below this -> "too quiet"
FRAME_MS = 50


@dataclass(frozen=True)
class Prompt:
    id: str
    prompt_file: str
    text: str


def load_prompts(prompts_dir: Path, sets: tuple[str, ...] = PROMPT_SETS) -> list[Prompt]:
    """Read prompt files. One prompt per line; blank lines and lines starting with # are ignored.

    Ids are "<set>_<nnn>", numbered by position among real prompt lines, so only ever
    APPEND new prompts at the end of a file once you have started recording.
    """
    prompts: list[Prompt] = []
    for name in sets:
        path = prompts_dir / f"{name}.txt"
        if not path.exists():
            raise FileNotFoundError(f"Prompt file not found: {path}")
        n = 0
        for line in path.read_text(encoding="utf-8").splitlines():
            text = line.strip()
            if not text or text.startswith("#"):
                continue
            n += 1
            prompts.append(Prompt(id=f"{name}_{n:03d}", prompt_file=path.name, text=text))
    return prompts


def to_mono_16k(samples: np.ndarray, sample_rate: int) -> np.ndarray:
    """Any shape (n,) or (n, channels) float audio -> float32 mono at 16 kHz, clipped to [-1, 1]."""
    x = np.asarray(samples, dtype=np.float32)
    if x.ndim == 2:
        x = x.mean(axis=1)
    if x.size == 0:
        return x.astype(np.float32)
    if sample_rate != TARGET_SR:
        x = soxr.resample(x, sample_rate, TARGET_SR, quality="HQ")
    return np.clip(x, -1.0, 1.0).astype(np.float32)


def to_dbfs(value: float) -> float:
    return float(20.0 * np.log10(max(value, 1e-10)))


def block_levels(block: np.ndarray) -> tuple[float, float]:
    """(rms_dbfs, peak_dbfs) of one block, for the live meter."""
    if block.size == 0:
        return -100.0, -100.0
    x = block.astype(np.float32)
    return to_dbfs(float(np.sqrt(np.mean(x * x)))), to_dbfs(float(np.max(np.abs(x))))


@dataclass(frozen=True)
class LevelReport:
    duration_s: float
    peak_dbfs: float
    speech_rms_dbfs: float  # loud part of the speech (90th percentile of 50 ms frames above the gate)
    clipped_samples: int
    warnings: tuple[str, ...]


def analyze(samples: np.ndarray, sample_rate: int = TARGET_SR) -> LevelReport:
    """Check a finished mono recording for clipping, low volume and silence."""
    x = np.asarray(samples, dtype=np.float32)
    duration = x.size / sample_rate if sample_rate else 0.0
    if x.size == 0:
        return LevelReport(0.0, -100.0, -100.0, 0, ("empty recording",))

    peak = to_dbfs(float(np.max(np.abs(x))))
    clipped = int(np.count_nonzero(np.abs(x) >= CLIP_LEVEL))

    frame = max(1, sample_rate * FRAME_MS // 1000)
    n_frames = x.size // frame
    if n_frames:
        frames = x[: n_frames * frame].reshape(n_frames, frame)
        rms_db = 20.0 * np.log10(np.maximum(np.sqrt(np.mean(frames * frames, axis=1)), 1e-10))
        speech = rms_db[rms_db > SPEECH_GATE_DBFS]
    else:
        speech = np.array([], dtype=np.float32)
    speech_level = float(np.percentile(speech, 90)) if speech.size else -100.0

    warnings: list[str] = []
    if clipped > CLIP_MAX_SAMPLES:
        warnings.append(f"clipping ({clipped} samples): move back from the mic or lower input gain")
    if speech.size == 0:
        warnings.append("no speech detected")
    elif speech_level < QUIET_DBFS:
        warnings.append(f"too quiet (speech {speech_level:.0f} dBFS): speak up or raise input gain")
    if duration < 0.5:
        warnings.append("very short (< 0.5 s)")
    return LevelReport(round(duration, 2), round(peak, 1), round(speech_level, 1), clipped, tuple(warnings))


def next_free_id(out_dir: Path) -> str:
    """Next unused free_nnn id in out_dir."""
    used = [
        int(m.group(1))
        for p in out_dir.glob("free_*.wav")
        if (m := re.fullmatch(r"free_(\d+)", p.stem))
    ]
    return f"free_{(max(used) + 1 if used else 1):03d}"


def load_meta(path: Path) -> dict[str, dict[str, str]]:
    if not path.exists():
        return {}
    with path.open(newline="", encoding="utf-8") as f:
        return {row["id"]: row for row in csv.DictReader(f)}


def save_meta(path: Path, rows: dict[str, dict[str, str]]) -> None:
    """Write all rows sorted by id. Writes to a temp file first so a crash can't truncate it."""
    tmp = path.with_suffix(".csv.tmp")
    with tmp.open("w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, fieldnames=META_FIELDS, extrasaction="ignore")
        w.writeheader()
        for key in sorted(rows):
            w.writerow(rows[key])
    tmp.replace(path)


def load_id_list(path: Path) -> set[str]:
    if not path.exists():
        return set()
    return {line.strip() for line in path.read_text(encoding="utf-8").splitlines() if line.strip()}


def save_id_list(path: Path, ids: set[str]) -> None:
    path.write_text("".join(f"{i}\n" for i in sorted(ids)), encoding="utf-8")
