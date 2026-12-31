"""Conversion of a chart to BMIR JSON. All rules are checked in Rust."""

from __future__ import annotations

import json
from collections.abc import Iterable
from fractions import Fraction
from typing import Any, NamedTuple

from ._values import Position, Time
from .chart import Chart, Interval, ScrollTrack, lead_in_us
from .notes import Note
from .sounds import FLAGS, Asset, Sample, asset_path

Json = dict[str, Any]


class Lowered(NamedTuple):
    data: bytes
    notes: list[Note]
    """Note of every object; object IDs count from 1."""


class Assets:
    """All assets of one build by path."""

    def __init__(self) -> None:
        self._known: dict[str, bytes | None] = {}

    def use(self, value: Asset | str) -> Json:
        path = asset_path(value)
        data = value.data if isinstance(value, Asset) else None
        known = self._known.setdefault(path, data)
        if known != data:
            if known is None or data is None:
                raise ValueError(f"{path!r} is used both as an Asset and as a file")
            raise ValueError(f"two Assets with different contents are named {path!r}")
        return {"path": path}

    @property
    def memory(self) -> dict[str, bytes]:
        return {path: data for path, data in self._known.items() if data is not None}


def _ratio(value: Fraction) -> str:
    return f"{value.numerator}/{value.denominator}"


class _Lowering:
    def __init__(self, chart: Chart, assets: Assets) -> None:
        self.chart = chart
        self.assets = assets
        self.times: dict[Position, int] = {}
        self.samples: dict[tuple[str, bool], int] = {}
        self.sample_entries: list[Json] = []

    def us(self, at: Position) -> int:
        if isinstance(at, Time):
            return at.us
        known = self.times.get(at)
        if known is None:
            known = self.times[at] = self.chart.timeline.time(at).us
        return known

    def at(self, position: Position) -> str:
        return str(self.us(position))

    def asset(self, value: Asset | str | None) -> Json | None:
        return None if value is None else self.assets.use(value)

    def run(self) -> Lowered:
        chart, song = self.chart, self.chart.song
        placed = [(self.us(note.at), note.lane, note) for note in chart.notes]
        placed.sort(key=lambda item: item[:2])
        notes = [note for _, _, note in placed]
        objects = [
            {"id": str(number), "lane": note.lane, "kind": self.kind(note), "extensions": {}}
            for number, note in enumerate(notes, 1)
        ]
        scroll, advanced = self.scroll(notes)
        features = _present(
            metadata=_present(
                genre=song.genre,
                description=song.description,
                map_id=None if chart.map_id is None else str(chart.map_id),
                map_set_id=None if song.map_set_id is None else str(song.map_set_id),
            ),
            difficulty=_present(overall_tenths=chart._od, hp_tenths=chart._hp),
            layout=_present(stages=list(chart.stages), scratch_lane=chart.scratch),
            presentation=self.presentation(),
            sounds=self.sounds(notes),
            scroll=advanced,
            editor=self.editor(notes),
        )
        mine_hold = any(note.kind == "mine" and note.end is not None for note in notes)
        document = {
            "format": "bmir",
            "version": "1.1" if features or mine_hold else "1.0",
            "metadata": {
                "title": song.title,
                "title_unicode": song.title_unicode,
                "artist": song.artist,
                "artist_unicode": song.artist_unicode,
                "creator": song.creator,
                "difficulty": chart.difficulty,
                "source": song.source,
                "tags": sorted(song.tags),
            },
            "key_count": chart.keys,
            "media": {
                "audio": self.asset(song.audio),
                "background": self.asset(song.background),
                "preview_time_us": None if song.preview is None else self.at(song.preview),
            },
            "timing": [
                {
                    "at_us": str(point.at.us),
                    "beat_length_us": _ratio(point.beat_length),
                    "meter": point.meter,
                }
                for point in chart.timeline.points()
            ],
            "scroll": scroll,
            "objects": objects,
            "extensions": chart.extensions,
        }
        if features:
            document["features"] = features
        text = json.dumps(document, allow_nan=False, separators=(",", ":"))
        return Lowered(text.encode(), notes)

    def kind(self, note: Note) -> Json:
        if note.end is None:
            return {"type": note.kind, "at_us": self.at(note.at)}
        return {
            "type": "mine_hold" if note.kind == "mine" else "hold",
            "start_us": self.at(note.at),
            "end_us": self.at(note.end),
        }

    def scroll(self, notes: list[Note]) -> tuple[Json | None, Json | None]:
        """The v1.0 scroll map when it can express everything, else v1.1 data."""
        chart = self.chart
        default, shared, groups = chart._scroll, chart._global_scroll, chart._groups
        has_global = bool(shared.points or shared.factors)
        reference = _ratio(chart.timeline.first_beat_length)
        if not (default.points or default.factors or has_global or groups):
            return None, None
        simple = not (default.factors or has_global or groups)
        if simple and all(multiplier > 0 for multiplier in default.points.values()):
            basic = {
                "reference_beat_length_us": reference,
                "initial_multiplier": _ratio(default.initial),
                "points": self.points(default.points),
            }
            return basic, None
        advanced = _present(
            reference_beat_length_us=reference,
            default=self.track(default),
            groups={
                name: _present(**self.track(track), color=track.color)
                for name, track in groups.items()
            },
            object_groups={
                str(number): note.group for number, note in enumerate(notes, 1) if note.group
            },
        )
        advanced["global"] = self.track(shared) if has_global else None
        return None, advanced

    def track(self, track: ScrollTrack) -> Json:
        return {
            "initial_multiplier": _ratio(track.initial),
            "points": self.points(track.points),
            "speed_factors": self.points(track.factors),
        }

    def points(self, points: dict[Fraction | Time, Fraction]) -> list[Json]:
        return [
            {"at_us": self.at(at), "multiplier": _ratio(multiplier)}
            for at, multiplier in points.items()
        ]

    def intervals(self, intervals: Iterable[Interval]) -> list[Json]:
        return [{"start_us": self.at(start), "end_us": self.at(end)} for start, end in intervals]

    def presentation(self) -> Json:
        chart, song = self.chart, self.chart.song
        video = song.video
        return _present(
            banner=self.asset(song.banner),
            video=video and {"asset": self.asset(video), "start_us": self.at(song.video_start)},
            breaks=self.intervals(chart._breaks),
            kiai=self.intervals(chart._kiai),
            barlines=[{"at_us": self.at(at), "mode": mode} for at, mode in chart._barlines.items()],
            lead_in_us=None if chart.lead_in_ms is None else str(lead_in_us(chart.lead_in_ms)),
            countdown=chart.countdown
            and {"speed": chart.countdown, "offset_beats": chart.countdown_offset},
            epilepsy_warning=chart.epilepsy_warning or None,
        )

    def sample(self, sample: Sample) -> Json:
        value = sample.asset
        assert isinstance(value, Asset | str)  # Converted by the constructor.
        key = (asset_path(value), sample.unaffected_by_rate)
        if key not in self.samples:
            self.samples[key] = len(self.sample_entries)
            self.sample_entries.append(
                {"asset": self.assets.use(value), "unaffected_by_rate": sample.unaffected_by_rate}
            )
        else:
            self.assets.use(value)
        return {"sample": self.samples[key], "volume": sample.volume}

    def sounds(self, notes: list[Note]) -> Json:
        objects = {}
        for number, note in enumerate(notes, 1):
            sound = note.sound
            if sound is None:
                continue
            bank = sound.bank
            entry = _present(
                flags=[flag for flag in FLAGS if flag in sound.flags],
                bank=bank
                and _present(
                    normal=bank.normal,
                    addition=bank.addition,
                    index=bank.index,
                    volume=bank.volume,
                ),
                samples=[self.sample(sample) for sample in sound.samples],  # type: ignore
            )
            if entry:
                objects[str(number)] = entry
        events = [
            {"at_us": self.at(at), **self.sample(sample)} for at, sample in self.chart._sound_events
        ]
        return _present(
            samples=self.sample_entries,
            bank_files=[self.assets.use(file) for file in self.chart.song.bank_files],
            objects=objects,
            events=events,
        )

    def editor(self, notes: list[Note]) -> Json:
        chart = self.chart
        indexes = {name: number for number, name in enumerate(chart._layers)}
        return _present(
            bookmarks=[
                _present(at_us=self.at(mark.at), note=mark.note, color=mark.color)
                for mark in chart._bookmarks
            ],
            layers=[
                _present(name=name, hidden=layer.hidden, color=layer.color)
                for name, layer in chart._layers.items()
            ],
            object_layers={
                str(number): indexes[note.layer]
                for number, note in enumerate(notes, 1)
                if note.layer is not None
            },
        )


def _present(**members: Any) -> Json:
    """Only members which are set; false and zero count as set."""
    return {
        name: value
        for name, value in members.items()
        if value is not None and value != [] and value != {}
    }


def lower(chart: Chart, assets: Assets) -> Lowered:
    return _Lowering(chart, assets).run()
