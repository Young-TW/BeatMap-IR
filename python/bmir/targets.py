"""Output formats and how a chart is changed for each of them."""

from __future__ import annotations

import json
from collections.abc import Callable, Iterable
from dataclasses import dataclass, field
from enum import Enum
from functools import cache
from typing import Any, ClassVar, Final, Literal, TypeAlias, get_args

from . import _native
from .chart import Chart

Loss = Literal["drop-mines", "drop-scroll", "clamp-scroll"]


class _Skip(Enum):
    SKIP = "SKIP"

    def __repr__(self) -> str:
        return "bmir.SKIP"


SKIP: Final = _Skip.SKIP
"""Returned by `adapt` to leave a chart out of one target."""

Adapt: TypeAlias = Callable[[Chart], Chart | Literal[_Skip.SKIP]]


@cache
def _descriptors() -> dict[str, dict[str, Any]]:
    return {target["id"]: target for target in json.loads(_native.targets())["targets"]}


@dataclass(frozen=True)
class Target:
    """An output format. Use one of the subclasses."""

    id: ClassVar[str]

    adapt: Adapt | None = field(default=None, kw_only=True)
    """Changes a private copy of every chart before it is written."""

    def __post_init__(self) -> None:
        if not hasattr(self, "id"):
            raise TypeError("use a concrete target such as Osu() or Quaver()")

    @property
    def permissions(self) -> list[str]:
        return []


@dataclass(frozen=True)
class GameTarget(Target):
    allow: Iterable[Loss] = field(default=(), kw_only=True)
    """Losses which the format may cause: drop-mines, drop-scroll, clamp-scroll."""

    def __post_init__(self) -> None:
        super().__post_init__()
        allowed = frozenset([self.allow] if isinstance(self.allow, str) else self.allow)
        for loss in allowed:
            if loss not in get_args(Loss):
                raise ValueError(f"unknown loss {loss!r}; use one of {', '.join(get_args(Loss))}")
        object.__setattr__(self, "allow", allowed)

    @property
    def permissions(self) -> list[str]:
        return sorted(self.allow)

    @property
    def info(self) -> dict[str, Any]:
        """Capabilities, as printed by `bmir targets --json`."""
        return _descriptors()[self.id]


@dataclass(frozen=True)
class Osu(GameTarget):
    """osu!mania with one stage, 1 to 10 keys."""

    id = "osu-mania-v14"


@dataclass(frozen=True)
class OsuDual(GameTarget):
    """osu!mania with two equal stages, 12 to 20 keys."""

    id = "osu-mania-dual-v14"


@dataclass(frozen=True)
class Quaver(GameTarget):
    """Quaver, 1 to 10 keys and an optional scratch lane."""

    id = "quaver-v1"


@dataclass(frozen=True)
class OverKeyOsu(GameTarget):
    """OverKey reading an `.osu` file."""

    id = "overkey-osu-v1"


@dataclass(frozen=True)
class OverKeyQua(GameTarget):
    """OverKey reading a `.qua` file, with all scroll features."""

    id = "overkey-qua-v1"


@dataclass(frozen=True)
class Bmir(Target):
    """Uncompressed `.bmir` files and their assets."""

    id = "bmir"
