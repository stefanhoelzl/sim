"""The switches of a target's supply that boards share: the target is off when the board gets power, and each rail stays
off until its tester switches it on. A board's `target_circuit.py` says which rail has which.
"""

import parts as p
from circuit import GND, V2, V3, V5, Circuit, lay, switch
from supply import BESIDE, ON_PIN, Supply

V_LOWER = {"slow": 2.24, "fast": 2.37}  # VDD's lower level: 2.3 V by its divider, 1 % parts and the reference's 1 %
LEVELS = {"3.3V": False, "2.3V": True}  # VDD's levels, and whether each is the lower one
CAPACITOR_LAYOUTS = {"C_0402_1005Metric": "capacitor_0402", "C_0603_1608Metric": "capacitor_0603"}
# What VDD's switch does, by the levels of its tester pins (`vdd`)
VDD_STATES = {
    "3.3V": {Supply.VDD: "low", Supply.VDD_LOWER: "low"},
    "2.3V": {Supply.VDD: "low", Supply.VDD_LOWER: "high"},
    "off": {Supply.VDD: "high", Supply.VDD_LOWER: "low"},
}


def rail_states(s: Supply) -> dict[str, dict[Supply, str]]:
    """What a rail's switch does, by the level of its tester pin (`rail`)."""
    return {"off": {s: "low"}, "on": {s: "high"}}


def vdd(c: Circuit) -> None:
    """VDD's: a multiplexer between 3.3 V and 2.3 V (TPS2116 SLVSFG1A §7.3.1), off with PR1 high and MODE low. A
    resistor holds PR1 high, against the pull-down a tester's pin starts with, so that VDD is off until its tester
    switches it on. The regulator of the 2.3 V stands with it. The board brings C_TARGET_VDD_BULK.
    """
    c.add("U_2V3", p.LDO_LOW, IN=V3, EN=V3, GND=GND, OUT=V2, FB="2V3_FB")
    c.r("2V3_TOP", "15k", V2, "2V3_FB")
    c.r("2V3_BOTTOM", "4.7k", "2V3_FB", GND)
    c.c("2V3_IN", V3, "1u")
    c.c("2V3_OUT", V2, "10u")
    off, lower = (switch(s) for s in (Supply.VDD, *BESIDE[Supply.VDD]))
    c.add("U_VDD", p.MUX, VIN1=V3, VIN2=V2, GND=GND, PR1=off, MODE=lower, VOUT="VDD")
    c.c("VDD_IN", V3, "1u")
    c.r("VDD_OFF", "10k", V3, off)
    c.r("VDD_EMPTY", "470", "VDD", GND)
    roles = {"U_VDD": "U", "C_VDD_IN": "CI", "C_TARGET_VDD_BULK": "CB", "R_VDD_EMPTY": "RE", "U_2V3": "U2"}
    roles |= {"R_2V3_TOP": "RT", "R_2V3_BOTTOM": "RB", "C_2V3_IN": "CI2", "C_2V3_OUT": "CO2", "R_VDD_OFF": "RO"}
    lay(c, "vdd_switch", "U_VDD", roles)


def rail(c: Circuit, s: Supply, source: str, at: str = "", rise: str = "") -> None:
    """A rail's: a load switch that empties the rail when off (TPS22917 SLVSDW8B §8.3), with the rail's largest
    capacitor, which the board lists first, at its output. It stands at the rail's pin, or `at` a chip; `rise`: the
    capacitor from CT to VIN that slows the rail's rise (§9.3.2).
    """
    name = s.name
    slow = {"CT": f"{name}_RISE"} if rise else {}
    c.add(f"U_{name}", p.LOAD_SWITCH, VIN=source, GND=GND, ON=switch(s), VOUT=name, QOD=name, **slow)
    c.c(f"{name}_IN", source, "1u", at=f"U_{name}.VIN")
    largest = next(i.ref for i in c.items if i.ref.startswith(f"C_TARGET_{name}"))
    roles = {f"U_{name}": "U", f"C_{name}_IN": "C", largest: "CO"}
    if rise:
        c.add(f"C_{name}_RISE", p.CAPACITORS[rise], **{"1": f"{name}_RISE", "2": source})
        roles |= {f"C_{name}_RISE": "CT"}
    lay(c, "supply_switch_slow" if rise else "supply_switch", at or name, roles)


def second(c: Circuit, s: Supply, capacitor: str) -> None:
    """Another capacitor of a rail at its switch (`rail`), beside the largest: for a pin with no ground pin beside it,
    whose lane the capacitor could take.
    """
    roles = {i.ref: i.layout.split(":")[1] for i in c.items if i.at == f"U_TARGET.{s.name}" and i.layout}
    lay(c, "supply_switch_two", s.name, roles | {capacitor: "CO2"})


def on_pins(c: Circuit) -> None:
    """The 5 V switched onto signal pins (`ON_PIN`): a load switch in the pin's circuit, behind a resistor onto the
    line; its 5 V comes from the socket round the board (`around.py`). QOD stays open: joined to VOUT it would hold the
    pin low through the resistor while the switch is off.
    """
    for s, pin in ON_PIN.items():
        name = s.name
        c.add(f"U_{name}", p.LOAD_SWITCH, VIN=V5, GND=GND, ON=switch(s), VOUT=name)
        c.c(f"{name}_IN", V5, "1u", at=f"U_{name}.VIN")
        c.r(name, "470", name, pin)
        lay(c, "switch_on_pin", pin, {f"U_{name}": "U", f"C_{name}_IN": "C", f"R_{name}": "R"})


def in_row(c: Circuit, capacitors: dict[str, str]) -> None:
    """Puts capacitors of the target into their pins' circuits in the row: each by its reference, with its pin."""
    for ref, pin in capacitors.items():
        land = next(i.part.land for i in c.items if i.ref == ref).split(":")[1]
        lay(c, CAPACITOR_LAYOUTS[land], pin, {ref: "C"})
