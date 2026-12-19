"""Record your own speech-to-text test set.

Shows one prompt at a time, records you reading it and saves:
  recordings/<id>.wav   16 kHz, mono, 16-bit PCM
  recordings/<id>.txt   the reference text (what the transcript SHOULD be)
  recordings/meta.csv   one row per recording

Usage:
  uv run record.py                      record all prompts you haven't recorded yet
  uv run record.py --sets tech_terms    only one prompt file
  uv run record.py --only ai_prompts_007,tech_terms_003   re-record specific ids
  uv run record.py --retry-skipped      also offer prompts you skipped before
  uv run record.py --free               free speech, no prompt (write the .txt yourself afterwards)
  uv run record.py --list-devices       show microphones
  uv run record.py --device "Headset"   pick a mic by number or part of its name
"""

from __future__ import annotations

import argparse
import queue
import sys
import threading
import time
from collections import deque
from datetime import datetime
from pathlib import Path

import numpy as np
import sounddevice as sd
import soundfile as sf
from rich.console import Console, Group
from rich.live import Live
from rich.panel import Panel
from rich.text import Text

from recorder_core import (
    PROMPT_SETS,
    TARGET_SR,
    LevelReport,
    Prompt,
    analyze,
    block_levels,
    load_id_list,
    load_meta,
    load_prompts,
    next_free_id,
    save_id_list,
    save_meta,
    to_mono_16k,
)

HERE = Path(__file__).resolve().parent
console = Console()

PREROLL_S = 0.3  # audio kept from just before you press Enter, so the first word is never cut
POSTROLL_S = 0.3  # keep recording this long after you press Enter to stop
MAX_RECORDING_S = 180

# ---------------------------------------------------------------- keyboard

if sys.platform == "win32":
    import msvcrt

    def read_key() -> str:
        ch = msvcrt.getwch()
        if ch in ("\x00", "\xe0"):  # arrow / function keys: ignore
            msvcrt.getwch()
            return ""
        return _name(ch)

    def key_waiting() -> bool:
        return msvcrt.kbhit()

else:  # macOS / Linux fallback
    import select
    import termios
    import tty

    def read_key() -> str:
        fd = sys.stdin.fileno()
        old = termios.tcgetattr(fd)
        try:
            tty.setcbreak(fd)
            return _name(sys.stdin.read(1))
        finally:
            termios.tcsetattr(fd, termios.TCSADRAIN, old)

    def key_waiting() -> bool:
        return bool(select.select([sys.stdin], [], [], 0)[0])


def _name(ch: str) -> str:
    if ch in ("\r", "\n"):
        return "enter"
    if ch == "\x1b":
        return "esc"
    if ch == "\x03":
        return "ctrl+c"
    return ch.lower()


def wait_for(keys: set[str]) -> str:
    while True:
        k = read_key()
        if k == "ctrl+c":
            raise KeyboardInterrupt
        if k in keys:
            return k


# ---------------------------------------------------------------- audio


class Recorder:
    """Keeps the mic stream open for the whole session, so recording starts instantly."""

    def __init__(self, device: int | str | None):
        info = sd.query_devices(device, "input")
        self.device = info["index"]
        self.sample_rate = int(info["default_samplerate"])
        hostapi = sd.query_hostapis(info["hostapi"])["name"]
        self.mic_name = f"{info['name']} ({hostapi})"
        block = max(1, int(self.sample_rate * 0.02))
        self._preroll: deque[np.ndarray] = deque(maxlen=max(1, int(PREROLL_S / 0.02)))
        self._chunks: queue.Queue[np.ndarray] = queue.Queue()
        self._recording = False
        self._lock = threading.Lock()
        self.rms_dbfs = -100.0
        self.peak_dbfs = -100.0
        self.overflows = 0
        self._stream = sd.InputStream(
            device=self.device,
            samplerate=self.sample_rate,
            channels=1,
            dtype="float32",
            blocksize=block,
            callback=self._callback,
        )

    def __enter__(self) -> Recorder:
        self._stream.start()
        return self

    def __exit__(self, *exc: object) -> None:
        self._stream.stop()
        self._stream.close()

    def _callback(self, indata: np.ndarray, frames: int, t: object, status: sd.CallbackFlags) -> None:
        if status.input_overflow:
            self.overflows += 1
        block = indata[:, 0].copy()
        self.rms_dbfs, self.peak_dbfs = block_levels(block)
        with self._lock:
            if self._recording:
                self._chunks.put(block)
            else:
                self._preroll.append(block)

    def start(self) -> None:
        with self._lock:
            for b in self._preroll:
                self._chunks.put(b)
            self._preroll.clear()
            self.overflows = 0
            self._recording = True

    def stop(self, keep: bool = True) -> np.ndarray | None:
        if keep:
            time.sleep(POSTROLL_S)
        with self._lock:
            self._recording = False
        chunks: list[np.ndarray] = []
        while not self._chunks.empty():
            chunks.append(self._chunks.get_nowait())
        if not keep or not chunks:
            return None
        return to_mono_16k(np.concatenate(chunks), self.sample_rate)


def meter(rec: Recorder, started: float) -> Panel:
    width = 40
    level = min(max((rec.rms_dbfs + 60.0) / 60.0, 0.0), 1.0)  # -60..0 dBFS
    filled = int(level * width)
    color = "red" if rec.peak_dbfs > -1.0 else ("yellow" if rec.rms_dbfs < -45 else "green")
    bar = Text("█" * filled, style=color) + Text("░" * (width - filled), style="grey37")
    info = Text(f"  {time.monotonic() - started:5.1f} s   {rec.rms_dbfs:6.1f} dBFS")
    if rec.peak_dbfs > -1.0:
        info.append("   CLIPPING", style="bold red")
    hint = Text("Enter = stop    Esc = cancel", style="dim")
    return Panel(Group(bar + info, hint), title="[bold red]● Recording", border_style="red")


def record_once(rec: Recorder) -> np.ndarray | None:
    """Record until Enter (keep) or Esc (cancel). Returns 16 kHz mono audio or None."""
    rec.start()
    started = time.monotonic()
    with Live(meter(rec, started), console=console, refresh_per_second=20, transient=True) as live:
        while True:
            time.sleep(0.05)
            live.update(meter(rec, started))
            if time.monotonic() - started > MAX_RECORDING_S:
                console.print(f"[yellow]Stopped automatically after {MAX_RECORDING_S} s.")
                return rec.stop()
            if key_waiting():
                k = read_key()
                if k == "enter":
                    return rec.stop()
                if k in ("esc", "ctrl+c"):
                    rec.stop(keep=False)
                    if k == "ctrl+c":
                        raise KeyboardInterrupt
                    return None


def show_report(r: LevelReport, overflows: int) -> None:
    line = f"{r.duration_s:.1f} s   peak {r.peak_dbfs:.1f} dBFS   speech {r.speech_rms_dbfs:.1f} dBFS"
    if not r.warnings and not overflows:
        console.print(f"[green]✓[/] {line}")
        return
    console.print(f"[yellow]![/] {line}")
    for w in r.warnings:
        console.print(f"  [yellow]⚠ {w}")
    if overflows:
        console.print(f"  [yellow]⚠ {overflows} audio buffer overflows (audio may have gaps): redo recommended")


# ---------------------------------------------------------------- session


class Session:
    def __init__(self, out_dir: Path, rec: Recorder):
        self.out = out_dir
        self.rec = rec
        self.meta_path = out_dir / "meta.csv"
        self.skipped_path = out_dir / "skipped.txt"
        self.meta = load_meta(self.meta_path)
        self.skipped = load_id_list(self.skipped_path)

    def save(self, rec_id: str, prompt_file: str, text: str, audio: np.ndarray, report: LevelReport) -> None:
        sf.write(self.out / f"{rec_id}.wav", audio, TARGET_SR, subtype="PCM_16")
        (self.out / f"{rec_id}.txt").write_text(text + ("\n" if text else ""), encoding="utf-8")
        self.meta[rec_id] = {
            "id": rec_id,
            "prompt_file": prompt_file,
            "duration_s": f"{report.duration_s:.2f}",
            "mic": self.rec.mic_name,
            "date": datetime.now().isoformat(timespec="seconds"),
            "peak_dbfs": f"{report.peak_dbfs:.1f}",
            "speech_rms_dbfs": f"{report.speech_rms_dbfs:.1f}",
            "warnings": "; ".join(report.warnings),
        }
        save_meta(self.meta_path, self.meta)
        if rec_id in self.skipped:
            self.skipped.discard(rec_id)
            save_id_list(self.skipped_path, self.skipped)

    def skip(self, rec_id: str) -> None:
        self.skipped.add(rec_id)
        save_id_list(self.skipped_path, self.skipped)

    def take(self, rec_id: str, prompt_file: str, text: str, header: str) -> str:
        """Record one item. Returns 'saved', 'skipped' or 'quit'."""
        while True:
            console.print()
            body = Text(text, style="bold") if text else Text("Free speech: say anything, in your normal style.")
            console.print(Panel(body, title=header, border_style="cyan", padding=(1, 2)))
            console.print("[dim]Enter = start recording    S = skip    Q = quit")
            k = wait_for({"enter", "s", "q"})
            if k == "q":
                return "quit"
            if k == "s":
                if text:
                    self.skip(rec_id)
                return "skipped"

            audio = record_once(self.rec)
            if audio is None:
                console.print("[dim]Cancelled.")
                continue
            report = analyze(audio)
            show_report(report, self.rec.overflows)

            while True:
                console.print("[dim]Enter = save & next    R = redo    P = play back    S = skip    Q = quit without saving")
                k = wait_for({"enter", "r", "p", "s", "q"})
                if k == "p":
                    sd.play(audio, TARGET_SR)
                    sd.wait()
                    continue
                break
            if k == "r":
                continue
            if k == "q":
                return "quit"
            if k == "s":
                if text:
                    self.skip(rec_id)
                return "skipped"
            self.save(rec_id, prompt_file, text, audio, report)
            console.print(f"[green]Saved {rec_id}")
            return "saved"


def run_prompts(session: Session, sets: tuple[str, ...], only: set[str], retry_skipped: bool) -> None:
    prompts: list[Prompt] = load_prompts(HERE / "prompts", sets)
    if only:
        unknown = only - {p.id for p in prompts}
        if unknown:
            console.print(f"[red]Unknown id(s): {', '.join(sorted(unknown))}")
            return
        todo = [p for p in prompts if p.id in only]
    else:
        todo = [
            p
            for p in prompts
            if not (session.out / f"{p.id}.wav").exists() and (retry_skipped or p.id not in session.skipped)
        ]

    done = sum(1 for p in prompts if (session.out / f"{p.id}.wav").exists())
    console.print(
        f"[bold]{done}/{len(prompts)}[/] recorded, {len(todo)} to go"
        f" ({len(session.skipped)} skipped earlier{'' if retry_skipped else ', use --retry-skipped to redo them'})."
    )
    if not todo:
        console.print("[green]Nothing left to record.")
        return
    console.print("Read each prompt naturally, the way you normally talk to an AI. Small slips are fine: press R to redo.")

    saved = 0
    for i, p in enumerate(todo, 1):
        result = session.take(p.id, p.prompt_file, p.text, f"[{i}/{len(todo)}]  {p.id}")
        if result == "quit":
            break
        saved += result == "saved"
    console.print(f"\nSaved {saved} recording(s) this session. Run again any time to continue.")


def run_free(session: Session) -> None:
    console.print("Free speech mode. After recording, write exactly what you said into the matching .txt file.")
    made: list[str] = []
    while True:
        rec_id = next_free_id(session.out)
        result = session.take(rec_id, "free", "", f"{rec_id}")
        if result == "saved":
            made.append(rec_id)
        if result != "saved":
            break
    if made:
        console.print("\n[bold yellow]Now type the exact words you said into these files (they are empty):")
        for rec_id in made:
            console.print(f"  {session.out / (rec_id + '.txt')}")


def parse_args() -> argparse.Namespace:
    ap = argparse.ArgumentParser(description="Record your own speech-to-text test set.")
    ap.add_argument("--sets", default=",".join(PROMPT_SETS), help="comma list of prompt files (default: all)")
    ap.add_argument("--only", default="", help="comma list of ids to (re-)record")
    ap.add_argument("--retry-skipped", action="store_true", help="also offer prompts you skipped before")
    ap.add_argument("--free", action="store_true", help="free speech without a prompt")
    ap.add_argument("--device", default=None, help="mic number or part of its name (see --list-devices)")
    ap.add_argument("--list-devices", action="store_true", help="list audio devices and exit")
    ap.add_argument("--out", default=str(HERE / "recordings"), help="output folder")
    return ap.parse_args()


def main() -> int:
    args = parse_args()
    if args.list_devices:
        console.print(sd.query_devices())
        return 0

    device: int | str | None = args.device
    if isinstance(device, str) and device.isdigit():
        device = int(device)
    try:
        rec = Recorder(device)
    except (ValueError, sd.PortAudioError) as e:
        console.print(f"[red]Could not open microphone: {e}\nTry --list-devices and --device.")
        return 1

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    console.print(f"Mic: [bold]{rec.mic_name}[/], {rec.sample_rate} Hz → saved as 16 kHz mono")
    console.print(f"Saving to: {out}")

    sets = tuple(s.strip() for s in args.sets.split(",") if s.strip())
    only = {s.strip() for s in args.only.split(",") if s.strip()}
    try:
        with rec:
            session = Session(out, rec)
            if args.free:
                run_free(session)
            else:
                run_prompts(session, sets, only, args.retry_skipped)
    except KeyboardInterrupt:
        console.print("\n[dim]Stopped. Everything saved so far is kept.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
