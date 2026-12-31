"""What the test units switch of the target's supply, and what the pin assignment is given of this board: where each
switch stands, and the room the circuits take in front of the target's sides. The human approved each supply switch; a
new one needs the same (guideline U-2).

A board that has its pin assignment keeps it: a change here counts with `./x board build --force`.
"""

from enum import Enum, auto


class Supply(Enum):
    """What a test unit switches of the target's supply. The pin assignment places the switches: in
    front of the target's supply pins (`SWITCHED`), or in the circuit of the signal pin a supply is switched onto
    (`ON_PIN`).
    """

    VDDIO2 = auto()
    VDDUSB = auto()
    VDDA = auto()
    VDD = auto()
    VDD_LOWER = auto()
    VBAT = auto()
    VBUS = auto()  # 5 V at PA9


# The supply pins with a switch in front: a tester's line to the switch is in the pin assignment, in the order of the
# target's pins like every other line; of a rail with several pins the solver picks the one the switch stands at. A
# switch with more than one control (VDD's: off, and the lower voltage) has the others on the tester pins beside its
# line. A supply switched onto a wired pin (5 V onto PA9) has its switch in that pin's circuit, and its control on the
# tester pin beside the pin's line
SWITCHED = (Supply.VBAT, Supply.VDDA, Supply.VDDIO2, Supply.VDDUSB, Supply.VDD)
BESIDE = {Supply.VDD: (Supply.VDD_LOWER,)}
ON_PIN = {Supply.VBUS: "PA9"}
# A switch that stands at no pin, since its rail reaches the target through its plane: it stands beside its tester, and
# its line is the outermost of the tester's lines, at an end of the tester's stretch
ASIDE = (Supply.VDD,)
# What stands in front of a side of the target shares the side's length (routing R-22): a side of the package in mm,
# and its pins. What takes more of it than a line's lane and resistor (`pins.LANE`, `pins.RESISTOR`), in mm, as the rows
# measure the layouts (`place._things`): a supply's switch; and the circuits the chip fixes at their pins, a second pin
# of which has no lane of its own
SIDE = 25.9
PINS_A_SIDE = 36
SWITCH = {Supply.VBAT: 4.0, Supply.VDDA: 4.0, Supply.VDDIO2: 4.0, Supply.VDDUSB: 4.0, Supply.VDD: 7.3}
CIRCUITS = {"PA9": 4.0, "PA12": 5.5, "PA11": 0.0, "PA15": 7.0, "PB15": 7.0, "VLXSMPS": 6.1}
CIRCUITS |= {"PC14": 3.6, "PC15": 0.0, "PH0": 4.8, "PH1": 0.0}  # the crystals
# The pins of a rail with several that its switch can't stand at
NO_ROOM: dict[Supply, tuple[int, ...]] = {}
