"""One difficulty: notes, scroll, and presentation."""

from __future__ import annotations

import os
import re
import sys
from collections.abc import Sequence
from dataclasses import replace
from fractions import Fraction
from typing import TYPE_CHECKING, Any, Literal, NamedTuple, get_args

from ._values import Beat, Position, Time, exact, half_up, index, position
from .notes import Note, Pattern
from .sounds import Sample, SampleLike, Sound, sample

if TYPE_CHECKING:
    from .song import Song

BarlineMode = Literal["omit_first", "hide_all"]
CountdownSpeed = Literal["none", "normal", "half", "double"]

_COLOR = re.compile(r"#[0-9a-f]{6}")
_PACKAGE = __name__.partition(".")[0]


def _caller() -> str:
    """The file and line outside this package which is calling it."""
    frame = sys._getframe(1)
    while frame.f_globals.get("__name__", "").partition(".")[0] == _PACKAGE:
        if frame.f_back is None:
            break
        frame = frame.f_back
    return f"{os.path.basename(frame.f_code.co_filename)}:{frame.f_lineno}"


def _color(value: str | None) -> str | None:
    if value is None:
        return None
    if not _COLOR.fullmatch(value.lower()):
        raise ValueError(f"color must look like #ff8000, not {value!r}")
    return value.lower()


def _tenths(value: Beat | None, name: str) -> int | None:
    if value is None:
        return None
    tenths = exact(value, name) * 10
    if tenths.denominator != 1 or not 0 <= tenths <= 100:
        raise ValueError(f"{name} must be 0 to 10 in steps of 0.1, not {value}")
    return int(tenths)


class ScrollTrack:
    """Scroll speed over time. 1 is the speed of the first BPM."""

    def __init__(self, initial: Beat = 1, color: str | None = None) -> None:
        self.initial = exact(initial, "initial")
        self.color = _color(color)
        self.points: dict[Fraction | Time, Fraction] = {}
        self.factors: dict[Fraction | Time, Fraction] = {}

    def scroll(self, at: Position, multiplier: Beat) -> None:
        """Change the speed at once. 0 stops and negative values reverse."""
        self.points[position(at)] = exact(multiplier, "multiplier")

    def speed(self, at: Position, factor: Beat) -> None:
        """Scale visible distances, interpolated up to the next factor."""
        self.factors[position(at)] = exact(factor, "factor")

    def copy(self) -> ScrollTrack:
        copy = ScrollTrack(self.initial, self.color)
        copy.points = dict(self.points)
        copy.factors = dict(self.factors)
        return copy


class Layer(NamedTuple):
    hidden: bool
    color: str | None


class Bookmark(NamedTuple):
    at: Fraction | Time
    note: str | None
    color: str | None


class Interval(NamedTuple):
    start: Fraction | Time
    end: Fraction | Time


def _interval(start: Position, end: Position) -> Interval:
    first, last = position(start, "start"), position(end, "end")
    if type(first) is type(last) and last <= first:  # type: ignore[operator]
        raise ValueError("the end must be after the start")
    return Interval(first, last)


class Chart:
    """One difficulty of a song. Create it with `Song.chart`."""

    def __init__(
        self,
        song: Song,
        difficulty: str,
        keys: int,
        *,
        od: Beat | None = None,
        hp: Beat | None = None,
        stages: Sequence[int] = (),
        scratch: int | None = None,
        map_id: int | None = None,
    ) -> None:
        self.song = song
        self.timeline = song.timeline
        self.difficulty = difficulty
        self.keys = index(keys, "keys")
        if self.keys < 1:
            raise ValueError("keys must be greater than zero")
        self.stages = tuple(index(stage, "stage size") for stage in stages)
        self.scratch = None if scratch is None else index(scratch, "scratch")
        self.map_id = map_id
        self.notes: list[Note] = []
        """Every note in the order of creation; filter or replace it freely."""
        self.extensions: dict[str, Any] = {}
        """Raw BMIR extensions such as `osu:storyboard`."""
        self.lead_in_ms: Beat | None = None
        self.countdown: CountdownSpeed | None = None
        self.countdown_offset = 0
        """Beats by which the countdown starts early."""
        self.epilepsy_warning = False
        self._od = _tenths(od, "od")
        self._hp = _tenths(hp, "hp")
        self._scroll = ScrollTrack()
        self._global_scroll = ScrollTrack()
        self._groups: dict[str, ScrollTrack] = {}
        self._layers: dict[str, Layer] = {}
        self._bookmarks: list[Bookmark] = []
        self._kiai: list[Interval] = []
        self._breaks: list[Interval] = []
        self._barlines: dict[Fraction | Time, BarlineMode] = {}
        self._sound_events: list[tuple[Fraction | Time, Sample]] = []

    def __repr__(self) -> str:
        return f"<Chart {self.difficulty!r}: {self.keys} keys, {len(self.notes)} notes>"

    @property
    def od(self) -> Fraction | None:
        """Overall difficulty, 0 to 10 in steps of 0.1."""
        return None if self._od is None else Fraction(self._od, 10)

    @od.setter
    def od(self, value: Beat | None) -> None:
        self._od = _tenths(value, "od")

    @property
    def hp(self) -> Fraction | None:
        """HP drain, 0 to 10 in steps of 0.1."""
        return None if self._hp is None else Fraction(self._hp, 10)

    @hp.setter
    def hp(self, value: Beat | None) -> None:
        self._hp = _tenths(value, "hp")

    # Notes

    def tap(
        self,
        at: Position,
        lane: int,
        *,
        sound: Sound | None = None,
        group: str | None = None,
        layer: str | None = None,
    ) -> Note:
        return self._add(Note("tap", at, lane, sound=sound, group=group, layer=layer))

    def hold(
        self,
        at: Position,
        lane: int,
        length: Beat | None = None,
        *,
        end: Position | None = None,
        sound: Sound | None = None,
        group: str | None = None,
        layer: str | None = None,
    ) -> Note:
        """Add a hold with either a length in beats or an end."""
        end = _end(at, length, end)
        if end is None:
            raise TypeError("a hold needs a length or an end")
        return self._add(Note("hold", at, lane, end, sound=sound, group=group, layer=layer))

    def mine(
        self,
        at: Position,
        lane: int,
        length: Beat | None = None,
        *,
        end: Position | None = None,
        sound: Sound | None = None,
        group: str | None = None,
        layer: str | None = None,
    ) -> Note:
        """Add a mine, which stays active when it has a length or an end."""
        end = _end(at, length, end)
        return self._add(Note("mine", at, lane, end, sound=sound, group=group, layer=layer))

    def place(
        self,
        at: Beat,
        pattern: Pattern,
        *,
        group: str | None = None,
        layer: str | None = None,
    ) -> Fraction:
        """Add the notes of a pattern and return the beat where it ends.

        `group` and `layer` apply to notes which do not set their own.
        """
        start = exact(at, "beat")
        if pattern.keys != self.keys:
            raise ValueError(
                f"the pattern has {pattern.keys} keys but the chart has {self.keys}; use lanes()"
            )
        where = _caller()
        placed = [
            replace(note, where=where, group=note.group or group, layer=note.layer or layer)
            for note in pattern.shift(start).notes
        ]
        for note in placed:
            self._check_names(note)
        self.notes += placed
        return start + pattern.length

    def _add(self, note: Note) -> Note:
        if not 0 <= note.lane < self.keys:
            raise ValueError(f"lane {note.lane} is outside a chart with {self.keys} keys")
        self._check_names(note)
        note = replace(note, where=_caller())
        self.notes.append(note)
        return note

    def _check_names(self, note: Note) -> None:
        if note.group is not None and note.group not in self._groups:
            raise ValueError(f"unknown scroll group {note.group!r}; call scroll_group first")
        if note.layer is not None and note.layer not in self._layers:
            raise ValueError(f"unknown layer {note.layer!r}; call layer first")

    # Scroll

    def scroll(self, at: Position, multiplier: Beat) -> None:
        """Change the scroll speed, independent of the BPM. May be 0 or negative."""
        self._scroll.scroll(at, multiplier)

    def speed(self, at: Position, factor: Beat) -> None:
        """Scale visible distances, interpolated up to the next factor."""
        self._scroll.speed(at, factor)

    def scroll_group(
        self, name: str, *, initial: Beat = 1, color: str | None = None
    ) -> ScrollTrack:
        """Define a scroll track for notes placed with `group=name`."""
        if name in self._groups:
            raise ValueError(f"scroll group {name!r} already exists")
        self._groups[name] = ScrollTrack(initial, color)
        return self._groups[name]

    @property
    def global_scroll(self) -> ScrollTrack:
        """Points which are merged into the default track and every group."""
        return self._global_scroll

    def clear_scroll(self) -> None:
        """Remove all scroll data, including groups and their use by notes."""
        self._scroll = ScrollTrack()
        self._global_scroll = ScrollTrack()
        self._groups = {}
        self.notes = [
            note if note.group is None else replace(note, group=None) for note in self.notes
        ]

    # Sound and presentation

    def play_sound(self, at: Position, sound: SampleLike) -> None:
        """Play a file at a fixed time, whatever the player does."""
        self._sound_events.append((position(at), sample(sound)))

    def kiai(self, start: Position, end: Position) -> None:
        """Mark a highlight section."""
        self._kiai.append(_interval(start, end))

    def break_(self, start: Position, end: Position) -> None:
        """Mark a break without notes."""
        self._breaks.append(_interval(start, end))

    def barlines(self, at: Position, mode: BarlineMode) -> None:
        """Hide barlines of the timing section which starts at `at`."""
        if mode not in get_args(BarlineMode):
            raise ValueError(f"unknown barline mode {mode!r}")
        self._barlines[position(at)] = mode

    # Editor data

    def bookmark(self, at: Position, note: str | None = None, color: str | None = None) -> None:
        self._bookmarks.append(Bookmark(position(at), note, _color(color)))

    def layer(self, name: str, *, hidden: bool = False, color: str | None = None) -> None:
        """Define an editor layer for notes placed with `layer=name`."""
        if name in self._layers:
            raise ValueError(f"layer {name!r} already exists")
        self._layers[name] = Layer(hidden, _color(color))

    # Output

    def copy(self) -> Chart:
        """An independent copy, including its own timeline."""
        copy = Chart.__new__(Chart)
        copy.__dict__.update(self.__dict__)
        copy.timeline = self.timeline.copy()
        copy.extensions = dict(self.extensions)
        copy._scroll = self._scroll.copy()
        copy._global_scroll = self._global_scroll.copy()
        copy._groups = {name: track.copy() for name, track in self._groups.items()}
        for name in ("notes", "_bookmarks", "_kiai", "_breaks", "_sound_events"):
            setattr(copy, name, list(getattr(self, name)))
        for name in ("_layers", "_barlines"):
            setattr(copy, name, dict(getattr(self, name)))
        return copy

    def to_bmir(self) -> bytes:
        """The validated chart as a `.bmir` file."""
        from .build import normalize

        return normalize(self)


def _end(at: Position, length: Beat | None, end: Position | None) -> Position | None:
    if length is None:
        return end
    if end is not None:
        raise TypeError("give either a length or an end, not both")
    if isinstance(at, Time):
        raise TypeError("a note at an absolute time needs an end instead of a length in beats")
    return exact(at, "beat") + exact(length, "length")


def lead_in_us(value: Beat) -> int:
    result = half_up(exact(value, "lead_in_ms") * 1000)
    if result < 0:
        raise ValueError("lead_in_ms must not be negative")
    return result
