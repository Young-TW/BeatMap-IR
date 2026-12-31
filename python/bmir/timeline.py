"""Tempo, meter, and the exact conversion between beats and time."""

from __future__ import annotations

from bisect import bisect_right
from fractions import Fraction
from typing import NamedTuple

from ._values import Beat, Position, Time, exact, half_up, index, positive

_MAX_METER = 65535


class _Section(NamedTuple):
    beat: Fraction
    time: Fraction
    """Exact start in microseconds."""
    beat_length: Fraction


class TimingPoint(NamedTuple):
    at: Time
    beat_length: Fraction
    meter: int


class Timeline:
    """The tempo map of a song. All charts of one song share it."""

    def __init__(self, bpm: Beat, offset_ms: Beat = 0, meter: int = 4) -> None:
        self._offset = exact(offset_ms, "offset_ms") * 1000
        self._initial_meter = _meter(meter)
        self._beat_lengths: dict[Fraction, Fraction] = {}
        self._meters: dict[Fraction, int] = {}
        self._cache: list[_Section] | None = None
        self.bpm(0, bpm)

    def bpm(self, beat: Beat, value: Beat) -> None:
        """Set the tempo from `beat` on, replacing an earlier value there."""
        self._beat_lengths[exact(beat, "beat")] = 60_000_000 / positive(value, "bpm")
        self._cache = None

    def meter(self, beat: Beat, count: int) -> None:
        """Set the beats per measure from `beat` on."""
        self._meters[exact(beat, "beat")] = _meter(count)

    def time(self, at: Position) -> Time:
        """The time of a beat, rounded once to a microsecond."""
        return at if isinstance(at, Time) else Time(half_up(self._exact(exact(at, "beat"))))

    def beat(self, time: Time) -> Fraction:
        """The exact beat at a time."""
        sections = self._sections()
        found = bisect_right(sections, Fraction(time.us), key=lambda section: section.time)
        section = sections[max(found - 1, 0)]
        return section.beat + (time.us - section.time) / section.beat_length

    def snap(self, time: Time, divisor: int = 4) -> Fraction:
        """The beat nearest to a time on a grid of `1/divisor` beats."""
        divisor = index(divisor, "divisor")
        if divisor <= 0:
            raise ValueError("divisor must be greater than zero")
        return Fraction(half_up(self.beat(time) * divisor), divisor)

    @property
    def first_beat_length(self) -> Fraction:
        """Microseconds per beat of the first tempo."""
        return self._sections()[0].beat_length

    def points(self) -> list[TimingPoint]:
        """Every tempo or meter change with its complete state."""
        first = min(self._beat_lengths)
        if self._meters and min(self._meters) < first:
            raise ValueError(
                f"the meter at beat {min(self._meters)} is before the first bpm at beat {first}"
            )
        beat_length, meter = self._beat_lengths[first], self._initial_meter
        points = []
        for beat in sorted(self._beat_lengths.keys() | self._meters.keys()):
            beat_length = self._beat_lengths.get(beat, beat_length)
            meter = self._meters.get(beat, meter)
            points.append(TimingPoint(self.time(beat), beat_length, meter))
        return points

    def copy(self) -> Timeline:
        copy = Timeline.__new__(Timeline)
        copy._offset = self._offset
        copy._initial_meter = self._initial_meter
        copy._beat_lengths = dict(self._beat_lengths)
        copy._meters = dict(self._meters)
        copy._cache = None
        return copy

    def _exact(self, beat: Fraction) -> Fraction:
        sections = self._sections()
        found = bisect_right(sections, beat, key=lambda section: section.beat)
        section = sections[max(found - 1, 0)]
        return section.time + (beat - section.beat) * section.beat_length

    def _sections(self) -> list[_Section]:
        if self._cache is None:
            sections: list[_Section] = []
            time = Fraction(0)
            for beat in sorted(self._beat_lengths):
                if sections:
                    last = sections[-1]
                    time = last.time + (beat - last.beat) * last.beat_length
                sections.append(_Section(beat, time, self._beat_lengths[beat]))
            self._cache = sections
            # Beat zero is at the offset, wherever the first tempo starts.
            shift = self._offset - self._exact(Fraction(0))
            self._cache = [section._replace(time=section.time + shift) for section in sections]
        return self._cache


def _meter(count: int) -> int:
    count = index(count, "meter")
    if not 1 <= count <= _MAX_METER:
        raise ValueError(f"meter must be 1 to {_MAX_METER}, not {count}")
    return count
