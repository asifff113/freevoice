"""Hand-made results, for engines that can't be scripted (Windows Voice Typing, phone keyboards...).

Make the sheet:   uv run report.py --make-manual-template windows_voice_typing
Fill it in:       open results/manual/windows_voice_typing.txt, put the cursor after each "OUT:",
                  press Win+H and read the REF sentence aloud. Save.
Score it:         uv run run.py --engines manual:windows_voice_typing

Sheet format (one block per recording):
    ### tech_terms_001
    REF: I asked Claude Opus to review ...      (don't edit)
    OUT: what the engine typed

Blocks with an empty OUT are left out of the scoring.
"""

from __future__ import annotations

import re
from pathlib import Path

from . import Engine, EngineUnavailable, MissingOutput

MANUAL_DIR = Path(__file__).resolve().parent.parent / "results" / "manual"


def sheet_path(name: str) -> Path:
    return MANUAL_DIR / f"{name}.txt"


def parse_sheet(text: str) -> dict[str, str]:
    """{id: output} from a sheet. Multi-line outputs are joined with spaces."""
    outputs: dict[str, str] = {}
    current: str | None = None
    lines: list[str] = []
    in_out = False

    def flush() -> None:
        if current is not None:
            outputs[current] = " ".join(s.strip() for s in lines if s.strip())

    for line in text.splitlines():
        m = re.match(r"^###\s+(\S+)", line)
        if m:
            flush()
            current, lines, in_out = m.group(1), [], False
        elif line.startswith("OUT:"):
            in_out = True
            lines.append(line[4:])
        elif line.startswith("REF:"):
            in_out = False
        elif in_out:
            lines.append(line)
    flush()
    return outputs


def make_sheet(name: str, items: list[tuple[str, str]]) -> tuple[Path, int]:
    """Create or extend a sheet with (id, reference) items. Existing blocks are kept as they are."""
    path = sheet_path(name)
    path.parent.mkdir(parents=True, exist_ok=True)
    existing = parse_sheet(path.read_text(encoding="utf-8")) if path.exists() else {}
    new = [(i, ref) for i, ref in items if i not in existing]
    header = "" if path.exists() else (
        f"# Manual results for '{name}'. After each OUT: dictate the REF sentence with the engine you are\n"
        "# testing (Windows Voice Typing: Win+H). Don't edit the ### or REF: lines.\n\n"
    )
    blocks = "".join(f"### {i}\nREF: {ref}\nOUT: \n\n" for i, ref in new)
    with path.open("a", encoding="utf-8") as f:
        f.write(header + blocks)
    return path, len(new)


class ManualEngine(Engine):
    warmup = False
    timed = False

    def __init__(self, label: str):
        self.label = label
        self.name = f"manual:{label}"
        self.details = f"hand-made results from results/manual/{label}.txt (a separate live take, not the same audio)"
        self._outputs: dict[str, str] = {}

    def load(self) -> None:
        path = sheet_path(self.label)
        if not path.exists():
            raise EngineUnavailable(f"{path} not found; create it with: uv run report.py --make-manual-template {self.label}")
        self._outputs = {k: v for k, v in parse_sheet(path.read_text(encoding="utf-8")).items() if v}
        if not self._outputs:
            raise EngineUnavailable(f"{path} has no filled-in OUT: lines yet")

    def transcribe(self, wav_path: Path) -> str:
        out = self._outputs.get(wav_path.stem)
        if out is None:
            raise MissingOutput(wav_path.stem)
        return out
