"""The target's own circuit: the MCXN947 with what stands around it and the switches of its supply, and what the board's
circuit (`board.py`) and its simulation are given of the target's pins. DS is the data sheet, RM the reference manual.
"""

import parts as p
import switches
from circuit import GND, V2, V3, V5, Circuit, lay, switch
from supply import BESIDE, Supply
from target import TARGET

OWN_LAYOUT: set[str] = set()  # the lines whose resistor lies in another circuit's layout
CRYSTALS = {"P1_30": ("P1_31", p.CRYSTAL_24M), "P5_0": ("P5_1", p.CRYSTAL_32K)}  # 24 MHz is what USB1 needs
# The fast crystal's two load capacitors: each twice the crystal's load (10 pF) less what its pin, the open switch, and
# the track bring already, about 8 pF. The 32 kHz oscillator has its own, up to 30 pF each (DS Table 36)
LOADS = {p.CRYSTAL_24M.mpn: "10p"}
# The target's capacitors that stand in their pin's circuit in the row, each with its pin: the larger one of a pin that
# has two, and a line's, whose lane the line takes
IN_ROW = {"C_TARGET_VREF": "ANA_7", "C_TARGET_VDD_ANA_1": "VDD_ANA", "C_TARGET_VDD_SYS": "VDD_SYS"}
USB_PAIR = {"USB0_DP": "USB0_DM", "USB1_DM": "USB1_DP"}  # the later pin of each pair first, as the layout has them
CHANNELS = {"P1_30": 3, "P1_31": 2, "P5_0": 3, "P5_1": 2}  # of each crystal's switch; the rest take channel 2
# The order of some tester pins inside their blocks, rising GPIO by rising GPIO, as the parts in front of the target
# give the lines out without a crossing (a name: a pin's line, or the pin and one of its controls)
ORDERS = (
    ("USB0_DP PULL", "USB0_DP", "USB0_DP CONNECT", "USB0_DM", "USB0_DM PULL"),
    ("USB1_DM PULL", "USB1_DM", "USB1_DM CONNECT", "USB1_DP", "USB1_DP PULL"),
    ("P5_1", "P5_1 LINE", "P5_0 LINE", "P5_0"),
    ("P1_31", "P1_31 LINE", "P1_30 LINE", "P1_30"),
)
# The nets with a pad to probe them at
PROBES = {"GND": GND, "3V3": V3, "5V": V5, "VDD": "VDD", "SWDIO": "P0_0", "SWCLK": "P0_1"}
SWITCHED_RAILS = {"VDD_P2", "VDD_USB", "VDD_BAT"}
RAILS = {GND, V3, V5, V2, "VDD", "VDD_CORE", "VDD_SYS", "VBUS", *SWITCHED_RAILS}  # where a pin's circuit ends
# What needs no run of the simulation: the reference stands still
SETTLED: dict[str, str | None] = {"ANA_7": None}

LISTEN_ONLY: set[str] = set()  # ANA_7 too is driven by a tester, as the reference's input
# What each supply's switch does, by the levels of its tester pins (TPS2116 SLVSFG1A §7.3.1, TPS22917 SLVSDW8B, and
# `target_supply` for VDD_BAT); the switch on a pin's line is one of the pin's controls, by a name of its own
SWITCH_STATES = {
    "VDD": switches.VDD_STATES,
    "VDD_BAT": {
        "3.2V": {Supply.VDD_BAT: "high", Supply.VDD_BAT_LOWER: "low"},
        "1.46V": {Supply.VDD_BAT: "high", Supply.VDD_BAT_LOWER: "released"},
        "off": {Supply.VDD_BAT: "low", Supply.VDD_BAT_LOWER: "low"},
    },
} | {s.name: switches.rail_states(s) for s in (Supply.VDD_P2, Supply.VDD_USB)}
PIN_SWITCHES = {Supply.VBUS: "vbus_5v"}

# The supply pins that follow VDD (`supply.Supply`). VREFH always lies at VDD_ANA's level (DS, unused pins)
ON_VDD = ("VDD", "VDD_P3", "VDD_P4", "VDD_ANA", "VREFH", "VDD_DCDC", "VDD_LDO_SYS")


def target(c: Circuit) -> None:
    """The MCXN947 with what stands around it: NXP's power-efficient supply (RM 35.5.1), in which the switching
    regulator feeds the core and the core's linear regulator is bypassed (DS Table 17: its input at VDD_CORE). A
    capacitor per supply pin; the regulators' own by DS Tables 15 (6 to 30 uF) and 16 (1.4 to 4 uF); 220 nF at the
    reference's output (DS, VREF: always). The reset line has none, so that the chip's own resets stay visible.
    """
    c.block = "target"
    ground = {n: GND for n in TARGET.pins if n.startswith("VSS") or n == "VREFL"}
    supplies = dict.fromkeys(ON_VDD, "VDD") | {n: n for n in SWITCHED_RAILS} | {"VDD_SYS": "VDD_SYS"}
    supplies |= dict.fromkeys(("VDD_CORE", "VDD_LDO_CORE"), "VDD_CORE")
    lines = {n: n for n in TARGET.pins if n not in ground and n not in supplies}
    c.add("U_TARGET", TARGET, **supplies, **lines, **ground)
    c.add("L_TARGET", p.SMPS_COIL_1U5, **{"1": "DCDC_LX", "2": "VDD_CORE"})
    c.c("TARGET_VDD_CORE", "VDD_CORE", "10u", "10u", "100n", "100n", "100n")
    c.c("TARGET_VDD_BULK", "VDD", "10u")  # at VDD's switch, whose island takes it to every VDD pin
    for name in ("VDD", "VDD_P3", "VDD_P4"):
        c.c(f"TARGET_{name}", "VDD", *["100n"] * len(TARGET.pins[name]), at=f"U_TARGET.{name}")
    c.c("TARGET_VDD_ANA", "VDD", "1u", "100n", at="U_TARGET.VDD_ANA")
    c.c("TARGET_VREFH", "VDD", "100n", at="U_TARGET.VREFH")
    c.c("TARGET_VDD_DCDC", "VDD", "10u", at="U_TARGET.VDD_DCDC")
    c.c("TARGET_VDD_LDO_SYS", "VDD", "1u", at="U_TARGET.VDD_LDO_SYS")
    c.c("TARGET_VDD_SYS", "VDD_SYS", "2.2u")  # its regulator's own is all that hangs on it: one pin, no switched load
    c.c("TARGET_VDD_P2", "VDD_P2", "4.7u", *["100n"] * len(TARGET.pins["VDD_P2"]))
    c.c("TARGET_VDD_USB", "VDD_USB", "1u", "100n")
    c.c("TARGET_VDD_BAT", "VDD_BAT", "2.2u", "100n")
    c.c("TARGET_VREF", "ANA_7", "220n")
    # the switching regulator as one layout: its input capacitor, its coil, and what hangs on either end of the coil
    roles = {"C_TARGET_VDD_DCDC": "C", "L_TARGET": "L"}
    lay(c, "dcdc", "DCDC_LX", roles | {"C_TARGET_VDD_CORE_1": "C2", "C_TARGET_VDD_CORE_2": "C3"})
    switches.in_row(c, IN_ROW)


def target_supply(c: Circuit) -> None:
    """The switches of the target's supply (`switches.py`). VDD_BAT can rise first (DS 3.5), since each is off until its
    tester switches it on. VDD_P2 may rise by 1 V in 30 us at most (DS Table 9), which takes a capacitor at its switch.

    VDD_BAT: a regulator from the 3.3 V, which at the battery part's few mA needs next to no voltage of its own (TLV758P
    SBVS351D §5.5: 0.14 V at 500 mA). Its tester holds the lower end of a third resistor of its divider at ground for
    3.2 V, and lets go of it for 1.46 V: below what the detector trips at (1.613 V, DS Table 92) and above where the
    chip's battery part may start anew (1.36 V, DS Table 13).
    """
    c.block = "target"
    switches.vdd(c)
    on, lower = (switch(s) for s in (Supply.VDD_BAT, *BESIDE[Supply.VDD_BAT]))
    c.add("U_VDD_BAT", p.LDO_LOW, IN=V3, EN=on, GND=GND, OUT="VDD_BAT", FB="VDD_BAT_FB")
    c.r("VDD_BAT_TOP", "15k", "VDD_BAT", "VDD_BAT_FB")
    c.r("VDD_BAT_BOTTOM", "9.1k", "VDD_BAT_FB", GND)
    c.r("VDD_BAT_FULL", "4.7k", "VDD_BAT_FB", lower)
    c.c("VDD_BAT_IN", V3, "1u")
    roles = {"U_VDD_BAT": "U", "C_VDD_BAT_IN": "C", "C_TARGET_VDD_BAT_1": "CO"}
    roles |= {"R_VDD_BAT_TOP": "RT", "R_VDD_BAT_BOTTOM": "RB", "R_VDD_BAT_FULL": "RF"}
    lay(c, "battery_switch", "U_VDD_BAT", roles)

    switches.rail(c, Supply.VDD_P2, "VDD", rise="100p")
    switches.rail(c, Supply.VDD_USB, "VDD", at="U_VDD_USB")
    switches.on_pins(c)
