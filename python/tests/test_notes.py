from __future__ import annotations

from fractions import Fraction as F
from typing import Any

import pytest

from bmir import Note, Pattern, Sound, ms, rest, rows

stairs = rows("x... .x.. ..x. ...x", step="1/4")


def heads(pattern: Pattern) -> list[tuple[Any, int]]:
    return [(note.at, note.lane) for note in pattern.notes]


def test_rows_read_every_symbol() -> None:
    pattern = rows(
        """
        [.x      # a hold in lane 0
        |m.
        ]..
        """,
        step=2,
    )
    assert pattern == Pattern(
        [Note("tap", 0, 2), Note("mine", 2, 1), Note("hold", 0, 0, 4)], length=6, keys=3
    )


def test_a_hold_may_end_before_the_next_one_starts_only_in_another_row() -> None:
    assert [note.kind for note in rows("[ ] [ . ]").notes] == ["hold", "hold"]


@pytest.mark.parametrize(
    ("text", "message"),
    [
        ("", "at least one row"),
        ("x... x..", "needs 4 cells"),
        ("[... x...", "still has an open hold"),
        ("]...", "no open hold"),
        ("|...", "no open hold"),
        ("[... ....", "never closed"),
        ("x..o", "unknown symbol"),
    ],
)
def test_invalid_rows(text: str, message: str) -> None:
    with pytest.raises(ValueError, match=message):
        rows(text)


def test_combining() -> None:
    assert (stairs + stairs).length == 2
    assert heads(stairs + stairs)[4] == (1, 0)
    assert stairs * 2 == 2 * stairs == stairs + stairs
    assert (stairs * 0).notes == ()
    both = stairs | rest(3, 4)
    assert (both.length, both.notes) == (F(3), stairs.notes)
    assert sum([stairs] * 3, rest(0, 4)) == stairs * 3


def test_changing_time() -> None:
    hold = rows("[ ]")
    assert hold.shift("1/2").notes[0].end == F(3, 2)
    assert hold.shift(1).length == hold.length
    assert hold.stretch("1/2") == rows("[ ]", step="1/2")
    with pytest.raises(ValueError):
        hold.stretch(0)


def test_changing_lanes() -> None:
    assert heads(stairs.mirror()) == [(0, 3), (F(1, 4), 2), (F(1, 2), 1), (F(3, 4), 0)]
    assert stairs.mirror().mirror() == stairs
    wide = stairs.lanes([0, 2, 4, 6], keys=7)
    assert (wide.keys, [note.lane for note in wide.notes]) == (7, [0, 2, 4, 6])
    with pytest.raises(ValueError, match="4 entries"):
        stairs.lanes([0, 1])
    with pytest.raises(ValueError, match="outside"):
        stairs.lanes([0, 1, 2, 4])


def test_map_changes_and_removes_notes() -> None:
    assert len(stairs.map(lambda note: None if note.lane == 0 else note).notes) == 3


def test_key_counts_must_match() -> None:
    with pytest.raises(ValueError, match="lanes"):
        stairs + rest(1, 5)
    with pytest.raises(ValueError, match="lanes"):
        stairs | rest(1, 5)


def test_wrong_operands() -> None:
    wrong: Any = 1.5
    with pytest.raises(TypeError):
        stairs + wrong
    with pytest.raises(TypeError):
        stairs | wrong
    with pytest.raises(TypeError):
        stairs * wrong
    with pytest.raises(ValueError):
        stairs * -1


def test_patterns_need_beats_and_valid_lanes() -> None:
    with pytest.raises(TypeError, match="beats"):
        Pattern([Note("tap", ms(0), 0)], 1, 4)
    with pytest.raises(ValueError):
        Pattern([Note("tap", 0, 4)], 1, 4)
    with pytest.raises(ValueError):
        Pattern([], -1, 4)
    with pytest.raises(ValueError):
        Pattern([], 1, 0)


def test_patterns_are_hashable_and_readable() -> None:
    assert len({stairs, stairs * 1}) == 1
    assert repr(stairs) == "<Pattern: 4 notes, 1 beats, 4 keys>"
    assert stairs != "stairs"


@pytest.mark.parametrize(
    ("arguments", "error"),
    [
        (("flick", 0, 0), ValueError),
        (("hold", 0, 0), ValueError),
        (("tap", 0, 0, 1), ValueError),
        (("hold", 1, 0, 1), ValueError),
        (("hold", ms(2), 0, ms(1)), ValueError),
        (("tap", 0, 0.5), TypeError),
        (("tap", 0, True), TypeError),
    ],
)
def test_invalid_notes(arguments: tuple[Any, ...], error: type[Exception]) -> None:
    with pytest.raises(error):
        Note(*arguments)


def test_sound_must_be_a_sound() -> None:
    with pytest.raises(TypeError):
        Note("tap", 0, 0, sound="clap")  # type: ignore[arg-type]
    assert Note("tap", 0, 0, sound=Sound("clap")).sound is not None
