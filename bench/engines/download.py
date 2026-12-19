"""Download and unpack model archives into bench/models/ (once)."""

from __future__ import annotations

import shutil
import tarfile
from pathlib import Path

import requests
from rich.progress import BarColumn, DownloadColumn, Progress, TransferSpeedColumn

from . import MODELS_DIR


def fetch_archive(url: str, expect_dir: str) -> Path:
    """Download a .tar.bz2 from url and extract it into MODELS_DIR. Returns MODELS_DIR/expect_dir.

    Skips everything if the folder already exists. Downloads to a .part file and extracts into a
    temp folder first, so an interrupted run never leaves a half-finished model behind.
    """
    target = MODELS_DIR / expect_dir
    if target.exists():
        return target
    MODELS_DIR.mkdir(parents=True, exist_ok=True)
    archive = MODELS_DIR / (url.rsplit("/", 1)[-1] + ".part")

    with requests.get(url, stream=True, timeout=60) as r:
        r.raise_for_status()
        total = int(r.headers.get("content-length", 0)) or None
        with Progress(
            "[progress.description]{task.description}", BarColumn(), DownloadColumn(), TransferSpeedColumn()
        ) as progress:
            task = progress.add_task(f"Downloading {expect_dir}", total=total)
            with archive.open("wb") as f:
                for chunk in r.iter_content(chunk_size=1 << 20):
                    f.write(chunk)
                    progress.advance(task, len(chunk))

    tmp = MODELS_DIR / f"_extract_{expect_dir}"
    shutil.rmtree(tmp, ignore_errors=True)
    with tarfile.open(archive, "r:bz2") as tar:
        tar.extractall(tmp, filter="data")
    extracted = tmp / expect_dir
    if not extracted.exists():
        raise RuntimeError(f"archive did not contain folder {expect_dir}: {[p.name for p in tmp.iterdir()]}")
    extracted.rename(target)
    shutil.rmtree(tmp, ignore_errors=True)
    archive.unlink()
    return target
