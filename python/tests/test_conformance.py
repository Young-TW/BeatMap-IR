"""The Python lowering must equal the `.bmdsl` compiler byte for byte."""

from __future__ import annotations

from fractions import Fraction as F

from hypothesis import given, settings
from hypothesis import strategies as st

from bmir import Pattern, Song, _native, rest, rows

numbers = st.fractions(min_value=F(1, 48), max_value=8, max_denominator=48)
bpms = st.integers(min_value=3000, max_value=40000).map(lambda value: F(value, 100))
cells = st.text(alphabet=".xm", min_size=4, max_size=4)


def compile_dsl(source: str) -> bytes:
    data, diagnostics = _native.compile_dsl(source)
    assert data is not None, diagnostics
    return data


def test_a_complete_chart() -> None:
    source = """
    title "Example"
    title_unicode "例"
    artist "Composer"
    creator "Mapper"
    difficulty "4K Hard"
    tags demo short
    genre "Test"
    keys 4
    audio "audio.ogg"
    background "bg.png"
    offset 120.3ms
    bpm -4 90
    bpm 0 180
    bpm 32 200.7
    meter 8 3
    scroll 16 3/2
    od 8
    hp 7.5
    preview 4
    pattern stairs {
      step 1/3
      x...
      .x..
      ..x.
      ...x
    }
    at -2 {
      x..x
    }
    at 0 {
      repeat 40 {
        play stairs
      }
      rest 1
      [..x
      |.x.
      ]..m
    }
    """
    song = Song(
        title="Example",
        title_unicode="例",
        artist="Composer",
        creator="Mapper",
        tags=["short", "demo"],
        genre="Test",
        audio="audio.ogg",
        background="bg.png",
        bpm=180,
        offset_ms="120.3",
        preview=4,
    )
    song.timeline.bpm(-4, 90)
    song.timeline.bpm(32, "200.7")
    song.timeline.meter(8, 3)
    chart = song.chart("4K Hard", 4, od=8, hp=7.5)
    chart.scroll(16, "3/2")
    chart.place(-2, rows("x..x"))
    end = chart.place(0, rows("x... .x.. ..x. ...x", step="1/3") * 40)
    chart.place(end + 1, rows("[..x |.x. ]..m"))
    assert chart.to_bmir() == compile_dsl(source)


@settings(max_examples=60)
@given(
    offset=st.integers(min_value=0, max_value=5_000_000).map(lambda value: F(value, 1000)),
    tempo=st.dictionaries(numbers, bpms, max_size=4),
    phrases=st.lists(st.tuples(numbers, numbers, st.lists(cells, min_size=1, max_size=6))),
)
def test_generated_charts(
    offset: F, tempo: dict[F, F], phrases: list[tuple[F, F, list[str]]]
) -> None:
    lines = ['title "T"', "keys 4", f"offset {offset}", "bpm 0 150"]
    lines += [f"bpm {beat} {bpm}" for beat, bpm in tempo.items()]
    lines.append("at 0 {")
    pattern: Pattern = rest(0, 4)
    for step, pause, cells in phrases:
        lines += [f"rest {pause}", f"step {step}", *cells]
        pattern += rest(pause, 4) + rows(" ".join(cells), step)
    lines.append("}")

    song = Song(title="T", artist="", creator="", audio=None, bpm=150, offset_ms=offset)
    for beat, bpm in tempo.items():
        song.timeline.bpm(beat, bpm)
    chart = song.chart("", 4)
    chart.place(0, pattern)
    assert chart.to_bmir() == compile_dsl("\n".join(lines))
