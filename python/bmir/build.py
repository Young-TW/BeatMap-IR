"""Building, and turning native results into Python objects."""

from __future__ import annotations

import json
import os
from collections.abc import Iterable, Sequence
from dataclasses import dataclass
from pathlib import Path
from typing import TYPE_CHECKING, Any, Literal

from . import _native
from ._lower import Assets, Lowered, lower
from ._values import Time
from .chart import Chart
from .notes import Note
from .targets import SKIP, Target

if TYPE_CHECKING:
    from .song import Song

_SHOWN_ERRORS = 20


@dataclass(frozen=True)
class Diagnostic:
    """One problem or remark about a chart or its output."""

    severity: Literal["error", "warning", "info"]
    code: str
    """Stable identifier; use this instead of the message in programs."""
    message: str
    target: str | None = None
    """Target ID, or `None` when the problem does not depend on a game."""
    chart: str | None = None
    """Difficulty name."""
    note: Note | None = None
    related: tuple[Note, ...] = ()
    """Other notes involved, for example the hold which overlaps `note`."""
    time: Time | None = None
    path: str | None = None
    """JSON path in the BMIR chart, or the name of an output file."""

    @property
    def where(self) -> str | None:
        """The Python line which placed the note, such as `song.py:34`."""
        return None if self.note is None else self.note.where

    def __str__(self) -> str:
        context = " / ".join(part for part in (self.target, self.chart) if part)
        lines = [f"{self.code}  {context}".rstrip()]
        lines += [_describe(note, self.time) for note in (self.note,) if note]
        lines.append(f"  {self.message}")
        lines += [f"  see also{_describe(note, None)[1:]}" for note in self.related[:3]]
        return "\n".join(lines)


def _describe(note: Note, time: Time | None) -> str:
    at = f"{note.at.us} us" if isinstance(note.at, Time) else f"beat {note.at}"
    text = f"  {note.where or 'unknown line'}  {note.kind}, {at}, lane {note.lane}"
    return text if time is None else f"{text} ({time.us / 1_000_000:.3f} s)"


class BuildError(Exception):
    """A chart is invalid, or a build failed and wrote nothing."""

    def __init__(self, diagnostics: Sequence[Diagnostic]) -> None:
        self.diagnostics = tuple(diagnostics)
        """Every finding, including warnings."""
        super().__init__(self.diagnostics)

    @property
    def errors(self) -> tuple[Diagnostic, ...]:
        return tuple(found for found in self.diagnostics if found.severity == "error")

    def __str__(self) -> str:
        errors = self.errors
        parts = [str(error) for error in errors[:_SHOWN_ERRORS]]
        if len(errors) > _SHOWN_ERRORS:
            parts.append(f"... and {len(errors) - _SHOWN_ERRORS} more errors")
        return "\n".join([f"{len(errors)} error(s)", *parts])


@dataclass(frozen=True)
class AppliedLoss:
    """Content which one output format could not keep."""

    category: str
    notes: tuple[Note, ...]
    paths: tuple[str, ...]
    """JSON paths of the lost content."""


@dataclass(frozen=True)
class ChartReport:
    difficulty: str
    file: str
    """Name of the chart file inside the output."""
    losses: tuple[AppliedLoss, ...]
    quantization: dict[str, int]
    """How many values were rounded to the precision of the game."""


@dataclass(frozen=True)
class Output:
    target: str
    path: Path
    charts: tuple[ChartReport, ...]
    skipped: tuple[str, ...]
    """Difficulties left out by `adapt`."""


@dataclass(frozen=True)
class BuildReport:
    path: Path
    outputs: tuple[Output, ...]
    diagnostics: tuple[Diagnostic, ...]

    def __getitem__(self, target: str) -> Output:
        for output in self.outputs:
            if output.target == target:
                return output
        raise KeyError(target)


class _Plan:
    """All charts of one build after `adapt`, without duplicates."""

    def __init__(self, song: Song, targets: Iterable[Target]) -> None:
        self.targets = list(targets)
        self.charts: list[Chart] = []
        self.lowered: list[Lowered] = []
        self.assets = Assets()
        self.skipped: list[list[str]] = []
        self.selected: list[list[int]] = []
        for target in self.targets:
            if not isinstance(target, Target):
                raise TypeError(f"targets must be targets such as Osu(), not {target!r}")
        ids = [target.id for target in self.targets]
        for target_id in ids:
            if ids.count(target_id) > 1:
                raise ValueError(f"target {target_id} is listed twice")
        if not ids:
            raise ValueError("a build needs at least one target")
        if not song.charts:
            raise ValueError("the song has no charts")
        unchanged: dict[int, int] = {}
        for target in self.targets:
            selected, skipped = [], []
            for chart in song.charts:
                if target.adapt is None:
                    if id(chart) not in unchanged:
                        unchanged[id(chart)] = self.add(chart)
                    selected.append(unchanged[id(chart)])
                    continue
                adapted = target.adapt(chart.copy())
                if adapted is SKIP:
                    skipped.append(chart.difficulty)
                elif isinstance(adapted, Chart):
                    selected.append(self.add(adapted))
                else:
                    raise TypeError(
                        f"adapt of {target.id} must return a Chart or bmir.SKIP, not {adapted!r}"
                    )
            if not selected:
                raise ValueError(f"adapt of {target.id} skipped every chart")
            self.selected.append(selected)
            self.skipped.append(skipped)

    def add(self, chart: Chart) -> int:
        self.charts.append(chart)
        self.lowered.append(lower(chart, self.assets))
        return len(self.charts) - 1

    @property
    def data(self) -> list[bytes]:
        return [lowered.data for lowered in self.lowered]

    def json(self, archive: bool) -> str:
        targets = [
            {
                "id": target.id,
                "allow": target.permissions,
                "charts": selected,
                "skipped": skipped,
            }
            for target, selected, skipped in zip(
                self.targets, self.selected, self.skipped, strict=True
            )
        ]
        return json.dumps({"archive": archive, "targets": targets})

    def diagnostics(self, result: dict[str, Any]) -> tuple[Diagnostic, ...]:
        return tuple(
            _diagnostic(
                found,
                None if found["target"] is None else self.targets[found["target"]].id,
                None if found["chart"] is None else self.charts[found["chart"]],
                [] if found["chart"] is None else self.lowered[found["chart"]].notes,
            )
            for found in result["diagnostics"]
        )


def _notes(ids: Iterable[str | None], notes: list[Note]) -> tuple[Note, ...]:
    return tuple(notes[int(number) - 1] for number in ids if number is not None)


def _diagnostic(
    found: dict[str, Any], target: str | None, chart: Chart | None, notes: list[Note]
) -> Diagnostic:
    location = found["location"] or {}
    involved = _notes([location.get("object_id")], notes)
    time = location.get("time_us")
    if time is None and involved and chart is not None:
        time = chart.timeline.time(involved[0].at).us
    return Diagnostic(
        severity=found["severity"],
        code=found["code"],
        message=found["message"],
        target=target,
        chart=None if chart is None else chart.difficulty,
        note=involved[0] if involved else None,
        related=_notes((other["object_id"] for other in found["related"]), notes),
        time=None if time is None else Time(int(time)),
        path=location.get("json_path") or location.get("output_path"),
    )


def normalize(chart: Chart) -> bytes:
    lowered = lower(chart, Assets())
    data, result = _native.normalize(lowered.data)
    if data is None:
        raise BuildError(
            [
                _diagnostic(found, None, chart, lowered.notes)
                for found in json.loads(result)["diagnostics"]
            ]
        )
    return data


def check(song: Song, targets: Iterable[Target]) -> list[Diagnostic]:
    plan = _Plan(song, targets)
    return list(plan.diagnostics(json.loads(_native.check(plan.data, plan.json(True)))))


def build(
    song: Song,
    destination: str | os.PathLike[str],
    targets: Iterable[Target],
    *,
    archive: bool,
    replace: bool,
) -> BuildReport:
    plan = _Plan(song, targets)
    path = Path(destination)
    result = json.loads(
        _native.build(path, song.root, plan.data, plan.assets.memory, plan.json(archive), replace)
    )
    diagnostics = plan.diagnostics(result)
    if not result["ok"]:
        raise BuildError(diagnostics)
    outputs = tuple(
        Output(
            target=target.id,
            path=path / output["path"],
            charts=tuple(_chart_report(chart, plan) for chart in output["charts"]),
            skipped=tuple(skipped),
        )
        for target, skipped, output in zip(
            plan.targets, plan.skipped, result["outputs"], strict=True
        )
    )
    return BuildReport(path, outputs, diagnostics)


def _chart_report(result: dict[str, Any], plan: _Plan) -> ChartReport:
    notes = plan.lowered[result["chart"]].notes
    lowering = result["lowering"]
    return ChartReport(
        difficulty=plan.charts[result["chart"]].difficulty,
        file=result["file"],
        losses=tuple(
            AppliedLoss(
                category=loss["category"],
                notes=_notes(loss["object_ids"], notes),
                paths=tuple(
                    location["json_path"]
                    for location in loss["locations"]
                    if location["json_path"] is not None
                ),
            )
            for loss in lowering["losses"]
        ),
        quantization=lowering["quantization"],
    )
