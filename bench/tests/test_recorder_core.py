from pathlib import Path

import numpy as np
import pytest

from recorder_core import (
    PROMPT_SETS,
    TARGET_SR,
    analyze,
    load_id_list,
    load_meta,
    load_prompts,
    next_free_id,
    save_id_list,
    save_meta,
    to_mono_16k,
)

PROMPTS_DIR = Path(__file__).resolve().parent.parent / "prompts"


def tone(seconds: float, amp: float, sr: int = TARGET_SR) -> np.ndarray:
    t = np.arange(int(seconds * sr)) / sr
    return (amp * np.sin(2 * np.pi * 220 * t)).astype(np.float32)


# ---- prompts


def test_real_prompt_files_have_110_unique_prompts():
    prompts = load_prompts(PROMPTS_DIR)
    counts = {s: sum(p.id.startswith(s) for p in prompts) for s in PROMPT_SETS}
    assert counts == {"ai_prompts": 60, "tech_terms": 30, "everyday": 20}
    assert len({p.id for p in prompts}) == 110
    assert len({p.text for p in prompts}) == 110


def test_prompt_ids_skip_comments_and_blanks(tmp_path):
    (tmp_path / "a.txt").write_text("# header\n\nFirst one.\n  \n# note\nSecond one.\n", encoding="utf-8")
    prompts = load_prompts(tmp_path, ("a",))
    assert [(p.id, p.text) for p in prompts] == [("a_001", "First one."), ("a_002", "Second one.")]


def test_missing_prompt_file_raises(tmp_path):
    with pytest.raises(FileNotFoundError):
        load_prompts(tmp_path, ("nope",))


# ---- audio conversion


@pytest.mark.parametrize("sr", [16_000, 44_100, 48_000])
def test_to_mono_16k_length_and_dtype(sr):
    out = to_mono_16k(tone(2.0, 0.5, sr), sr)
    assert out.dtype == np.float32
    assert abs(out.size - 2 * TARGET_SR) <= 2


def test_to_mono_16k_downmixes_stereo():
    left = tone(1.0, 0.5)
    stereo = np.stack([left, np.zeros_like(left)], axis=1)
    out = to_mono_16k(stereo, TARGET_SR)
    assert out.ndim == 1
    assert np.allclose(out, left / 2, atol=1e-6)


def test_to_mono_16k_empty():
    assert to_mono_16k(np.zeros((0,), dtype=np.float32), 48_000).size == 0


# ---- level analysis


def test_analyze_good_speech_level_has_no_warnings():
    r = analyze(tone(2.0, 0.3))
    assert r.warnings == ()
    assert r.duration_s == 2.0
    assert -11 < r.peak_dbfs < -10


def test_analyze_flags_clipping():
    r = analyze(np.clip(tone(1.0, 2.0), -1, 1))
    assert any("clipping" in w for w in r.warnings)


def test_analyze_flags_too_quiet():
    r = analyze(tone(1.0, 0.005))  # about -49 dBFS RMS, above gate but quiet
    assert any("too quiet" in w for w in r.warnings)


def test_analyze_flags_silence_and_short():
    r = analyze(np.zeros(TARGET_SR // 4, dtype=np.float32))
    assert "no speech detected" in r.warnings
    assert any("very short" in w for w in r.warnings)


def test_analyze_empty():
    assert analyze(np.zeros(0, dtype=np.float32)).warnings == ("empty recording",)


# ---- files


def test_next_free_id(tmp_path):
    assert next_free_id(tmp_path) == "free_001"
    (tmp_path / "free_001.wav").touch()
    (tmp_path / "free_007.wav").touch()
    (tmp_path / "free_x.wav").touch()
    assert next_free_id(tmp_path) == "free_008"


def test_meta_round_trip_and_replace(tmp_path):
    path = tmp_path / "meta.csv"
    assert load_meta(path) == {}
    rows = {
        "b_001": {"id": "b_001", "prompt_file": "b.txt", "duration_s": "1.00", "mic": "Mic, Inc"},
        "a_001": {"id": "a_001", "prompt_file": "a.txt", "duration_s": "2.50", "mic": "Mic"},
    }
    save_meta(path, rows)
    rows["a_001"]["duration_s"] = "3.00"
    save_meta(path, rows)
    loaded = load_meta(path)
    assert list(loaded) == ["a_001", "b_001"]
    assert loaded["a_001"]["duration_s"] == "3.00"
    assert loaded["b_001"]["mic"] == "Mic, Inc"


def test_id_list_round_trip(tmp_path):
    path = tmp_path / "skipped.txt"
    assert load_id_list(path) == set()
    save_id_list(path, {"x_002", "x_001"})
    assert load_id_list(path) == {"x_001", "x_002"}
