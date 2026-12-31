"""The target's own circuit: the STM32U585 with what stands around it and the switches of its supply, and what the
board's circuit (`board.py`) and its simulation are given of the target's pins.
"""

import parts as p
from circuit import GND, V2, V3, V5, Circuit, lay, switch
from supply import BESIDE, ON_PIN, Supply
from target import TARGET

OWN_LAYOUT = {"VLXSMPS"}  # its line's resistor lies in the switching regulator's layout, from ST
CRYSTALS = {"PH0": ("PH1", p.CRYSTAL_FAST), "PC14": ("PC15", p.CRYSTAL_32K)}
# A crystal's two load capacitors, as ST's MB1549 has them: each twice the crystal's load (16 MHz: 9 pF) less what its
# pin, the open switch, and the track bring already, about 8 pF (DS13086's pin capacitance, SCDS390B section 5.6).
# The 32 kHz crystal's load is 12.5 pF: 15 pF each
LOADS = {p.CRYSTAL_FAST.mpn: "10p", p.CRYSTAL_32K.mpn: "15p"}
# The target's capacitors that stand in their pin's circuit in the row, each with its pin: the larger one of a pin
# that has two, and a line's, whose lane the line takes. A pin's smallest stands in its lane (`place._supply`)
IN_ROW = {"C_TARGET_NRST": "NRST", "C_TARGET_VREF_1": "VREF+", "C_TARGET_VDDA_1": "VDDA", "C_TARGET_VDD11_2": "VDD11"}
CAPACITOR_LAYOUTS = {"C_0402_1005Metric": "capacitor_0402", "C_0603_1608Metric": "capacitor_0603"}
USB_PAIR = {"PA12": "PA11"}  # D+ and D-
CHANNELS = {"PC14": 3, "PC15": 2, "PH0": 3, "PH1": 2}  # of each crystal's switch; the rest take channel 2
# The order of some tester pins inside their blocks, rising GPIO by rising GPIO, as the parts in front of the target
# give the lines out without a crossing (a name: a pin's line, or the pin and one of its controls): USB's switch between
# D+ and D-, a crystal's two selects between its lines, USB-PD's lines from PA15 outwards
ORDERS = (
    ("PA12 PULL", "PA12", "PA12 CONNECT", "PA11", "PA11 PULL"),
    ("PC15", "PC15 LINE", "PC14 LINE", "PC14"),
    ("PH1", "PH1 LINE", "PH0 LINE", "PH0"),
    ("PA15", "PA15 SEND", "PA15 LOW", "PA15 RECEIVE", "PA15 ROLE"),
)
# The nets with a pad to probe them at, each by the name the silkscreen gives it: a rail; or a target pin, whose
# line is probed at its tester. And the part each pad stands beside
PROBES = {"GND": GND, "3V3": V3, "5V": V5, "VDD": "VDD", "SWDIO": "PA13", "SWCLK": "PA14"}
PROBED_AT = {"GND": "J_USB", "3V3": "U_3V3", "5V": "J_USB", "VDD": "U_VDD"}
RAILS = {GND, V3, "+5V", "+2V3", "VDD", "VBAT", "VDDIO2", "VDDUSB", "VDD11", "VBUS"}  # where a pin's circuit ends
# What needs no run of the simulation: the reset line, with its capacitor, is far slower than its track; VREF+ stands
# still. The regulator's output jumps from a source of some 0.1 Ohm, so its track starts with a resistor far over its
# impedance.
SETTLED: dict[str, str | None] = {"NRST": None, "VREF+": None, "VLXSMPS": "1.5k"}

LISTEN_ONLY = {"VREF+", "VLXSMPS"}  # the chip's own supplies' outputs: no tester drives them
# What each supply's switch does, by the levels of its tester pins (TPS2116 SLVSFG1A §7.3.1, TPS22917 SLVSDW8B); the
# switch on a pin's line is one of the pin's controls, by a name of its own
SWITCH_STATES = {
    "VDD": {
        "3.3V": {Supply.VDD: "low", Supply.VDD_LOWER: "low"},
        "2.3V": {Supply.VDD: "low", Supply.VDD_LOWER: "high"},
        "off": {Supply.VDD: "high", Supply.VDD_LOWER: "low"},
    }
} | {s.name: {"off": {s: "low"}, "on": {s: "high"}} for s in (Supply.VBAT, Supply.VDDIO2, Supply.VDDUSB)}
PIN_SWITCHES = {Supply.VBUS: "vbus_5v"}


def target(c: Circuit) -> None:
    """The STM32U585 with what stands around it, as on ST's MB1549 and by DS13086 §5.1.6: a capacitor per supply pin,
    the switching regulator's coil, and the reset capacitor. VREF+ has its capacitors alone, since the chip drives it.
    The capacitors of `IN_ROW` stand in their pin's circuit; a switched rail's largest stands at its switch
    (`target_supply`).
    """
    c.block = "target"
    supplies = dict.fromkeys(("VDD", "VDDA", "VDDSMPS"), "VDD") | {n: n for n in ("VBAT", "VDDIO2", "VDDUSB", "VDD11")}
    lines = {n: n for n in TARGET.pins if n.startswith("P") or n in {"NRST", "VREF+", "VLXSMPS"}}
    c.add("U_TARGET", TARGET, **supplies, **lines, **dict.fromkeys(("VSS", "VSSA", "VSSSMPS"), GND))
    c.add("L_TARGET", p.SMPS_COIL, **{"1": "VLXSMPS", "2": "VDD11"})
    c.c("TARGET_VDD11", "VDD11", "2.2u", "2.2u", "100n", "100n")
    c.c("TARGET_VDD", "VDD", *["100n"] * len(TARGET.pins["VDD"]), at="U_TARGET.VDD")
    c.c("TARGET_VDD_BULK", "VDD", "10u")  # at VDD's switch, whose island takes it to every VDD pin
    c.c("TARGET_SMPS", "VDD", "10u", at="U_TARGET.VDDSMPS")
    c.c("TARGET_VDDA", "VDD", "1u", "100n", at="U_TARGET.VDDA")
    c.c("TARGET_VDDIO2", "VDDIO2", "4.7u", "100n", "100n")
    c.c("TARGET_VDDUSB", "VDDUSB", "1u", "100n")
    c.c("TARGET_VBAT", "VBAT", "100n")
    c.c("TARGET_VREF", "VREF+", "1u", "100n")
    c.c("TARGET_NRST", "NRST", "100n")
    # the switching regulator as one layout: its input capacitor, its coil, and what hangs on either end of the coil
    roles = {"C_TARGET_SMPS": "C", "L_TARGET": "L", "R_VLXSMPS_LINE": "R"}
    lay(c, "smps", "VLXSMPS", roles | {"C_TARGET_VDD11_1": "C2", "C_TARGET_VDD11_3": "C3"})
    for ref, pin in IN_ROW.items():
        land = next(i.part.land for i in c.items if i.ref == ref).split(":")[1]
        lay(c, CAPACITOR_LAYOUTS[land], pin, {ref: "C"})


def target_supply(c: Circuit) -> None:
    """The switches of the target's supply, each in front of its pin. VDD: a multiplexer between 3.3 V and 2.3 V
    (TPS2116 SLVSFG1A §7.3.1), off with PR1 high and MODE low; with both low, as its tester starts, it passes 3.3 V;
    the regulator of the 2.3 V stands with it. The other rails: a load switch each, off until its tester switches it
    on, that empties the rail when off (TPS22917 SLVSDW8B §8.3), with the rail's largest capacitor at its output. The
    5 V for PA9: the same switch in PA9's circuit, behind a resistor onto the line; its 5 V comes from the socket
    round the board (`around.py`).
    """
    c.block = "target"
    c.add("U_2V3", p.LDO_LOW, IN=V3, EN=V3, GND=GND, OUT=V2, FB="2V3_FB")
    c.r("2V3_TOP", "15k", V2, "2V3_FB")
    c.r("2V3_BOTTOM", "4.7k", "2V3_FB", GND)
    c.c("2V3_IN", V3, "1u")
    c.c("2V3_OUT", V2, "10u")
    off, lower = (switch(s) for s in (Supply.VDD, *BESIDE[Supply.VDD]))
    c.add("U_VDD", p.MUX, VIN1=V3, VIN2=V2, GND=GND, PR1=off, MODE=lower, VOUT="VDD")
    c.c("VDD_IN", V3, "1u")
    c.r("VDD_EMPTY", "470", "VDD", GND)
    roles = {"U_VDD": "U", "C_VDD_IN": "CI", "C_TARGET_VDD_BULK": "CB", "R_VDD_EMPTY": "RE", "U_2V3": "U2"}
    roles |= {"R_2V3_TOP": "RT", "R_2V3_BOTTOM": "RB", "C_2V3_IN": "CI2", "C_2V3_OUT": "CO2"}
    lay(c, "vdd_switch", "U_VDD", roles)
    for rail, source, s in (
        ("VBAT", V3, Supply.VBAT),
        ("VDDIO2", "VDD", Supply.VDDIO2),
        ("VDDUSB", "VDD", Supply.VDDUSB),
    ):
        c.add(f"U_{rail}", p.LOAD_SWITCH, VIN=source, GND=GND, ON=switch(s), VOUT=rail, QOD=rail)
        c.c(f"{rail}_IN", source, "1u", at=f"U_{rail}.VIN")
        largest = next(i.ref for i in c.items if i.ref.startswith(f"C_TARGET_{rail}"))  # `target` lists it first
        lay(c, "supply_switch", rail, {f"U_{rail}": "U", f"C_{rail}_IN": "C", largest: "CO"})
    for s, pin in ON_PIN.items():
        rail = s.name
        # QOD stays open: joined to VOUT it would hold the pin low through the resistor while the switch is off
        c.add(f"U_{rail}", p.LOAD_SWITCH, VIN=V5, GND=GND, ON=switch(s), VOUT=rail)
        c.c(f"{rail}_IN", V5, "1u", at=f"U_{rail}.VIN")
        c.r(rail, "470", rail, pin)
        lay(c, "switch_on_pin", pin, {f"U_{rail}": "U", f"C_{rail}_IN": "C", f"R_{rail}": "R"})
