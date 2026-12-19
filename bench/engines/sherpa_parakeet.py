"""NVIDIA Parakeet TDT 0.6B (v2 = English only, v3 = 25 European languages) via sherpa-onnx.

Uses the same int8 ONNX files the app will ship, so the score here is the score of the app's engine.
"""

from __future__ import annotations

from pathlib import Path

import soundfile as sf

from . import Engine, EngineUnavailable
from .download import fetch_archive

RELEASES = "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models"
MODELS = {
    "v2": "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8",
    "v3": "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8",
}


class ParakeetEngine(Engine):
    def __init__(self, version: str = "v2", threads: int = 4, **_: object):
        self.version = version
        self.threads = threads
        self.model_dir = MODELS[version]
        self.name = f"parakeet_{version}"
        self.details = f"{self.model_dir}, sherpa-onnx, CPU, {threads} threads"
        self._rec = None

    def load(self) -> None:
        try:
            import sherpa_onnx
        except ImportError as e:
            raise EngineUnavailable("sherpa-onnx is not installed (uv sync)") from e
        d = fetch_archive(f"{RELEASES}/{self.model_dir}.tar.bz2", self.model_dir)

        def pick(stem: str) -> str:
            found = sorted(d.glob(f"{stem}*.onnx"))
            if not found:
                raise EngineUnavailable(f"{stem}*.onnx not found in {d}")
            return str(found[0])

        self._rec = sherpa_onnx.OfflineRecognizer.from_transducer(
            encoder=pick("encoder"),
            decoder=pick("decoder"),
            joiner=pick("joiner"),
            tokens=str(d / "tokens.txt"),
            num_threads=self.threads,
            model_type="nemo_transducer",
            decoding_method="greedy_search",
        )

    def transcribe(self, wav_path: Path) -> str:
        assert self._rec is not None, "call load() first"
        samples, sr = sf.read(wav_path, dtype="float32", always_2d=False)
        stream = self._rec.create_stream()
        stream.accept_waveform(sr, samples)
        self._rec.decode_stream(stream)
        return stream.result.text.strip()

    def close(self) -> None:
        self._rec = None
