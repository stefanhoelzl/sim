"""The whole board's circuit (guideline S-2): every part of the board and the nets on its pins. Each wired target pin
gets the parts of the classes its roles need; the testers and the supply follow the vendors' reference designs. What
stands around the target, and what the circuit is given of its pins, is the board's own (its `target_circuit.py`).
"""

from dataclasses import replace

import parts as p
from circuit import GND, V3, V5, Circuit, lay, switch
from classes import CONNECT_TWO_LINES, CRYSTAL, DIGITAL, PULL_UP, USB_PD, Class
from pins import Assignment, assignment, extra_pins
from supply import BESIDE, ON_PIN, SWITCHED
from target_circuit import (
    CHANNELS,
    CRYSTALS,
    LOADS,
    ORDERS,
    OWN_LAYOUT,
    PROBED_AT,
    PROBES,
    USB_PAIR,
    target,
    target_supply,
)
from units import UNITS

CLASSES = (DIGITAL, PULL_UP, USB_PD, CONNECT_TWO_LINES, CRYSTAL)
# The nets of the tester pins a class has beside its line
CONTROL_NETS = {
    PULL_UP: ("PULL",),
    USB_PD: ("SEND", "LOW", "RECEIVE", "ROLE"),
    CONNECT_TWO_LINES: ("CONNECT",),
    CRYSTAL: ("LINE",),
}
CLOCK = "CLK_12M"
OUTER = 10.0  # mm from a target pin to the parts on its line: what needn't lie close lies this far out
SHARED = ("SYNC", "TRIG")  # one net each, on every tester
DOWN = {
    "digital": "digital_down",
    "capacitor_0402": "capacitor_0402_down",
}  # a layout as a pin out of order has it: behind it the line ends in a via
SWD_CLOCK = "SWD_CLK"  # the master's, to every slave
CRYSTAL_LAYOUTS = {p.CRYSTAL_FAST.mpn: "crystal_fast", p.CRYSTAL_32K.mpn: "crystal_32k"}


def supply(c: Circuit) -> None:
    """USB-C to 5 V, the testers' 3.3 V (SBVS322C §7.2), and the clock all testers share."""
    c.block = "supply"
    data = {"D+": "USB_DP", "D-": "USB_DM"}
    c.add("J_USB", p.USB_SOCKET, GND=GND, SHIELD=GND, VBUS=V5, CC1="USB_CC1", CC2="USB_CC2", **data)
    c.r("USB_CC1", "5.1k", "USB_CC1", GND)
    c.r("USB_CC2", "5.1k", "USB_CC2", GND)
    c.add("U_USB_ESD", p.USB_ESD, GND=GND, VBUS=V5, **{"I/O1": "USB_DP", "I/O2": "USB_DM"})
    c.add("U_3V3", p.LDO, IN=V5, EN=V5, GND=GND, OUT=V3)
    c.c("5V", V5, "4.7u", "1u")
    c.c("3V3", V3, "10u")
    c.add("Y_CLOCK", p.OSCILLATOR, Vcc=V3, GND=GND, OUT=CLOCK)
    c.c("CLOCK", V3, "100n", at="Y_CLOCK.Vcc")
    # the socket's block: the socket, what protects it, and the 3.3 V regulator
    roles = {"J_USB": "J", "R_USB_CC1": "RC1", "R_USB_CC2": "RC2", "U_USB_ESD": "UE"}
    lay(c, "usb_c", "J_USB", roles | {"U_3V3": "U", "C_5V_2": "CI1", "C_5V_1": "CI2", "C_3V3": "CO"})


def tester(c: Circuit, number: int, gpios: dict[int, str]) -> None:
    """An RP2350B with what stands around it (Hardware design with RP2350, the minimal design): a capacitor per supply
    pin, its share of the clock. Its core's 1.1 V comes from a regulator of its own, the chip's switching regulator
    left off and its coil left out (RP2350 datasheet §6.3.7, figure 24: VREG_FB to ground, VREG_LX open; the fab has
    no coil that is marked for its winding, as the chip's regulator needs it). None has a flash: the master is loaded
    over USB, the slaves over SWD.
    """
    n = f"T{number}"
    c.block = "master" if number == 0 else f"slave {number}"
    core, quiet = f"{n}_1V1", f"{n}_AVDD"
    nets = dict.fromkeys(("IOVDD", "QSPI_IOVDD", "USB_OTP_VDD", "ADC_AVDD", "VREG_VIN"), V3)
    nets |= {"DVDD": core, "VREG_FB": GND, "VREG_AVDD": quiet, "VREG_PGND": GND, "GND": GND}
    nets |= {"XIN": f"{n}_XIN"} | {f"GPIO{g}": net for g, net in gpios.items()}
    nets |= (
        {f"USB_{d}": f"{n}_{d}" for d in ("DP", "DM")}
        if number == 0
        else {"SWDIO": f"S{number}_SWDIO", "SWCLK": SWD_CLOCK}
    )
    c.add(f"U_{n}", p.TESTER, **nets)
    c.add(f"U_{n}_1V1", p.CORE_LDO, IN=V3, EN=V3, GND=GND, OUT=core)
    # 100 Ohm: with 49.9 and less, the master, on its short branch, sees the edge pass the middle level more than
    # once (the reflections of the three long branches; simulated on the laid board, 2026-12-25); 68 and more are
    # clean, and 100 is the nearest value the fab has as a basic part
    c.r(f"{n}_XIN", "100", CLOCK, f"{n}_XIN")
    # as Raspberry Pi's minimal board has them (RP-010329-CA-1), each in its place there: its reference, our part
    on = p.TESTER_PARTS
    c.add(f"R_{n}_AVDD", on["33"], **{"1": V3, "2": quiet})
    parts = {
        "C6": (f"{n}_VIN", V3, "4.7u wide"),
        "C7": (f"{n}_CORE_1", core, "4.7u wide"),
        "C9": (f"{n}_AVDD", quiet, "4.7u"),
    }
    parts |= {r: (f"{n}_CORE_{k}", core, "100n") for k, r in enumerate(("C8", "C10", "C11"), 2)}
    io = ("C12", "C13", "C14", "C15", "C16", "C17", "C18", "C20", "C21")
    parts |= {r: (f"{n}_IO_{k}", V3, "100n") for k, r in enumerate(io, 1)}
    for name, net, value in parts.values():
        c.add(f"C_{name}", on[value], **{"1": net, "2": GND})
    roles = {f"U_{n}": "U1", f"U_{n}_1V1": "U2", f"R_{n}_AVDD": "R3"} | {f"C_{v[0]}": r for r, v in parts.items()}
    if number == 0:  # the USB pins' series resistors, in the tester's layout too
        c.r("USB_DP", "27", f"{n}_DP", "USB_DP")
        c.r("USB_DM", "27", f"{n}_DM", "USB_DM")
        roles |= {"R_USB_DP": "RDP", "R_USB_DM": "RDM"}
    lay(c, "rp2350", f"U_{n}", roles)


def _down(c: Circuit, a: Assignment) -> None:
    """The circuit of each pin out of order in the layout that ends in a via: there its line goes down, and on to
    its tester on the bottom layer.

    Raises:
        ValueError: a layout that has no such form.

    """
    for n, item in enumerate(c.items):
        name, _, role = item.layout.partition(":")
        if name and item.at.removeprefix("U_TARGET.") in a.out_of_order:
            if name not in DOWN:
                msg = f"{item.ref}: its pin is out of order, and its layout {name} has no form that ends in a via"
                raise ValueError(msg)
            c.items[n] = replace(item, layout=f"{DOWN[name]}:{role}")


def controls(a: Assignment) -> dict[int, str]:
    """The nets of the pins the solver leaves the master for the slaves' SWD, the lowest it has free, which lie at the
    end of its back where the bus round the board leaves; the highest of them for the first. Each slave's SWD data, in
    the order of their lanes, then the one clock of every slave's SWD (a slave whose data line the master holds low
    sees idle cycles).
    """
    lines = [f"S{slave}_SWDIO" for slave in range(1, len(a.slave_swd))] + [SWD_CLOCK]
    return dict(zip(sorted(a.slave_swd, reverse=True), lines, strict=True))


def ordered(a: Assignment) -> Assignment:
    """The assignment with the tester pins of `ORDERS` ordered: the solver leaves the order inside a block free."""
    used = _used(a)
    lines, controls = dict(a.lines), {p: list(c) for p, c in a.controls.items()}
    for order in ORDERS:
        names = {}
        for pin in {n.split()[0] for n in order}:
            names[pin] = lines[pin]
            kinds = [n for k in CLASSES if (pin, k) in used for n in CONTROL_NETS.get(k, ())[: extra_pins(k)]]
            names |= {f"{pin} {n}": g for n, g in zip(kinds, controls.get(pin, []), strict=True)}
        for name, slot in zip(order, sorted(names[n] for n in order), strict=True):
            pin, _, kind = name.partition(" ")
            if kind:
                kinds = [n for k in CLASSES if (pin, k) in used for n in CONTROL_NETS.get(k, ())[: extra_pins(k)]]
                controls[pin][kinds.index(kind)] = slot
            else:
                lines[pin] = slot
    return replace(a, lines=lines, controls={p: c for p, c in controls.items() if c})


def _used(a: Assignment) -> set[tuple[str, Class]]:
    """The classes each target pin has, by what the test units use of it."""
    return {
        (pin, k)
        for u in UNITS
        for pin, role in zip(a.units[u.name], u.roles, strict=True)
        for k in role.classes
        if pin is not None
    }


def lines(c: Circuit, a: Assignment) -> dict[int, dict[int, str]]:
    """The parts of each target pin's classes. Returns the net of each tester's GPIOs."""
    a = ordered(a)
    c.block = "lines"
    used = _used(a)
    gpios: dict[int, dict[int, str]] = {t: {} for t, _ in a.lines.values()}
    switched = []
    for pin, (t, gpio) in a.lines.items():
        controls = iter(a.controls.get(pin, []))
        for k in (k for k in CLASSES if (pin, k) in used):
            own = [next(controls) for _ in range(extra_pins(k))]
            nets = [f"{pin}_{n}" for n in CONTROL_NETS.get(k, ())]
            # the pull-up's layout lies behind the series resistor's, or alone on a line that has none, on the side
            # of its tester pin, which the solver gives the GPIO below the line's (`pins.exact`): its layout is drawn
            # for that side
            layout = "pull_up:P" if (pin, DIGITAL) in c.values else "pull_up_alone:P"
            layout = "" if pin in OWN_LAYOUT else layout
            mine = pin not in {n.split()[0] for block in ORDERS for n in block}  # an ordered block's has its own layout
            if layout and mine and k is PULL_UP and not (own and own[0][1] < gpio):
                msg = f"{pin}: the pull-up's tester pin lies above the line's, its layout is drawn for below"
                raise ValueError(msg)
            switched += class_parts(c, pin, k, nets, layout)
            if k is not PULL_UP or (pin, k) in c.values:
                for (tester_, g), net in zip(own, nets, strict=True):
                    gpios[tester_][g] = net
        end = f"{pin}_T" if (pin, CRYSTAL) in used else pin
        if (pin, DIGITAL) in c.values:
            value = p.RESISTORS[c.values[pin, DIGITAL]]
            layout = "" if pin in OWN_LAYOUT else "digital:R"
            c.add(f"R_{pin}_LINE", value, f"U_TARGET.{pin}", layout, **{"1": end, "2": f"{pin}_R"})
            end = f"{pin}_R"
        gpios[t][gpio] = end
    for one, (other, crystal) in CRYSTALS.items():
        c.add(f"Y_{one}", crystal, **{"1": one, "2": other}, **({"GND": GND} if "GND" in crystal.pins else {}))
    analog_switches(c, switched)
    for one, two in USB_PAIR.items():  # the USB pair's parts lie in one layout, its switch between the two lines
        roles = {f"U_SWITCH_{one}": "U", f"C_SWITCH_{one}": "C", f"R_{one}_LINE": "RA", f"R_{one}_PULL": "PA"}
        roles |= {f"R_{two}_LINE": "RB", f"R_{two}_PULL": "PB"}
        lay(c, "usb", one, roles)
    for one, (other, crystal) in CRYSTALS.items():
        _crystal(c, one, other, crystal)
    return gpios


def _crystal(c: Circuit, one: str, other: str, crystal: p.Part) -> None:
    """A crystal's layout: the crystal with its load capacitors, its switch chip, and that one's capacitor."""
    roles = {f"Y_{one}": "Y", f"U_SWITCH_{one}": "U", f"C_SWITCH_{one}": "C"}
    for pin, role in ((one, "CA"), (other, "CB")) if crystal.mpn in LOADS else ():
        c.c(f"{pin}_LOAD", pin, LOADS[crystal.mpn])
        roles[f"C_{pin}_LOAD"] = role
    lay(c, CRYSTAL_LAYOUTS[crystal.mpn], one, roles)


def class_parts(c: Circuit, pin: str, k: Class, nets: list[str], layout: str) -> list[tuple[str, str, str]]:
    """A class's parts at a pin, with the nets of its own tester pins, in a layout if it has one. Returns the two nets
    and the select of each channel it needs of an analog switch.
    """
    if k is PULL_UP and (pin, k) in c.values:
        c.add(
            f"R_{pin}_PULL",
            p.RESISTORS[c.values[pin, k]],
            f"U_TARGET.{pin}" if layout else "",
            layout,
            **{"1": pin, "2": nets[0]},
        )
    if k is USB_PD:
        power_delivery(c, pin, nets)
    if k is CONNECT_TWO_LINES:
        return [(pin, USB_PAIR[pin], nets[0])]
    if k is CRYSTAL:
        return [(pin, f"{pin}_T", nets[0])]
    return []


def analog_switches(c: Circuit, switched: list[tuple[str, str, str]]) -> None:
    """A TMUX1511 for each pair of pins whose lines it switches, in front of them: a crystal's two pins on channels 3
    and 2, whose D pads face the crystal and whose S and SEL pads face the tester; USB's D+ and D- on channel 2. A
    channel left over is tied off.
    """
    chips: dict[str, dict[str, str]] = {}
    for pin, other, select in switched:
        owner = next((one for one, (two, _) in CRYSTALS.items() if pin in (one, two)), pin)
        nets = chips.setdefault(owner, {"VDD": V3, "GND": GND})
        n = CHANNELS.get(pin, 2)
        crystal = owner in CRYSTALS
        nets |= {f"D{n}": pin if crystal else other, f"S{n}": other if crystal else pin, f"SEL{n}": select}
    for owner, nets in chips.items():
        for n in range(1, 5):
            for side in ("S", "D", "SEL"):
                nets.setdefault(f"{side}{n}", GND)
        c.add(f"U_SWITCH_{owner}", p.ANALOG_SWITCH, **nets)
        c.c(f"SWITCH_{owner}", V3, "100n", at=f"U_SWITCH_{owner}.VDD")


def power_delivery(c: Circuit, pin: str, nets: list[str]) -> None:
    """A CC line's parts. Sending: 270 Ohm over 120 Ohm makes 1.03 to 1.20 V of 3.3 V with either side's role resistors
    on the line (USB PD's swing: 1.05 to 1.2 V). Receiving: the comparator turns at 0.75 V rising and 0.50 V falling.
    The role: 5.1 kOhm, to GND a device's Rd, to 3.3 V about a source's Rp for 3 A (USB Type-C).
    """
    send, low, receive, role = nets
    reference = f"{pin}_REFERENCE"
    c.r(f"{pin}_SEND", "270", send, pin)
    c.r(f"{pin}_LOW", "120", low, pin)
    c.r(f"{pin}_ROLE", "5.1k", role, pin)
    c.add(f"U_{pin}", p.COMPARATOR, VCC=V3, GND=GND, OUT=receive, **{"IN+": reference, "IN-": pin})
    c.r(f"{pin}_TOP", "51k", V3, reference)
    c.r(f"{pin}_BOTTOM", "10k", reference, GND)
    c.r(f"{pin}_HYSTERESIS", "100k", receive, reference)
    c.c(pin, V3, "100n", at=f"U_{pin}.VCC")
    roles = {"SEND": "RS", "LOW": "RL", "ROLE": "RR", "TOP": "RT", "BOTTOM": "RB", "HYSTERESIS": "RH"}
    lay(c, "usb_pd", pin, {f"R_{pin}_{k}": v for k, v in roles.items()} | {f"U_{pin}": "U", f"C_{pin}": "C"})


def probes(c: Circuit, a: Assignment) -> None:
    """A bare pad for each net of `PROBES`: a rail's beside the part that gives it, a line's beside its tester."""
    c.block = "probes"
    for name, net in PROBES.items():
        if net in a.lines:
            tester, gpio = a.lines[net]
            chip = next(i for i in c.items if i.ref == f"U_T{tester}")
            c.add(f"TP_{name}", p.PROBE, chip.ref, **{"1": chip.nets[p.TESTER.pins[f"GPIO{gpio}"][0]]})
        else:
            c.add(f"TP_{name}", p.PROBE, PROBED_AT[name], **{"1": net})


def board(values: dict[tuple[str, Class], str] | None = None) -> Circuit:
    """The whole board."""
    a = assignment()
    c = Circuit(values or {})
    supply(c)
    gpios = lines(c, a)
    for s in (*SWITCHED, *(more for first in SWITCHED for more in BESIDE.get(first, ())), *ON_PIN):
        t, g = a.supply[s.name]
        gpios.setdefault(t, {})[g] = switch(s)
    gpios[0] |= controls(a)
    for t, nets in sorted(gpios.items()):
        # the master's two lie the other way round: the bus round the board leaves it where it reaches a slave
        nets |= dict(zip(a.sync_trig[str(t)], SHARED if t else SHARED[::-1], strict=True))
        tester(c, t, nets)
    # the clock's block: the oscillator, its capacitor, and each tester's series resistor
    lay(c, "clock", "Y_CLOCK", {"Y_CLOCK": "Y", "C_CLOCK": "C"} | {f"R_T{t}_XIN": f"R{t}" for t in gpios})
    target(c)
    target_supply(c)
    _down(c, a)
    probes(c, a)
    loose = [i.ref for i in c.items if i.block == "lines" and not i.layout]
    if loose:  # every part of a line stands in its pin's circuit
        msg = f"{loose[0]}: a part of a line that stands in no layout"
        raise ValueError(msg)
    return c
