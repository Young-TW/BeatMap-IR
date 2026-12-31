"""Notes and reusable patterns."""

from __future__ import annotations

from collections.abc import Callable, Iterable, Sequence
from dataclasses import dataclass, field, replace
from fractions import Fraction
from typing import Literal, get_args

from ._values import Beat, Position, Time, exact, index, position, positive
from .sounds import Sound

NoteKind = Literal["tap", "hold", "mine"]


@dataclass(frozen=True, slots=True)
class Note:
    """One object of a chart. Change it with `dataclasses.replace`."""

    kind: NoteKind
    at: Position
    lane: int
    """Zero-based, from left to right."""
    end: Position | None = None
    """Required for a hold; optional for a mine."""
    sound: Sound | None = field(default=None, kw_only=True)
    group: str | None = field(default=None, kw_only=True)
    """Name of a scroll group."""
    layer: str | None = field(default=None, kw_only=True)
    """Name of an editor layer."""
    where: str | None = field(default=None, kw_only=True, compare=False, repr=False)
    """The Python line which placed the note."""

    def __post_init__(self) -> None:
        if self.kind not in get_args(NoteKind):
            raise ValueError(f"unknown note kind {self.kind!r}")
        at = position(self.at)
        object.__setattr__(self, "at", at)
        object.__setattr__(self, "lane", index(self.lane, "lane"))
        if self.sound is not None and not isinstance(self.sound, Sound):
            raise TypeError(f"sound must be a Sound, not {type(self.sound).__name__}")
        if self.end is None:
            if self.kind == "hold":
                raise ValueError("a hold needs an end")
            return
        if self.kind == "tap":
            raise ValueError("a tap has no end")
        end = position(self.end, "end")
        object.__setattr__(self, "end", end)
        if type(at) is type(end) and end <= at:  # type: ignore[operator]
            raise ValueError(f"the {self.kind} must end after it starts")


class Pattern:
    """An immutable phrase which starts at beat 0.

    `a + b` plays one after the other, `a * 4` repeats, and `a | b` overlays.
    """

    __slots__ = ("keys", "length", "notes")

    notes: tuple[Note, ...]
    length: Fraction
    keys: int

    def __init__(self, notes: Iterable[Note], length: Beat, keys: int) -> None:
        self.notes = tuple(notes)
        self.length = exact(length, "length")
        self.keys = index(keys, "keys")
        if self.length < 0:
            raise ValueError("length must not be negative")
        if self.keys < 1:
            raise ValueError("keys must be greater than zero")
        for note in self.notes:
            if isinstance(note.at, Time) or isinstance(note.end, Time):
                raise TypeError("notes of a pattern need beats, not absolute times")
            if not 0 <= note.lane < self.keys:
                raise ValueError(f"lane {note.lane} is outside a pattern with {self.keys} keys")

    def __repr__(self) -> str:
        return f"<Pattern: {len(self.notes)} notes, {self.length} beats, {self.keys} keys>"

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Pattern):
            return NotImplemented
        return (self.notes, self.length, self.keys) == (other.notes, other.length, other.keys)

    def __hash__(self) -> int:
        return hash((self.notes, self.length, self.keys))

    def __add__(self, other: Pattern) -> Pattern:
        if not isinstance(other, Pattern):
            return NotImplemented
        self._same_keys(other)
        notes = self.notes + other.shift(self.length).notes
        return Pattern(notes, self.length + other.length, self.keys)

    def __mul__(self, count: int) -> Pattern:
        if not isinstance(count, int):
            return NotImplemented
        if count < 0:
            raise ValueError("a pattern cannot repeat a negative number of times")
        notes = [note for turn in range(count) for note in self.shift(turn * self.length).notes]
        return Pattern(notes, self.length * count, self.keys)

    __rmul__ = __mul__

    def __or__(self, other: Pattern) -> Pattern:
        if not isinstance(other, Pattern):
            return NotImplemented
        self._same_keys(other)
        return Pattern(self.notes + other.notes, max(self.length, other.length), self.keys)

    def shift(self, beats: Beat) -> Pattern:
        """Move the notes inside the pattern; its length stays the same."""
        delta = exact(beats, "beats")
        return self._timed(lambda beat: beat + delta, self.length)

    def stretch(self, factor: Beat) -> Pattern:
        """Multiply all times and the length."""
        scale = positive(factor, "factor")
        return self._timed(lambda beat: beat * scale, self.length * scale)

    def lanes(self, targets: Sequence[int], keys: int | None = None) -> Pattern:
        """Move lane `i` to `targets[i]`, optionally into another key count."""
        if len(targets) != self.keys:
            raise ValueError(f"lanes needs {self.keys} entries, not {len(targets)}")
        notes = [replace(note, lane=targets[note.lane]) for note in self.notes]
        return Pattern(notes, self.length, self.keys if keys is None else keys)

    def mirror(self) -> Pattern:
        return self.lanes(range(self.keys)[::-1])

    def map(self, change: Callable[[Note], Note | None]) -> Pattern:
        """Replace every note with the result of `change`; `None` removes it."""
        notes = [new for note in self.notes if (new := change(note)) is not None]
        return Pattern(notes, self.length, self.keys)

    def _same_keys(self, other: Pattern) -> None:
        if self.keys != other.keys:
            raise ValueError(
                f"cannot combine patterns with {self.keys} and {other.keys} keys; use lanes()"
            )

    def _timed(self, change: Callable[[Fraction], Fraction], length: Fraction) -> Pattern:
        def move(note: Note) -> Note:
            # The constructor rejected absolute times and converted all beats.
            assert isinstance(note.at, Fraction)
            assert note.end is None or isinstance(note.end, Fraction)
            end = None if note.end is None else change(note.end)
            return replace(note, at=change(note.at), end=end)

        return Pattern([move(note) for note in self.notes], length, self.keys)


def rest(beats: Beat, keys: int) -> Pattern:
    """A pattern without notes."""
    return Pattern((), beats, keys)


def rows(text: str, step: Beat = 1) -> Pattern:
    """Read rows of symbols, one cell per lane and one row per `step` beats.

    `.` empty, `x` tap, `m` mine, `[` hold start, `]` hold end, and `|` inside a
    hold (optional). Whitespace separates rows and `#` starts a comment.
    """
    length = positive(step, "step")
    lines = [row for line in text.splitlines() for row in line.partition("#")[0].split()]
    if not lines:
        raise ValueError("rows needs at least one row")
    keys = len(lines[0])
    notes: list[Note] = []
    holds: dict[int, tuple[int, Fraction]] = {}
    for number, row in enumerate(lines, 1):
        beat = (number - 1) * length
        if len(row) != keys:
            raise ValueError(f"row {number} {row!r} needs {keys} cells, not {len(row)}")
        for lane, cell in enumerate(row):
            if cell in "xm[" and lane in holds:
                raise ValueError(f"row {number} {row!r}: lane {lane} still has an open hold")
            if cell in "]|" and lane not in holds:
                raise ValueError(f"row {number} {row!r}: lane {lane} has no open hold")
            match cell:
                case "x":
                    notes.append(Note("tap", beat, lane))
                case "m":
                    notes.append(Note("mine", beat, lane))
                case "[":
                    holds[lane] = (number, beat)
                case "]":
                    notes.append(Note("hold", holds.pop(lane)[1], lane, beat))
                case "." | "|":
                    pass
                case _:
                    raise ValueError(f"row {number} {row!r}: unknown symbol {cell!r}")
    for lane, (number, _) in holds.items():
        raise ValueError(f"the hold in lane {lane} at row {number} is never closed with ]")
    return Pattern(notes, len(lines) * length, keys)
