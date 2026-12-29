"""What the test units switch of the target's supply, and what the pin assignment is given of this board: where each
switch stands, and the room the circuits take in front of the target's sides. The human approved each supply switch; a
new one needs the same (guideline U-2).

A board that has its pin assignment keeps it: a change here counts with `./x board build --force`.
"""

from enum import Enum, auto


class Supply(Enum):
    """What a test unit switches of the target's supply. VDD_P3, VDD_P4, VDD_ANA, and the inputs of the regulators
    follow VDD. VDD_BAT has to rise before VDD or with it (data sheet, section 3.5), so VDD is off until its tester
    switches it on.
    """

    VDD_P2 = auto()
    VDD_USB = auto()
    VDD_BAT = auto()
    VDD_BAT_LOWER = auto()  # below the 1.613 V at which the low-voltage detector trips at the latest (Table 92)
    VDD = auto()
    VDD_LOWER = auto()
    VBUS = auto()  # 5 V at USB1_VBUS


# The supply pins with a switch in front; a switch with more than one control has the others beside its line; a supply
# switched onto a wired pin has its switch in that pin's circuit. Of two that stand at no pin, the later one's lines lie
# further out: the smaller one's, VDD_BAT's, since it finds room nearer its tester, and the other's lines pass it by
SWITCHED = (Supply.VDD_P2, Supply.VDD_USB, Supply.VDD, Supply.VDD_BAT)
BESIDE = {Supply.VDD: (Supply.VDD_LOWER,), Supply.VDD_BAT: (Supply.VDD_BAT_LOWER,)}
ON_PIN = {Supply.VBUS: "USB1_VBUS"}
# The switches that stand at no pin: VDD's, since its rail reaches the target through its plane; and two of the three at
# the side with both USB ports and a crystal, which has no room for them: their rails run to their pins as tracks. In
# the order they are placed in
ASIDE = (Supply.VDD_BAT, Supply.VDD, Supply.VDD_USB)
# What stands in front of a side of the target shares the side's length (routing R-22): a side of the package in mm, and
# its pins; and, as on every board, what the layouts of the switches and of the circuits the chip fixes at their pins
# take of it. A second pin of a circuit has no lane of its own
# These pins' lines stay in order
SIDE = 23.0
PINS_A_SIDE = 43
SWITCH = {Supply.VDD_P2: 4.0, Supply.VDD_USB: 4.0, Supply.VDD_BAT: 4.0, Supply.VDD: 7.3}
CIRCUITS = {"USB1_VBUS": 4.0, "USB1_DM": 5.5, "USB1_DP": 0.0, "USB0_DP": 5.5, "USB0_DM": 0.0}
CIRCUITS |= {"P5_0": 3.6, "P5_1": 0.0, "P1_30": 4.8, "P1_31": 0.0}  # the crystals
# The pins of a rail with several that its switch can't stand at: the way to it leaves no room for the pin's capacitor,
# which takes three lanes (`place._close`). At 35 it stands in front of VDD_P4's pins beside
NO_ROOM: dict[Supply, tuple[int, ...]] = {Supply.VDD_P2: (19, 27)}
