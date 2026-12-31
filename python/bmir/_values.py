"""Exact numbers and positions."""

from __future__ import annotations

import math
import re
from dataclasses import dataclass
from decimal import Decimal
from fractions import Fraction
from numbers import Integral, Rational, Real
from typing import SupportsIndex, TypeAlias

Beat: TypeAlias = int | Fraction | Decimal | str | float
"""A number of beats. Floats must be short binary fractions such as 0.25."""

_NUMBER = re.compile(r"[+-]?\d+(\.\d+)?(/\d+(\.\d+)?)?", re.ASCII)
_MAX_FLOAT_DENOMINATOR = 4096


def exact(value: Beat, name: str = "value") -> Fraction:
    """Convert a number without rounding, or raise."""
    if isinstance(value, bool):
        raise TypeError(f"{name} must be a number, not bool")
    if isinstance(value, float):
        if not math.isfinite(value):
            raise ValueError(f"{name} must be finite, not {value!r}")
        result = Fraction(value)
        if result.denominator > _MAX_FLOAT_DENOMINATOR:
            raise ValueError(
                f"{name} {value!r} is a rounded float; "
                f'use a Fraction such as F(1, 3) or a string such as "1/3" or "128.03"'
            )
        return result
    if isinstance(value, str):
        text = value.strip()
        if not _NUMBER.fullmatch(text):
            raise ValueError(f"{name} {value!r} is not a number such as 3, 1.25, or 3/4")
        top, _, bottom = text.partition("/")
        if bottom and Fraction(bottom) == 0:
            raise ValueError(f"{name} {value!r} divides by zero")
        return Fraction(top) / Fraction(bottom or 1)
    if isinstance(value, Decimal):
        if not value.is_finite():
            raise ValueError(f"{name} must be finite, not {value}")
        return Fraction(value)
    if isinstance(value, Rational):
        return Fraction(int(value.numerator), int(value.denominator))
    raise TypeError(f"{name} must be a number, not {type(value).__name__}")


def positive(value: Beat, name: str) -> Fraction:
    result = exact(value, name)
    if result <= 0:
        raise ValueError(f"{name} must be greater than zero, not {value}")
    return result


def index(value: SupportsIndex, name: str) -> int:
    if isinstance(value, bool) or not hasattr(value, "__index__"):
        raise TypeError(f"{name} must be an integer, not {type(value).__name__}")
    return value.__index__()


def half_up(value: Fraction) -> int:
    """The rounding rule of BMIR: ties go toward positive infinity."""
    return math.floor(value + Fraction(1, 2))


@dataclass(frozen=True, order=True, slots=True)
class Time:
    """An absolute position in the audio, in microseconds."""

    us: int

    def __post_init__(self) -> None:
        object.__setattr__(self, "us", index(self.us, "microseconds"))

    @property
    def ms(self) -> Fraction:
        return Fraction(self.us, 1000)


Position: TypeAlias = Beat | Time
"""A beat, or an absolute time made with `ms` or `us`."""


def us(value: int) -> Time:
    """An absolute time in microseconds."""
    return Time(value)


def ms(value: Beat | Real) -> Time:
    """An absolute time in milliseconds, rounded to a microsecond.

    Any finite float is accepted because measured times are never exact.
    """
    if isinstance(value, Real) and not isinstance(value, Rational):
        number = float(value)
        if not math.isfinite(number):
            raise ValueError(f"milliseconds must be finite, not {value!r}")
        return Time(half_up(Fraction(number) * 1000))
    if isinstance(value, Integral):
        value = int(value)
    if isinstance(value, Decimal | str | int | Fraction):
        return Time(half_up(exact(value, "milliseconds") * 1000))
    raise TypeError(f"milliseconds must be a number, not {type(value).__name__}")


def position(value: Position, name: str = "position") -> Fraction | Time:
    return value if isinstance(value, Time) else exact(value, name)
