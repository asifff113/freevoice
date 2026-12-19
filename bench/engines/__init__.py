"""Speech-to-text engines for the benchmark. Every engine has the same small interface.

Add an engine: create a module here with a class that subclasses Engine, then add it to REGISTRY.
"""

from __future__ import annotations

import importlib
from pathlib import Path

MODELS_DIR = Path(__file__).resolve().parent.parent / "models"


class EngineUnavailable(Exception):
    """The engine can't run here (missing package, API key, GPU...). The run skips it and goes on."""


class MissingOutput(Exception):
    """No output for this file (manual engines). The file is left out, not counted as an error."""


class Engine:
    name: str = "base"
    details: str = ""  # shown in the report: model, device, settings
    warmup: bool = True  # run one untimed call before timing (off for paid/cloud and manual engines)
    timed: bool = True  # False when latency isn't comparable (manual results)

    def load(self) -> None:
        """Load models / check keys. Raise EngineUnavailable to skip the engine."""

    def transcribe(self, wav_path: Path) -> str:
        raise NotImplementedError

    def close(self) -> None:
        """Free memory before the next engine loads."""


# name -> (module, class, constructor kwargs)
REGISTRY: dict[str, tuple[str, str, dict]] = {
    "parakeet_v2": ("sherpa_parakeet", "ParakeetEngine", {"version": "v2"}),
    "parakeet_v3": ("sherpa_parakeet", "ParakeetEngine", {"version": "v3"}),
    "whisper_turbo": ("whisper_turbo", "WhisperTurboEngine", {}),
    "qwen3_asr": ("qwen3_asr", "Qwen3AsrEngine", {}),
    "canary_qwen": ("canary_qwen", "CanaryQwenEngine", {}),
    "elevenlabs": ("elevenlabs", "ElevenLabsEngine", {}),
}


def engine_names() -> list[str]:
    return [*REGISTRY, "manual:<name>"]


def create(name: str, **options: object) -> Engine:
    """Build an engine by name. "manual:<name>" reads hand-made results (e.g. manual:windows_voice_typing)."""
    if name.startswith("manual:"):
        from .manual import ManualEngine

        return ManualEngine(name.split(":", 1)[1])
    if name not in REGISTRY:
        raise EngineUnavailable(f"unknown engine '{name}'. Known: {', '.join(engine_names())}")
    module, cls, kwargs = REGISTRY[name]
    try:
        mod = importlib.import_module(f".{module}", __name__)
    except ImportError as e:
        raise EngineUnavailable(f"missing Python package: {e}") from e
    return getattr(mod, cls)(**kwargs, **options)
