from __future__ import annotations

from pathlib import Path

import pytest

from bmir import Asset, Song

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture
def song(tmp_path: Path) -> Song:
    """A song at 120 BPM, so one beat is half a second."""
    return Song(
        title="Song",
        artist="Artist",
        creator="Mapper",
        audio=Asset("audio.wav", b"audio"),
        bpm=120,
        root=tmp_path,
    )
