from __future__ import annotations

import json
import subprocess
import sys
import zipfile
from collections.abc import Callable
from dataclasses import replace
from pathlib import Path
from typing import Any

import pytest

from bmir import (
    SKIP,
    Asset,
    Bmir,
    BuildError,
    Chart,
    Note,
    Osu,
    OsuDual,
    OverKeyOsu,
    OverKeyQua,
    Quaver,
    Sample,
    Song,
    Sound,
    SoundBank,
    Target,
    ms,
    rows,
)

from .conftest import ROOT

GAMES = [Osu, Quaver, OverKeyOsu, OverKeyQua]


def files(path: Path) -> list[str]:
    return sorted(str(file.relative_to(path)) for file in path.rglob("*") if file.is_file())


def read(archive: Path, suffix: str) -> str:
    with zipfile.ZipFile(archive) as opened:
        (name,) = [name for name in opened.namelist() if name.endswith(suffix)]
        return opened.read(name).decode()


def easy(song: Song, difficulty: str = "Easy", keys: int = 4) -> Chart:
    chart = song.chart(difficulty, keys)
    chart.tap(0, 0)
    chart.hold(1, 1, 2)
    return chart


def test_one_song_for_every_game(song: Song, tmp_path: Path) -> None:
    easy(song)
    easy(song, "Seven", 7)
    dist = tmp_path / "dist"
    report = song.build(dist, [game() for game in GAMES] + [Bmir()])
    assert files(dist) == [
        "bmir-build.json",
        "bmir/Artist-Song-Easy.bmir",
        "bmir/Artist-Song-Seven.bmir",
        "bmir/audio.wav",
        "osu-mania-v14.osz",
        "overkey-osu-v1.osz",
        "overkey-qua-v1.qp",
        "quaver-v1.qp",
    ]
    assert report.path == dist
    assert report["quaver-v1"].path == dist / "quaver-v1.qp"
    assert [chart.file for chart in report["quaver-v1"].charts] == [
        "Artist-Song-Easy.qua",
        "Artist-Song-Seven.qua",
    ]
    assert (dist / "bmir/Artist-Song-Easy.bmir").read_bytes() == song.charts[0].to_bmir()
    osu = read(dist / "osu-mania-v14.osz", "Easy.osu")
    assert "64,192,0,1,0,0:0:0:0:" in osu
    assert "192,192,500,128,0,1500:0:0:0:0:" in osu
    with pytest.raises(KeyError):
        report["osu-mania-dual-v14"]


def test_directories_instead_of_archives(song: Song, tmp_path: Path) -> None:
    easy(song)
    song.build(tmp_path / "dist", [Osu()], archive=False)
    assert files(tmp_path / "dist") == [
        "bmir-build.json",
        "osu-mania-v14/Artist-Song-Easy.osu",
        "osu-mania-v14/audio.wav",
    ]


def test_assets_are_read_below_the_root(song: Song, tmp_path: Path) -> None:
    song.background = "images/bg.png"
    easy(song)
    with pytest.raises(BuildError) as caught:
        song.build(tmp_path / "dist", [Quaver()])
    assert caught.value.errors[0].code == "E_CLI_ASSET_NOT_FOUND"
    assert caught.value.errors[0].target == "quaver-v1"
    (tmp_path / "images").mkdir()
    (tmp_path / "images/bg.png").write_bytes(b"image")
    song.build(tmp_path / "dist", [Quaver()])
    with zipfile.ZipFile(tmp_path / "dist/quaver-v1.qp") as opened:
        assert opened.read("bg.png") == b"image"


def test_a_failure_writes_nothing_and_names_the_line(song: Song, tmp_path: Path) -> None:
    easy(song)
    chart = easy(song, "Mines")
    mine = chart.mine(4, 2)
    with pytest.raises(BuildError) as caught:
        song.build(tmp_path / "dist", [Quaver(), Osu(), OverKeyQua()])
    errors = caught.value.errors
    assert [(error.code, error.target, error.chart) for error in errors] == [
        ("E_TARGET_OBJECT_KIND", "osu-mania-v14", "Mines"),
        ("E_TARGET_OBJECT_KIND", "overkey-qua-v1", "Mines"),
    ]
    assert all(error.note is mine and error.where == mine.where for error in errors)
    text = str(caught.value)
    assert text.startswith("2 error(s)\nE_TARGET_OBJECT_KIND  osu-mania-v14 / Mines\n")
    assert f"{mine.where}  mine, beat 4, lane 2 (2.000 s)" in text
    assert files(tmp_path) == []


def test_long_error_lists_are_shortened(song: Song) -> None:
    chart = song.chart("Mines", 4)
    for beat in range(30):
        chart.mine(beat, 0)
    error = BuildError(song.check([Osu()]))
    assert len(error.errors) >= 30
    assert "more errors" in str(error)


def test_losses_are_reported_as_notes(song: Song, tmp_path: Path) -> None:
    chart = easy(song)
    mine = chart.mine(4, 2)
    chart.scroll(0, 100)
    report = song.build(tmp_path / "dist", [Osu(allow={"drop-mines", "clamp-scroll"})])
    losses = {loss.category: loss for loss in report["osu-mania-v14"].charts[0].losses}
    assert losses["drop-mines"].notes == (mine,)
    assert losses["clamp-scroll"].paths
    assert {found.code for found in report.diagnostics} >= {"W_DROP_MINES", "W_CLAMP_SCROLL"}


def test_adapt_changes_only_its_own_target(song: Song, tmp_path: Path) -> None:
    chart = easy(song)
    chart.mine(4, 2)
    chart.timeline.meter(0, 5)
    before = chart.to_bmir()

    def mines_to_taps(chart: Chart) -> Chart:
        chart.notes = [
            Note("tap", note.at, note.lane) if note.kind == "mine" else note for note in chart.notes
        ]
        return chart

    def common_time(chart: Chart) -> Chart:
        chart.timeline.meter(0, 4)
        return chart

    song.build(tmp_path / "dist", [Osu(adapt=mines_to_taps), Quaver(adapt=common_time)])
    assert "320,192,2000,1," in read(tmp_path / "dist/osu-mania-v14.osz", ".osu")
    qua = read(tmp_path / "dist/quaver-v1.qp", ".qua")
    assert "Mine" in qua
    assert chart.to_bmir() == before


def test_adapt_can_skip_charts(song: Song, tmp_path: Path) -> None:
    easy(song)
    easy(song, "Wide", 16)

    def single(chart: Chart) -> Any:
        return SKIP if chart.keys > 10 else chart

    def dual(chart: Chart) -> Any:
        return chart if chart.keys > 10 else SKIP

    report = song.build(tmp_path / "dist", [Osu(adapt=single), OsuDual(adapt=dual)])
    assert report["osu-mania-v14"].skipped == ("Wide",)
    assert report["osu-mania-dual-v14"].skipped == ("Easy",)
    manifest = json.loads((tmp_path / "dist/bmir-build.json").read_text())
    assert manifest["outputs"][0]["skipped"] == ["Wide"]
    assert repr(SKIP) == "bmir.SKIP"


def test_adapt_must_return_something(song: Song) -> None:
    easy(song)
    with pytest.raises(TypeError, match="must return a Chart"):
        song.check([Osu(adapt=lambda chart: None)])  # type: ignore[arg-type,return-value]
    with pytest.raises(ValueError, match="skipped every chart"):
        song.check([Osu(adapt=lambda chart: SKIP)])


def test_invalid_builds(song: Song) -> None:
    with pytest.raises(ValueError, match="no charts"):
        song.check([Osu()])
    easy(song)
    with pytest.raises(ValueError, match="at least one target"):
        song.check([])
    with pytest.raises(ValueError, match="twice"):
        song.check([Osu(), Osu(allow={"drop-mines"})])
    with pytest.raises(TypeError):
        song.check(["quaver-v1"])  # type: ignore[list-item]
    with pytest.raises(ValueError, match="unknown loss"):
        Osu(allow={"drop-notes"})  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        Target()


def test_replace(song: Song, tmp_path: Path) -> None:
    dist = tmp_path / "dist"
    chart = easy(song)
    song.build(dist, [Quaver()], replace=True)
    with pytest.raises(BuildError, match="E_CLI_DEST_EXISTS"):
        song.build(dist, [Quaver()])
    chart.tap(8, 3)
    song.build(dist, [Quaver()], replace=True)
    assert "StartTime: 4000" in read(dist / "quaver-v1.qp", ".qua")

    (dist / "notes.txt").write_text("mine")
    with pytest.raises(BuildError, match="E_CLI_DEST_MODIFIED"):
        song.build(dist, [Quaver()], replace=True)
    assert (dist / "notes.txt").read_text() == "mine"


def test_builds_are_reproducible(song: Song, tmp_path: Path) -> None:
    easy(song)
    for name in ("a", "b"):
        song.build(tmp_path / name, [Osu(), Quaver()])
    for file in files(tmp_path / "a"):
        assert (tmp_path / "a" / file).read_bytes() == (tmp_path / "b" / file).read_bytes()


def test_check_does_not_need_files(song: Song) -> None:
    song.background = "missing.png"
    easy(song)
    assert not [found for found in song.check([Quaver()]) if found.severity == "error"]


def test_target_information_comes_from_rust() -> None:
    assert Quaver().info["id"] == "quaver-v1"
    assert "mine" in Quaver().info["object_kinds"]
    assert "mine" not in Osu().info["object_kinds"]


def use_everything(chart: Chart) -> None:
    kick = Asset("kick.wav", b"kick")
    chart.scroll_group("fast", initial=2)
    chart.layer("Drums")
    chart.scroll(4, "3/2")
    chart.kiai(4, 8)
    chart.break_(20, 24)
    chart.barlines(0, "omit_first")
    chart.bookmark(4, "Drop", "#ffffff")
    chart.play_sound(2, Sample(kick, 50))
    chart.countdown = "normal"
    chart.lead_in_ms = 500
    chart.epilepsy_warning = True
    chart.extensions["test:data"] = {"value": [1, 2.5, None]}
    end = chart.place(0, rows("x... [... ].x. ...x"), layer="Drums")
    chart.tap(end, 0, sound=Sound("clap", SoundBank("soft"), kick), group="fast")
    chart.tap(ms(10_000), 1)


@pytest.mark.parametrize("game", GAMES)
def test_every_feature_reaches_every_game(
    song: Song, tmp_path: Path, game: Callable[..., Target]
) -> None:
    use_everything(song.chart("Everything", 4, od=7, hp=6, map_id=1))
    supports_groups = "scroll_groups" in game().info["features"]  # type: ignore[attr-defined]
    allow = set() if supports_groups else {"drop-scroll"}
    song.build(tmp_path / "dist", [game(allow=allow), Bmir()])


def test_dual_stage(song: Song, tmp_path: Path) -> None:
    chart = song.chart("Dual", 16, stages=(8, 8))
    chart.tap(0, 15)
    report = song.build(tmp_path / "dist", [OsuDual()])
    assert not [loss for loss in report["osu-mania-dual-v14"].charts[0].losses]


def test_invalid_scratch_is_reported_by_rust(song: Song) -> None:
    song.chart("Easy", 4, scratch=4).tap(0, 0)
    errors = [found for found in song.check([Quaver()]) if found.severity == "error"]
    assert errors[0].code == "E_BMIR_FEATURE"
    assert errors[0].path == "$.features.layout.scratch_lane"


def test_notes_can_be_edited_directly(song: Song) -> None:
    chart = easy(song)
    chart.notes = [replace(note, lane=3 - note.lane) for note in chart.notes]
    assert [item["lane"] for item in json.loads(chart.to_bmir())["objects"]] == [3, 2]
    chart.notes.append(Note("tap", 9, 7))
    with pytest.raises(BuildError, match="E_BMIR_LANE_RANGE"):
        chart.to_bmir()


def test_the_example_runs_twice(tmp_path: Path) -> None:
    for _ in range(2):
        subprocess.run(
            [sys.executable, ROOT / "python/examples/demo.py", tmp_path / "dist"], check=True
        )
    assert files(tmp_path / "dist") == [
        "bmir-build.json",
        "osu-mania-v14.osz",
        "overkey-qua-v1.qp",
        "quaver-v1.qp",
    ]
    assert "448,192,3667,128,0,4333:" in read(tmp_path / "dist/osu-mania-v14.osz", "4K_Hard.osu")
