"""What a formula settles of this board's own (guideline S-3): the levels and the ramps of the target's supply, and the
crystal beside the tester's clock. Each gives its worst case and the limit it has to keep. DS is the data sheet.
"""

from typing import TYPE_CHECKING

import models as m
from formulas import Result, crystal, divider, number, ohm, vdd

if TYPE_CHECKING:
    from circuit import Circuit

LOW_BATTERY = (1.36, 1.613)  # V: the battery part's reset at most, and its detector's trip at least (DS Tables 13, 92)
FULL_BATTERY = (1.71, 3.6)  # V, VDD_BAT's range (DS Table 8)
RISE = 1.6e6  # s/F: the load switch's rise from 10 to 90 % at 3.6 V, for its capacitor (SLVSDW8B §7.6)
RISE_MOST = 1 / 30e-6  # V/s, VDD_P2's (DS Table 9)
PIN_F = 7e-12  # F, a pin of the target (DS, CIN_D)


def supply(c: Circuit) -> list[Result]:
    """The levels of VDD_BAT, and how fast VDD_P2 rises."""
    bottom, full = ohm(c, "R_VDD_BAT_BOTTOM"), ohm(c, "R_VDD_BAT_FULL")
    top = ohm(c, "R_VDD_BAT_TOP")
    both = bottom * full / (bottom + full)
    rise = next(i for i in c.items if i.ref == "C_VDD_P2_RISE")
    slope = 0.8 * m.V3["fast"] / (RISE * number(rise.part.value) * 0.95)
    return [
        Result("VDD_BAT's lower level", divider(top, bottom), LOW_BATTERY, "V"),
        Result("VDD_BAT's full level", divider(top, both), FULL_BATTERY, "V"),
        Result("VDD_P2's rise", (0, slope / 1e3), (0, RISE_MOST / 1e3), "V/ms"),
    ]


def check(c: Circuit) -> list[Result]:
    """Every formula of this board."""
    return [*vdd(c, "VDD_P2", "VDD_USB"), *supply(c), *crystal(c, "P1_31", 24e6, PIN_F)]
