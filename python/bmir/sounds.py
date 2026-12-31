"""Assets and hitsounds."""

from __future__ import annotations

from collections.abc import Iterable
from dataclasses import dataclass, field
from pathlib import PurePath
from typing import Any, Literal, TypeAlias, get_args

from ._values import index

HitsoundFlag = Literal["normal", "whistle", "finish", "clap"]
SampleSet = Literal["normal", "soft", "drum"]
FLAGS: tuple[HitsoundFlag, ...] = get_args(HitsoundFlag)


@dataclass(frozen=True, slots=True)
class Asset:
    """A file whose contents were made in Python."""

    name: str
    """Relative path of the file, with `/` separators."""
    data: bytes = field(repr=False)

    def __post_init__(self) -> None:
        if not isinstance(self.name, str):
            raise TypeError(f"asset name must be a string, not {type(self.name).__name__}")
        if not isinstance(self.data, bytes | bytearray | memoryview):
            raise TypeError(f"asset data must be bytes, not {type(self.data).__name__}")
        object.__setattr__(self, "data", bytes(self.data))


AssetLike: TypeAlias = Asset | str | PurePath
"""An `Asset`, or the path of a file relative to `Song.root`."""


def asset(value: AssetLike, name: str = "asset") -> Asset | str:
    if isinstance(value, Asset | str):
        return value
    if isinstance(value, PurePath):
        return value.as_posix()
    raise TypeError(f"{name} must be an Asset or a path, not {type(value).__name__}")


def asset_path(value: Asset | str) -> str:
    return value.name if isinstance(value, Asset) else value


def _volume(value: int) -> int:
    value = index(value, "volume")
    if not 1 <= value <= 100:
        raise ValueError(f"volume must be 1 to 100, not {value}")
    return value


@dataclass(frozen=True, slots=True)
class Sample:
    """One playback of an audio file."""

    asset: AssetLike
    volume: int = 100
    unaffected_by_rate: bool = False
    """Keep the original speed when the player changes the song rate."""

    def __post_init__(self) -> None:
        object.__setattr__(self, "asset", asset(self.asset))
        object.__setattr__(self, "volume", _volume(self.volume))


SampleLike: TypeAlias = Sample | AssetLike | tuple[AssetLike, int]


def sample(value: SampleLike) -> Sample:
    if isinstance(value, Sample):
        return value
    if isinstance(value, tuple):
        return Sample(*value)
    return Sample(value)


@dataclass(frozen=True, slots=True)
class SoundBank:
    """Named game sounds such as `soft-hitclap2.wav`."""

    normal: SampleSet | None = None
    addition: SampleSet | None = None
    index: int = 0
    """Custom bank number; 0 selects the default sounds of the game."""
    volume: int | None = None

    def __post_init__(self) -> None:
        for value in (self.normal, self.addition):
            if value is not None and value not in get_args(SampleSet):
                raise ValueError(f"unknown sample set {value!r}")
        if index(self.index, "bank index") < 0:
            raise ValueError("bank index must not be negative")
        if self.volume is not None:
            _volume(self.volume)


@dataclass(frozen=True, slots=True)
class Sound:
    """What an object plays when it is hit."""

    flags: Iterable[HitsoundFlag] | HitsoundFlag = ()
    bank: SoundBank | None = None
    samples: Iterable[SampleLike] | SampleLike = ()

    def __post_init__(self) -> None:
        flags = frozenset([self.flags] if isinstance(self.flags, str) else self.flags)
        for flag in flags:
            if flag not in FLAGS:
                raise ValueError(f"unknown hitsound flag {flag!r}; use one of {', '.join(FLAGS)}")
        if isinstance(self.samples, Sample | Asset | str | PurePath):
            samples: tuple[Any, ...] = (self.samples,)
        else:
            samples = tuple(self.samples)
            # A lone (asset, volume) pair instead of a collection of samples.
            if len(samples) == 2 and isinstance(samples[1], int):
                samples = (samples,)
        object.__setattr__(self, "flags", flags)
        object.__setattr__(self, "samples", tuple(sample(value) for value in samples))
