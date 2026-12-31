from __future__ import annotations

import json
from collections.abc import Callable
from fractions import Fraction as F
from pathlib import Path
from typing import Any

import pytest

from bmir import (
    Asset,
    BuildError,
    Chart,
    Note,
    Sample,
    Song,
    Sound,
    SoundBank,
    Time,
    _native,
    ms,
    rows,
)

from .conftest import ROOT


def dump(chart: Chart) -> dict[str, Any]:
    result: dict[str, Any] = json.loads(chart.to_bmir())
    return result


def test_the_python_api_can_express_the_complete_feature_fixture() -> None:
    song = Song(
        title="Features",
        title_unicode="特性",
        artist="Composer",
        artist_unicode="作曲者",
        creator="Mapper",
        source="BMIR",
        tags="features bmir",
        audio="audio.ogg",
        background=Path("bg.png"),
        banner="banner.png",
        video="video.mp4",
        video_start=ms(-250),
        preview=ms(4000),
        genre="Test",
        description="First line\nSecond line",
        map_set_id=22,
        bank_files=["soft-hitclap2.wav"],
        bpm=120,
        offset_ms=-1500,
    )
    song.timeline.bpm(19, 240)
    song.timeline.meter(19, 3)
    chart = song.chart("8K Everything", 8, od="8.2", hp=7, scratch=7, map_id=11)
    chart.lead_in_ms = 1000
    chart.countdown = "half"
    chart.countdown_offset = 1
    chart.epilepsy_warning = True
    chart.break_(ms(6000), ms(7000))
    chart.kiai(ms(4000), 19)
    chart.barlines(19, "hide_all")
    snare = Sample("snare.wav", 40, unaffected_by_rate=True)
    chart.play_sound(ms(3000), snare)
    chart.bookmark(ms(5000), "Drop", "#00FF00")
    chart.layer("Vocals", color="#0000ff")

    chart.scroll(ms(1000), 0)
    chart.scroll(ms(2000), "-1/2")
    chart.scroll(ms(3000), 1.5)
    chart.speed(ms(0), 1)
    chart.speed(ms(4000), 2)
    chart.global_scroll.scroll(ms(7000), 1)
    slow = chart.scroll_group("slow", initial="1/2", color="#ff8000")
    slow.scroll(ms(4000), "1/4")

    bank = SoundBank("soft", "soft", 2, 60)
    chart.tap(3, 0, sound=Sound({"clap", "whistle"}, bank))
    chart.hold(4, 3, 2, layer="Vocals")
    chart.tap(5, 7, sound=Sound(samples=[("kick.wav", 80), Sample("snare.wav", 50, True)]))
    chart.mine(7, 5)
    chart.mine(8, 6, 2)
    chart.tap(ms(5000), 1, group="slow")
    chart.tap(ms(9000), 2)

    fixture = (ROOT / "fixtures/core/valid/features.bmir").read_bytes()
    expected, _ = _native.normalize(fixture)
    assert expected is not None
    assert dump(chart) == json.loads(expected)
    assert chart.to_bmir() == expected


def test_plain_charts_stay_at_version_1_0(song: Song) -> None:
    chart = song.chart("Easy", 4)
    chart.tap(0, 0)
    assert dump(chart)["version"] == "1.0"
    chart.mine(1, 0, 1)
    assert dump(chart)["version"] == "1.1"


def test_positive_scroll_uses_the_basic_map(song: Song) -> None:
    chart = song.chart("Easy", 4)
    assert dump(chart)["scroll"] is None
    chart.scroll(4, "3/2")
    document = dump(chart)
    assert document["scroll"]["points"] == [{"at_us": "2000000", "multiplier": "3/2"}]
    assert "features" not in document
    chart.scroll(8, -1)
    document = dump(chart)
    assert document["scroll"] is None
    assert len(document["features"]["scroll"]["default"]["points"]) == 2


def test_clear_scroll_removes_groups_from_notes(song: Song) -> None:
    chart = song.chart("Easy", 4)
    chart.scroll_group("a").scroll(0, 0)
    chart.global_scroll.speed(0, 2)
    chart.tap(0, 0, group="a")
    chart.clear_scroll()
    document = dump(chart)
    assert document["scroll"] is None and "features" not in document


def test_place_returns_the_end_and_applies_names(song: Song) -> None:
    chart = song.chart("Easy", 4)
    chart.scroll_group("a")
    chart.layer("b")
    end = chart.place("1/2", rows("x... .x..", step="1/4") * 2, group="a", layer="b")
    assert end == F(3, 2)
    assert [note.at for note in chart.notes] == [F(1, 2), F(3, 4), 1, F(5, 4)]
    assert {(note.group, note.layer) for note in chart.notes} == {("a", "b")}


def test_notes_remember_the_calling_line(song: Song) -> None:
    chart = song.chart("Easy", 4)
    note = chart.tap(0, 0)
    assert note.where is not None and note.where.startswith("test_chart.py:")
    chart.place(1, rows("x..."))
    line = int(note.where.partition(":")[2])
    assert chart.notes[1].where == f"test_chart.py:{line + 2}"
    assert note == Note("tap", 0, 0)


def test_hold_ends(song: Song) -> None:
    chart = song.chart("Easy", 4)
    assert chart.hold(1, 0, "1/2").end == F(3, 2)
    assert chart.hold(ms(0), 1, end=ms(5)).end == Time(5000)
    assert chart.hold(0, 2, end=ms(5)).end == Time(5000)


Call = Callable[[Chart], object]


@pytest.mark.parametrize(
    "call",
    [
        lambda chart: chart.tap(0, 4),
        lambda chart: chart.tap(0, -1),
        lambda chart: chart.tap(1 / 3, 0),
        lambda chart: chart.tap(0, 0, group="missing"),
        lambda chart: chart.tap(0, 0, layer="missing"),
        lambda chart: chart.hold(0, 0, 0),
        lambda chart: chart.place(0, rows("x.")),
        lambda chart: chart.kiai(4, 4),
        lambda chart: chart.break_(ms(2), ms(1)),
        lambda chart: chart.barlines(0, "all"),
        lambda chart: chart.bookmark(0, color="red"),
        lambda chart: (chart.layer("a"), chart.layer("a")),
        lambda chart: (chart.scroll_group("a"), chart.scroll_group("a")),
        lambda chart: chart.play_sound(0, ("a.wav", 0)),
        lambda chart: setattr(chart, "od", "8.25"),
        lambda chart: setattr(chart, "hp", 11),
        lambda chart: chart.song.chart("", 0),
    ],
)
def test_invalid_values_fail_at_once(song: Song, call: Call) -> None:
    with pytest.raises(ValueError):
        call(song.chart("Easy", 4))


@pytest.mark.parametrize(
    "call",
    [
        lambda chart: chart.hold(0, 0),
        lambda chart: chart.hold(0, 0, 1, end=1),
        lambda chart: chart.hold(ms(0), 0, 1),
        lambda chart: chart.play_sound(0, 5),
    ],
)
def test_wrong_arguments_are_type_errors(song: Song, call: Call) -> None:
    with pytest.raises(TypeError):
        call(song.chart("Easy", 4))


def test_a_negative_lead_in_fails(song: Song) -> None:
    chart = song.chart("Easy", 4)
    chart.lead_in_ms = -1
    with pytest.raises(ValueError):
        chart.to_bmir()


def test_overlapping_notes_name_both_lines(song: Song) -> None:
    chart = song.chart("Easy", 4)
    hold = chart.hold(0, 0, 4)
    tap = chart.tap(2, 0)
    with pytest.raises(BuildError) as caught:
        chart.to_bmir()
    (error,) = caught.value.errors
    assert error.code == "E_BMIR_OBJECT_OVERLAP"
    assert (error.chart, error.target) == ("Easy", None)
    assert error.note is tap
    assert error.related == (hold,)
    assert error.time == ms(1000)
    assert tap.where is not None and hold.where is not None
    assert tap.where in str(caught.value) and hold.where in str(caught.value)


def test_copy_is_independent(song: Song) -> None:
    chart = song.chart("Easy", 4, od=5)
    chart.scroll_group("a")
    chart.layer("b")
    chart.tap(0, 0)
    before = chart.to_bmir()
    copy = chart.copy()
    assert copy.to_bmir() == before
    copy.tap(1, 1)
    copy.od = 9
    copy.timeline.bpm(0, 60)
    copy.scroll(0, 2)
    copy.global_scroll.scroll(0, 2)
    copy._groups["a"].scroll(0, 2)
    copy.layer("c")
    copy.kiai(0, 1)
    copy.break_(1, 2)
    copy.bookmark(0)
    copy.barlines(0, "hide_all")
    copy.play_sound(0, "a.wav")
    copy.extensions["a:b"] = 1
    assert chart.to_bmir() == before


def test_shared_samples_are_stored_once(song: Song) -> None:
    kick = Asset("kick.wav", b"kick")
    chart = song.chart("Easy", 4)
    chart.tap(0, 0, sound=Sound(samples=(kick, 80)))
    chart.tap(1, 0, sound=Sound(samples=kick))
    chart.play_sound(2, Asset("kick.wav", b"kick"))
    sounds = dump(chart)["features"]["sounds"]
    assert len(sounds["samples"]) == 1
    assert sounds["objects"]["1"]["samples"] == [{"sample": 0, "volume": 80}]


def test_conflicting_assets_are_rejected(song: Song) -> None:
    for other in (Asset("audio.wav", b"other"), "audio.wav"):
        chart = song.chart("Easy", 4)
        chart.play_sound(0, other)
        with pytest.raises(ValueError, match=r"audio\.wav"):
            chart.to_bmir()


def test_invalid_sounds() -> None:
    for make in (
        lambda: Sound("boom"),  # type: ignore[arg-type]
        lambda: Sample("a.wav", 101),
        lambda: SoundBank("loud"),  # type: ignore[arg-type]
        lambda: SoundBank(index=-1),
        lambda: SoundBank(volume=0),
    ):
        with pytest.raises(ValueError):
            make()
    with pytest.raises(TypeError):
        Asset("a.wav", "text")  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        Asset(5, b"")  # type: ignore[arg-type]


def test_numpy_like_values_work(song: Song) -> None:
    class Index:
        def __index__(self) -> int:
            return 2

    chart = song.chart("Easy", 4)
    assert chart.tap(0, Index()).lane == 2  # type: ignore[arg-type]


def test_repr(song: Song) -> None:
    chart = song.chart("Easy", 4)
    assert repr(chart) == "<Chart 'Easy': 4 keys, 0 notes>"
    assert repr(song) == "<Song 'Artist' - 'Song': 1 charts>"
