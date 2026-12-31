"""Run every Python block of the documentation, in order, as one program."""

from __future__ import annotations

import re
from pathlib import Path

import pytest

from bmir import Song

from .conftest import ROOT


@pytest.mark.parametrize("name", ["docs/python-api.md", "python/README.md"])
def test_documented_code_runs(name: str, tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.chdir(tmp_path)
    Path("audio.ogg").write_bytes(b"audio")
    text = (ROOT / name).read_text(encoding="utf-8")
    blocks = [
        # Keep the line numbers of the document in tracebacks.
        "\n" * text[: match.start(1)].count("\n") + match[1]
        for match in re.finditer(r"^```python\n(.*?)^```$", text, re.MULTILINE | re.DOTALL)
    ]
    assert blocks
    namespace: dict[str, object] = {"__name__": "documentation"}
    for block in blocks:
        exec(compile(block, name, "exec"), namespace)
    assert isinstance(namespace["song"], Song)
    assert Path("dist/quaver-v1.qp").is_file()


def test_documented_values() -> None:
    song = Song(title="", artist="", creator="", audio=None, bpm=180, offset_ms=120)
    assert song.timeline.time(1).us == 453_333
