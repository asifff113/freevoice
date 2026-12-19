"""Qwen3-ASR 1.7B (Apache 2.0) via the official `qwen-asr` package. Needs the NVIDIA GPU.

Not installed by default (it pulls PyTorch, ~3 GB, plus a ~4 GB model). To include it in a run:

  uv run --with qwen-asr --with torch --index https://download.pytorch.org/whl/cu128 \
      --index-strategy unsafe-best-match run.py --engines qwen3_asr

Status: written from the official README, not yet run on this machine.
"""

from __future__ import annotations

from pathlib import Path

from . import Engine, EngineUnavailable

MODEL_ID = "Qwen/Qwen3-ASR-1.7B"
HINT = "install with: uv run --with qwen-asr --with torch ... (see engines/qwen3_asr.py)"


class Qwen3AsrEngine(Engine):
    name = "qwen3_asr"
    details = f"{MODEL_ID}, transformers backend, CUDA bf16"

    def __init__(self, **_: object):
        self._model = None

    def load(self) -> None:
        try:
            import torch
            from qwen_asr import Qwen3ASRModel
        except ImportError as e:
            raise EngineUnavailable(f"{e}; {HINT}") from e
        if not torch.cuda.is_available():
            raise EngineUnavailable("PyTorch can't see a CUDA GPU (CPU-only torch installed?); " + HINT)
        self._model = Qwen3ASRModel.from_pretrained(
            MODEL_ID, dtype=torch.bfloat16, device_map="cuda:0", max_new_tokens=512
        )

    def transcribe(self, wav_path: Path) -> str:
        assert self._model is not None, "call load() first"
        results = self._model.transcribe(audio=str(wav_path), language="English")
        return str(results[0].text).strip()

    def close(self) -> None:
        self._model = None
        try:
            import torch

            torch.cuda.empty_cache()
        except ImportError:
            pass
