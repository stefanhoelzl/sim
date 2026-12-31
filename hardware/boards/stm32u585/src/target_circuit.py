"""The target's own circuit: the STM32U585 with what stands around it and the switches of its supply, and what the
board's circuit (`board.py`) and its simulation are given of the target's pins.
"""

import parts as p
import switches
from circuit import GND, V3, V5, Circuit, lay
from supply import Supply
from target import TARGET

OWN_LAYOUT = {"VLXSMPS"}  # its line's resistor lies in the switching regulator's layout, from ST
CRYSTALS = {"PH0": ("PH1", p.CRYSTAL_FAST), "PC14": ("PC15", p.CRYSTAL_32K)}
# A crystal's two load capacitors, as ST's MB1549 has them: each twice the crystal's load (16 MHz: 9 pF) less what its
# pin, the open switch, and the track bring already, about 8 pF (DS13086's pin capacitance, SCDS390B section 5.6).
# The 32 kHz crystal's load is 12.5 pF: 15 pF each
LOADS = {p.CRYSTAL_FAST.mpn: "10p", p.CRYSTAL_32K.mpn: "15p"}
# The target's capacitors that stand in their pin's circuit in the row, each with its pin: the larger one of a pin
# that has two, and a line's, whose lane the line takes. A pin's smallest stands in its lane (`place._supply`)
IN_ROW = {
    "C_TARGET_NRST": "NRST",
    "C_TARGET_VREF_1": "VREF+",
    "C_TARGET_VDD11_2": "VDD11",
}
USB_PAIR = {"PA12": "PA11"}  # D+ and D-
CHANNELS = {"PC14": 3, "PC15": 2, "PH0": 3, "PH1": 2}  # of each crystal's switch; the rest take channel 2
# The order of some tester pins inside their blocks, rising GPIO by rising GPIO, as the parts in front of the target
# give the lines out without a crossing (a name: a pin's line, or the pin and one of its controls): USB's switch between
# D+ and D-, a crystal's two selects between its lines, USB-PD's lines from PA15 and PB15 outwards
ORDERS = (
    ("PA12 PULL", "PA12", "PA12 CONNECT", "PA11", "PA11 PULL"),
    ("PC15", "PC15 LINE", "PC14 LINE", "PC14"),
    ("PH1", "PH1 LINE", "PH0 LINE", "PH0"),
    ("PA15", "PA15 SEND", "PA15 LOW", "PA15 RECEIVE", "PA15 ROLE"),
    ("PB15", "PB15 SEND", "PB15 LOW", "PB15 RECEIVE", "PB15 ROLE"),
)
# The nets with a pad to probe them at, each by the name the silkscreen gives it: a rail; or a target pin, whose
# line is probed at its tester.
PROBES = {"GND": GND, "3V3": V3, "5V": V5, "VDD": "VDD", "SWDIO": "PA13", "SWCLK": "PA14"}
RAILS = {
    GND,
    V3,
    "+5V",
    "+2V3",
    "VDD",
    "VBAT",
    "VDDA",
    "VDDIO2",
    "VDDUSB",
    "VDD11",
    "VBUS",
}  # where a pin's circuit ends
# What needs no run of the simulation: the reset line, with its capacitor, is far slower than its track; VREF+ stands
# still. The regulator's output jumps from a source of some 0.1 Ohm, so its track starts with a resistor far over its
# impedance.
SETTLED: dict[str, str | None] = {"NRST": None, "VREF+": None, "VLXSMPS": "1.5k"}

LISTEN_ONLY = {"VREF+", "VLXSMPS"}  # the chip's own supplies' outputs: no tester drives them
# What each supply's switch does, by the levels of its tester pins (TPS2116 SLVSFG1A §7.3.1, TPS22917 SLVSDW8B); the
# switch on a pin's line is one of the pin's controls, by a name of its own
SWITCH_STATES = {"VDD": switches.VDD_STATES} | {
    s.name: switches.rail_states(s) for s in (Supply.VBAT, Supply.VDDA, Supply.VDDIO2, Supply.VDDUSB)
}
PIN_SWITCHES = {Supply.VBUS: "vbus_5v"}


def target(c: Circuit) -> None:
    """The STM32U585 with what stands around it, as on ST's MB1549 and by DS13086 §5.1.6: a capacitor per supply pin,
    the switching regulator's coil, and the reset capacitor. VREF+ has its capacitors alone, since the chip drives it.
    The capacitors of `IN_ROW` stand in their pin's circuit; a switched rail's largest stands at its switch
    (`target_supply`).
    """
    c.block = "target"
    supplies = dict.fromkeys(("VDD", "VDDSMPS"), "VDD") | {n: n for n in ("VBAT", "VDDA", "VDDIO2", "VDDUSB", "VDD11")}
    lines = {n: n for n in TARGET.pins if n.startswith("P") or n in {"NRST", "VREF+", "VLXSMPS"}}
    c.add("U_TARGET", TARGET, **supplies, **lines, **dict.fromkeys(("VSS", "VSSA", "VSSSMPS"), GND))
    c.add("L_TARGET", p.SMPS_COIL, **{"1": "VLXSMPS", "2": "VDD11"})
    c.c("TARGET_VDD11", "VDD11", "2.2u", "2.2u", "100n", "100n")
    c.c("TARGET_VDD", "VDD", *["100n"] * len(TARGET.pins["VDD"]), at="U_TARGET.VDD")
    c.c("TARGET_VDD_BULK", "VDD", "10u")  # at VDD's switch, whose island takes it to every VDD pin
    c.c("TARGET_SMPS", "VDD", "10u", at="U_TARGET.VDDSMPS")
    c.c("TARGET_VDDA", "VDDA", "1u", "100n")
    c.c("TARGET_VDDIO2", "VDDIO2", "4.7u", "100n", "100n")
    c.c("TARGET_VDDUSB", "VDDUSB", "1u", "100n")
    c.c("TARGET_VBAT", "VBAT", "100n")
    c.c("TARGET_VREF", "VREF+", "1u", "100n")
    c.c("TARGET_NRST", "NRST", "100n")
    # the switching regulator as one layout: its input capacitor, its coil, and what hangs on either end of the coil
    roles = {"C_TARGET_SMPS": "C", "L_TARGET": "L", "R_VLXSMPS_LINE": "R"}
    lay(c, "smps", "VLXSMPS", roles | {"C_TARGET_VDD11_1": "C2", "C_TARGET_VDD11_3": "C3"})
    switches.in_row(c, IN_ROW)


def target_supply(c: Circuit) -> None:
    """The switches of the target's supply (`switches.py`): VDD's, the other rails', and the 5 V's for PA9."""
    c.block = "target"
    switches.vdd(c)
    switches.rail(c, Supply.VBAT, V3)
    switches.rail(c, Supply.VDDA, "VDD")
    switches.second(c, Supply.VDDA, "C_TARGET_VDDA_2")
    switches.rail(c, Supply.VDDIO2, "VDD")
    switches.rail(c, Supply.VDDUSB, "VDD")
    switches.on_pins(c)
