from __future__ import annotations

import math
from decimal import Decimal
from fractions import Fraction as F
from typing import Any

import pytest

from bmir import Time, ms, us
from bmir._values import exact, half_up


@pytest.mark.parametrize(
    ("value", "expected"),
    [
        (3, F(3)),
        (-2, F(-2)),
        (F(1, 3), F(1, 3)),
        (Decimal("128.03"), F(12803, 100)),
        ("3", F(3)),
        (" -1.25 ", F(-5, 4)),
        ("3/4", F(3, 4)),
        ("1.5/0.5", F(3)),
        (0.25, F(1, 4)),
        (174.5, F(349, 2)),
    ],
)
def test_exact_numbers(value: Any, expected: F) -> None:
    assert exact(value) == expected


@pytest.mark.parametrize("value", [1 / 3, 0.1, 128.03, math.nan, math.inf])
def test_rounded_floats_are_rejected(value: float) -> None:
    with pytest.raises(ValueError, match=r"finite|Fraction"):
        exact(value)


@pytest.mark.parametrize("value", ["", "abc", "1e3", "1/0", "1/2/3", "٣", Decimal("NaN")])
def test_malformed_numbers_are_rejected(value: Any) -> None:
    with pytest.raises(ValueError):
        exact(value)


@pytest.mark.parametrize("value", [True, None, [1], 1j])
def test_other_types_are_rejected(value: Any) -> None:
    with pytest.raises(TypeError):
        exact(value)


def test_absolute_times_round_half_up() -> None:
    assert ms(1.5) == Time(1500)
    assert ms("0.0005") == us(1)
    assert ms("-0.0005") == us(0)
    assert ms(1234.56789) == us(1234568)
    assert half_up(F(-3, 2)) == -1
    assert us(1500).ms == F(3, 2)


@pytest.mark.parametrize("value", [math.nan, math.inf])
def test_absolute_times_are_finite(value: float) -> None:
    with pytest.raises(ValueError):
        ms(value)


def test_microseconds_are_integers() -> None:
    with pytest.raises(TypeError):
        us(1.5)  # type: ignore[arg-type]
    with pytest.raises(TypeError):
        ms(None)  # type: ignore[arg-type]
