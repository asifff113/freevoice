"""ElevenLabs Scribe (cloud). Only runs when ELEVENLABS_API_KEY is set. This uploads your recordings
to ElevenLabs. Latency here includes the network round trip.

Env vars:
  ELEVENLABS_API_KEY     required
  ELEVENLABS_STT_MODEL   optional, default scribe_v2
"""

from __future__ import annotations

import os
from pathlib import Path

import requests

from . import Engine, EngineUnavailable

URL = "https://api.elevenlabs.io/v1/speech-to-text"


class ElevenLabsEngine(Engine):
    name = "elevenlabs"
    warmup = False  # every call is billed

    def __init__(self, **_: object):
        self.model = os.environ.get("ELEVENLABS_STT_MODEL", "scribe_v2")
        self.details = f"{self.model}, cloud API"
        self._key = ""
        self._session: requests.Session | None = None

    def load(self) -> None:
        self._key = os.environ.get("ELEVENLABS_API_KEY", "")
        if not self._key:
            raise EngineUnavailable("set ELEVENLABS_API_KEY to include ElevenLabs Scribe")
        self._session = requests.Session()

    def transcribe(self, wav_path: Path) -> str:
        assert self._session is not None, "call load() first"
        with wav_path.open("rb") as f:
            r = self._session.post(
                URL,
                headers={"xi-api-key": self._key},
                data={"model_id": self.model, "language_code": "en", "tag_audio_events": "false"},
                files={"file": (wav_path.name, f, "audio/wav")},
                timeout=120,
            )
        if r.status_code == 401:
            raise EngineUnavailable("ElevenLabs rejected the API key (401)")
        if r.status_code >= 400:
            raise RuntimeError(f"ElevenLabs HTTP {r.status_code}: {r.text[:200]}")
        return str(r.json().get("text", "")).strip()

    def close(self) -> None:
        if self._session:
            self._session.close()
        self._session = None
