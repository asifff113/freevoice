"""NVIDIA Canary-Qwen 2.5B (CC-BY-4.0) via NVIDIA NeMo. Needs the NVIDIA GPU.

Not installed by default: NeMo is large and hard to install on native Windows (WSL2 is easier).
  pip install "nemo_toolkit[asr] @ git+https://github.com/NVIDIA/NeMo.git"

Status: written from the model card, not yet run on this machine.
"""

from __future__ import annotations

from pathlib import Path

from . import Engine, EngineUnavailable

MODEL_ID = "nvidia/canary-qwen-2.5b"


class CanaryQwenEngine(Engine):
    name = "canary_qwen"
    details = f"{MODEL_ID}, NeMo SALM, CUDA"

    def __init__(self, **_: object):
        self._model = None

    def load(self) -> None:
        try:
            from nemo.collections.speechlm2.models import SALM
        except ImportError as e:
            raise EngineUnavailable(f"NVIDIA NeMo is not installed ({e}); see engines/canary_qwen.py") from e
        self._model = SALM.from_pretrained(MODEL_ID).eval().to("cuda")

    def transcribe(self, wav_path: Path) -> str:
        assert self._model is not None, "call load() first"
        m = self._model
        prompt = [{"role": "user", "content": f"Transcribe the following: {m.audio_locator_tag}", "audio": [str(wav_path)]}]
        answer_ids = m.generate(prompts=[prompt], max_new_tokens=256)
        return str(m.tokenizer.ids_to_text(answer_ids[0].cpu())).strip()

    def close(self) -> None:
        self._model = None
