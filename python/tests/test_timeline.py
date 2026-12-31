from __future__ import annotations

from fractions import Fraction as F

import pytest
from hypothesis import given
from hypothesis import strategies as st

from bmir import Timeline, ms, us

beats = st.fractions(min_value=-500, max_value=500, max_denominator=192)
tempos = st.dictionaries(
    st.fractions(min_value=-100, max_value=100, max_denominator=16),
    st.fractions(min_value=30, max_value=400, max_denominator=100),
    max_size=6,
)


def make(changes: dict[F, F], offset: F = F(0)) -> Timeline:
    timeline = Timeline(120, offset)
    for beat, bpm in changes.items():
        timeline.bpm(beat, bpm)
    return timeline


def test_tempo_changes_accumulate_exactly() -> None:
    timeline = Timeline(180, offset_ms="120.3")
    timeline.bpm(32, 200)
    assert timeline.time(0) == us(120_300)
    assert timeline.time("1/3") == us(231_411)
    # 32 beats at 180 BPM and 3 beats at 200 BPM.
    assert timeline.time(35) == us(120_300 + 10_666_667 + 900_000)


def test_beat_zero_stays_at_the_offset_with_an_earlier_tempo() -> None:
    timeline = Timeline(120, offset_ms=1000)
    timeline.bpm(-4, 60)
    assert timeline.time(0) == ms(1000)
    assert timeline.time(-1) == ms(0)
    assert timeline.first_beat_length == 1_000_000


def test_points_hold_the_complete_state() -> None:
    timeline = Timeline(120, meter=3)
    timeline.meter(6, 4)
    timeline.bpm(12, 240)
    assert [(p.at.us, p.beat_length, p.meter) for p in timeline.points()] == [
        (0, F(500_000), 3),
        (3_000_000, F(500_000), 4),
        (6_000_000, F(250_000), 4),
    ]
    timeline.meter(0, 5)
    assert timeline.points()[0].meter == 5


def test_a_meter_before_the_first_tempo_is_an_error() -> None:
    timeline = Timeline(120)
    timeline.meter(-1, 3)
    with pytest.raises(ValueError, match="before the first bpm"):
        timeline.points()


@pytest.mark.parametrize("bpm", [0, -1])
def test_tempo_must_be_positive(bpm: int) -> None:
    with pytest.raises(ValueError):
        Timeline(bpm)


def test_meter_range() -> None:
    for meter in (0, 65536):
        with pytest.raises(ValueError):
            Timeline(120, meter=meter)


def test_snap() -> None:
    timeline = Timeline(120, offset_ms=100)
    assert timeline.snap(ms(356.2)) == F(1, 2)
    assert timeline.snap(ms(270), divisor=3) == F(1, 3)
    with pytest.raises(ValueError):
        timeline.snap(ms(0), divisor=0)


def test_copy_is_independent() -> None:
    timeline = Timeline(120)
    copy = timeline.copy()
    copy.bpm(0, 60)
    copy.meter(0, 3)
    assert timeline.time(1) == ms(500)
    assert timeline.points()[0].meter == 4
    assert copy.time(1) == ms(1000)


@given(tempos, beats, beats)
def test_time_never_decreases(changes: dict[F, F], first: F, second: F) -> None:
    timeline = make(changes)
    low, high = sorted([first, second])
    assert timeline.time(low) <= timeline.time(high)


@given(tempos, beats, st.fractions(min_value=-1000, max_value=1000, max_denominator=1000))
def test_beat_inverts_time_up_to_rounding(changes: dict[F, F], beat: F, offset: F) -> None:
    timeline = make(changes, offset)
    time = timeline.time(beat)
    assert timeline.time(timeline.beat(time)) == time
    # Half a microsecond at the fastest tempo used here.
    assert abs(timeline.beat(time) - beat) <= F(1, 2) * F(400, 60_000_000)
    assert timeline.snap(time, beat.denominator) == beat
