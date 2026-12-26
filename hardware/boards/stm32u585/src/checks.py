"""What a formula settles of this board's own (guideline S-3): the target's supply, and the crystal beside the
tester's clock. Each gives its worst case and the limit it has to keep.
"""

import math
from typing import TYPE_CHECKING

import models as m
from formulas import SPREAD, Result, capacitance, ohm
from target import V_LOWER

if TYPE_CHECKING:
    from circuit import Circuit

FED_BY_VDD = ("VDDIO2", "VDDUSB", "VREF+")  # they can stand higher than VDD for a moment as it falls
REFERENCE = 0.55  # V, the 2.3 V regulator's, which spreads as the resistors do (SBVS351D §5.5)
CRYSTAL_OHM, CRYSTAL_MOST, CRYSTAL_HZ = 50.0, 200e-6, 16e6  # X322516MLB4SI's resistance, drive limit (W), frequency
DUTY = 0.45  # DS13086 Table 78: what OSC_IN takes at worst


def supply(c: Circuit) -> list[Result]:
    """VDD's fall and its lower level. DS13086 §3.9.2: as VDD falls, what the other rails still hold may give the chip
    at most 1 mJ. The level has to lie where the simulation takes it.
    """
    energy = sum(capacitance(c, n) for n in FED_BY_VDD) * m.V3["fast"] ** 2 / 2
    ratio = ohm(c, "R_2V3_TOP") / ohm(c, "R_2V3_BOTTOM")
    low, high = (REFERENCE * (1 + s * SPREAD) * (1 + ratio * (1 + s * SPREAD) / (1 - s * SPREAD)) for s in (-1, 1))
    everything = sum(capacitance(c, n) for n in ("VDD", *FED_BY_VDD[:2]))
    empty = ohm(c, "R_VDD_EMPTY") * everything * math.log(m.V3["fast"] / 0.1)
    return [
        Result("energy left in the other rails as VDD falls", (0, energy * 1e3), (0, 1), "mJ"),
        Result("VDD's lower level", (low, high), (V_LOWER["slow"], V_LOWER["fast"]), "V"),
        Result("time until VDD is under 0.1 V", (0, empty * 1e3), (0, 100), "ms"),
    ]


def crystal() -> list[Result]:
    """What the tester's clock puts into the fast crystal, which stays on its pins. The worst clock that isn't the
    crystal's own frequency is half of it: its second harmonic, as strong as its duty is uneven. The current through
    the crystal flows on through what hangs on its far pin.
    """
    farad = 5e-12 + m.TESTER_F + m.SWITCH_F * 2 + m.DELAY / m.OHM * 250
    harmonic = m.V3["fast"] / math.pi * math.sin(2 * math.pi * DUTY) / math.sqrt(2)
    watt = (harmonic * 2 * math.pi * CRYSTAL_HZ * farad) ** 2 * CRYSTAL_OHM
    name = "power in the fast crystal from the tester's clock"
    return [Result(name, (0, watt * 1e6), (0, CRYSTAL_MOST * 1e6), "uW")]


def check(c: Circuit) -> list[Result]:
    """Every formula of this board."""
    return [*supply(c), *crystal()]
