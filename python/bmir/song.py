"""A song with all of its charts."""

from __future__ import annotations

import os
from collections.abc import Iterable, Sequence
from pathlib import Path

from . import build as _build
from ._values import Beat, Position, position
from .build import BuildReport, Diagnostic
from .chart import Chart
from .sounds import AssetLike, asset
from .targets import Target
from .timeline import Timeline


class Song:
    """Metadata, audio, and tempo shared by all charts of a song.

    `offset_ms` is the time of beat 0 in the audio. File paths are relative to
    `root`, which defaults to the current directory.
    """

    def __init__(
        self,
        *,
        title: str,
        artist: str,
        creator: str,
        audio: AssetLike | None,
        bpm: Beat,
        offset_ms: Beat = 0,
        meter: int = 4,
        preview: Position | None = None,
        background: AssetLike | None = None,
        banner: AssetLike | None = None,
        video: AssetLike | None = None,
        video_start: Position | None = None,
        title_unicode: str | None = None,
        artist_unicode: str | None = None,
        source: str = "",
        tags: Iterable[str] | str = (),
        genre: str | None = None,
        description: str | None = None,
        map_set_id: int | None = None,
        bank_files: Iterable[AssetLike] = (),
        root: str | os.PathLike[str] = ".",
    ) -> None:
        self.title = title
        self.artist = artist
        self.creator = creator
        self.title_unicode = title_unicode
        self.artist_unicode = artist_unicode
        self.source = source
        self.tags = set(tags.split() if isinstance(tags, str) else tags)
        self.genre = genre
        self.description = description
        self.map_set_id = map_set_id
        self.audio = None if audio is None else asset(audio, "audio")
        self.background = None if background is None else asset(background, "background")
        self.banner = None if banner is None else asset(banner, "banner")
        self.video = None if video is None else asset(video, "video")
        self.video_start = position(0 if video_start is None else video_start, "video_start")
        self.bank_files = [asset(file, "bank file") for file in bank_files]
        """Game sounds found by their name, such as `soft-hitclap2.wav`."""
        self.preview = None if preview is None else position(preview, "preview")
        self.root = Path(root)
        self.timeline = Timeline(bpm, offset_ms, meter)
        self.charts: list[Chart] = []

    def __repr__(self) -> str:
        return f"<Song {self.artist!r} - {self.title!r}: {len(self.charts)} charts>"

    def chart(
        self,
        difficulty: str,
        keys: int,
        *,
        od: Beat | None = None,
        hp: Beat | None = None,
        stages: Sequence[int] = (),
        scratch: int | None = None,
        map_id: int | None = None,
    ) -> Chart:
        """Add a difficulty."""
        chart = Chart(
            self,
            difficulty,
            keys,
            od=od,
            hp=hp,
            stages=stages,
            scratch=scratch,
            map_id=map_id,
        )
        self.charts.append(chart)
        return chart

    def check(self, targets: Iterable[Target]) -> list[Diagnostic]:
        """Find problems for every target without reading or writing files."""
        return _build.check(self, targets)

    def build(
        self,
        destination: str | os.PathLike[str],
        targets: Iterable[Target],
        *,
        archive: bool = True,
        replace: bool = False,
    ) -> BuildReport:
        """Write all charts for all targets into one new directory.

        Raises `BuildError` and writes nothing if anything fails. With
        `replace`, an earlier build is replaced unless its files were changed.
        """
        return _build.build(self, destination, targets, archive=archive, replace=replace)
