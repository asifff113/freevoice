"""OpenAI Whisper large-v3-turbo via faster-whisper (CTranslate2).

Device "auto" tries the NVIDIA GPU first and falls back to CPU (int8) if CUDA libraries are missing.
For the GPU path: `uv sync --group gpu` installs cuBLAS + cuDNN for CTranslate2.
"""

from __future__ import annotations

import os
import sys
from pathlib import Path

from . import Engine, EngineUnavailable


def _add_nvidia_dll_dirs() -> None:
    """Make pip-installed nvidia-* DLLs findable on Windows (they live in site-packages/nvidia/*/bin)."""
    if sys.platform != "win32":
        return
    try:
        import nvidia  # namespace package from nvidia-cublas-cu12 / nvidia-cudnn-cu12
    except ImportError:
        return
    for base in nvidia.__path__:
        for bin_dir in Path(base).glob("*/bin"):
            os.add_dll_directory(str(bin_dir))
            os.environ["PATH"] = f"{bin_dir}{os.pathsep}{os.environ.get('PATH', '')}"


class WhisperTurboEngine(Engine):
    name = "whisper_turbo"

    def __init__(self, device: str = "auto", threads: int = 4, **_: object):
        self.device = device
        self.threads = threads
        self._model = None

    def load(self) -> None:
        try:
            from faster_whisper import WhisperModel
        except ImportError as e:
            raise EngineUnavailable("faster-whisper is not installed (uv sync)") from e
        _add_nvidia_dll_dirs()
        os.environ.setdefault("HF_HUB_DISABLE_SYMLINKS_WARNING", "1")  # harmless on Windows without dev mode

        attempts = []
        if self.device in ("auto", "cuda"):
            attempts.append(("cuda", "float16"))
        if self.device in ("auto", "cpu"):
            attempts.append(("cpu", "int8"))
        errors = []
        for device, compute in attempts:
            try:
                model = WhisperModel("large-v3-turbo", device=device, compute_type=compute, cpu_threads=self.threads)
                # CUDA problems (missing cuBLAS/cuDNN DLLs) often only show on first use: test now.
                import numpy as np

                list(model.transcribe(np.zeros(16000, dtype=np.float32), language="en")[0])
                self._model = model
                self.details = f"large-v3-turbo, faster-whisper, {device} {compute}, beam 5"
                return
            except Exception as e:  # noqa: BLE001 - any failure means: try the next device
                errors.append(f"{device}: {e}")
        raise EngineUnavailable("could not load Whisper: " + " | ".join(errors))

    def transcribe(self, wav_path: Path) -> str:
        assert self._model is not None, "call load() first"
        import soundfile as sf

        # Pass samples, not a path: faster-whisper's own decoder (PyAV) breaks with newer `av` versions.
        audio, sr = sf.read(wav_path, dtype="float32", always_2d=False)
        if sr != 16000:
            raise ValueError(f"{wav_path.name}: expected 16 kHz audio, got {sr} Hz")
        segments, _ = self._model.transcribe(
            audio,
            language="en",
            beam_size=5,
            condition_on_previous_text=False,
            vad_filter=False,
        )
        return " ".join(s.text.strip() for s in segments).strip()

    def close(self) -> None:
        self._model = None
