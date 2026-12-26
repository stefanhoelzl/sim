"""What a formula settles (guideline S-3): the USB-PD levels and the measured voltages; the board's own are in its
`checks.py`. Each gives its worst case and the limit it has to keep.
"""

import itertools
from dataclasses import dataclass
from typing import override

import models as m
import parts as p
from circuit import GND, Circuit
from target import MEASURED, SOURCE
from units import UNITS

SPREAD = 0.01  # of the resistors
LEAK = 1e-6  # A, a tester pin (RP2350 datasheet Table 1683)
SEND_OHM = {"slow": 0.5 / 12e-3, "fast": 0.25 / 12e-3}  # a tester pin at its 12 mA setting
ROLE = 5.1e3  # Ohm, the role resistor on either side of a CC line


@dataclass(frozen=True)
class Result:
    """One check: its worst value against its limits."""

    name: str
    worst: tuple[float, float]  # the least and the most it can be
    limits: tuple[float, float]
    unit: str

    @property
    def holds(self) -> bool:
        """Whether it stays within its limits."""
        return self.limits[0] <= self.worst[0] and self.worst[1] <= self.limits[1]

    @override
    def __str__(self) -> str:
        """The check as a line."""
        (a, b), (low, high) = self.worst, self.limits
        verdict = "ok  " if self.holds else "FAIL"
        return f"{verdict} {self.name}: {a:.3g} to {b:.3g} {self.unit}, limit {low:.3g} to {high:.3g}"


def number(value: str) -> float:
    """A part's value: `4.7u`, `15k`."""
    scale = {"p": 1e-12, "n": 1e-9, "u": 1e-6, "k": 1e3}.get(value[-1])
    return float(value) if scale is None else float(value[:-1]) * scale


def capacitance(c: Circuit, net: str) -> float:
    """The capacitors from a net to GND."""
    return sum(
        number(i.part.value) for i in c.items if i.part in p.CAPACITORS.values() and set(i.nets.values()) == {net, GND}
    )


def ohm(c: Circuit, ref: str) -> float:
    """A resistor's value."""
    return number(next(i.part.value for i in c.items if i.ref == ref))


def power_delivery(c: Circuit) -> list[Result]:
    """The level a CC line is driven to, with or without either side's role resistor. The tester sends for tests, so
    it may miss USB PD's 1.05 V by a little; the comparator and the target read it all the same.
    """
    levels = []
    for item in c.items:
        if not item.ref.endswith("_SEND"):
            continue
        high, low = ohm(c, item.ref), ohm(c, item.ref.replace("SEND", "LOW"))
        ends = ("slow", "fast")
        for v3, r, up, down, s in itertools.product(ends, ends, (0, 1 / ROLE), (0, 1 / ROLE), (-SPREAD, SPREAD)):
            a, b = 1 / (high * (1 + s) + SEND_OHM[r]), 1 / (low * (1 - s) + SEND_OHM[r])
            levels.append(m.V3[v3] * (a + up) / (a + b + up + down))
    return [Result("USB-PD level sent", (min(levels), max(levels)), (1.0, 1.25), "V")] if levels else []


def voltages() -> list[Result]:
    """How far a measured voltage can be off: the tester's reference is its supply, and its leakage flows through the
    line and the source.
    """
    error = MEASURED * (m.V3["fast"] / 3.3 - 1) + LEAK * SOURCE
    asked = [u.needs.voltage for u in UNITS if u.needs.voltage is not None]
    return [Result("error of a measured voltage", (0, error), (0, min(asked)), "V")]


def check(c: Circuit) -> list[Result]:
    """Every formula of the library."""
    return [*power_delivery(c), *voltages()]
