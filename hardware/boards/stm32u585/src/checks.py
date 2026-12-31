"""What a formula settles of this board's own (guideline S-3): the target's supply, and the crystal beside the
tester's clock. Each gives its worst case and the limit it has to keep.
"""

from typing import TYPE_CHECKING

import models as m
from formulas import Result, capacitance, crystal, vdd

if TYPE_CHECKING:
    from circuit import Circuit

FED_BY_VDD = ("VDDA", "VDDIO2", "VDDUSB")
HOLDING = (*FED_BY_VDD, "VREF+")  # they can stand higher than VDD for a moment as it falls


def check(c: Circuit) -> list[Result]:
    """Every formula of this board. DS13086 §3.9.2: as VDD falls, what the other rails still hold may give the chip at
    most 1 mJ.
    """
    energy = sum(capacitance(c, n) for n in HOLDING) * m.V3["fast"] ** 2 / 2
    left = Result("energy left in the other rails as VDD falls", (0, energy * 1e3), (0, 1), "mJ")
    return [left, *vdd(c, *FED_BY_VDD), *crystal(c, "PH1", 16e6, 5e-12)]
