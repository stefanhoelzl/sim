"""What the board says about itself, for the host software that drives it: which tester pin each target pin is wired to,
within which limits, and what switches its circuit. Every build writes `build/otp.bin`, the image for the master's OTP,
and `build/otp.json`, the same to read. Those of each board that was made are checked in, in the board's `otp/`. The
tester pins come from the circuit, each named exactly once.

The image: `MAGIC`, the length of what follows (2 bytes, little-endian), and the description as JSON, compressed by
zlib, whose checksum closes it; then a zero byte where the last OTP row, 2 bytes with error correction, needs it.

A field that is missing wasn't checked. `limits`: the `rail` that has to be on before a tester drives the pin, the most
the tester pin takes (`max_v`), the time after which a new level can be read, beside the track's own delay
(`settle_ns`), the fastest edge the target may drive, by VDD's level (`min_edge_ns`; null: it may not drive), and
`listen_only`: no tester drives the pin. A control's state names every tester pin of the control with its level.
"""

import json
import math
import re
import zlib
from typing import TYPE_CHECKING

import models as m
import parts as p
from circuit import switch
from classes import CONNECT_TWO_LINES, CRYSTAL, PULL_UP, USB_PD
from formulas import ohm
from layout import version
from pins import GROUPS, MEASURING
from schematic import NAME
from simulate import uses
from supply import ON_PIN
from target import BUILD, FED_BY, TARGET
from target_circuit import CRYSTALS, LISTEN_ONLY, PIN_SWITCHES, SWITCH_STATES, USB_PAIR

if TYPE_CHECKING:
    from collections.abc import Mapping

    from circuit import Circuit
    from simulate import Hint

type Pin = dict[str, int]
type Levels = dict[str, dict[str, str]]  # by state, the level of each net

FORMAT = 1
MAGIC = b"CBRD"
ROW = 2  # bytes
RESULT, IMAGE = BUILD / "otp.json", BUILD / "otp.bin"
ON = {"off": "low", "on": "high"}
# Each class's controls and their states, by the ends of its nets (`board.CONTROL_NETS`)
STATES: dict[object, dict[str, Levels]] = {
    PULL_UP: {"pull_up": {"off": {"PULL": "released"}, "on": {"PULL": "high"}}},
    CONNECT_TWO_LINES: {"connect": {state: {"CONNECT": level} for state, level in ON.items()}},
    CRYSTAL: {"line_switch": {state: {"LINE": level} for state, level in ON.items()}},
    USB_PD: {
        "pd_send": {
            "off": {"SEND": "released", "LOW": "released"},
            "low": {"SEND": "low", "LOW": "low"},
            "high": {"SEND": "high", "LOW": "low"},
        },
        "pd_role": {"none": {"ROLE": "released"}, "device": {"ROLE": "low"}, "source": {"ROLE": "high"}},
    },
}
RESISTORS = {"pull_up": "PULL", "pd_role": "ROLE"}  # a control with one resistor, by the end of its name


class Testers:
    """The testers' pins by net, each handed out once."""

    def __init__(self, c: Circuit) -> None:
        """Reads them from the circuit."""
        gpios = {pads[0]: int(name[4:]) for name, pads in p.TESTER.pins.items() if re.fullmatch(r"GPIO\d+", name)}
        self.count = sum(i.part is p.TESTER for i in c.items)
        self.left = {
            (tester, net): gpios[pad]
            for tester in range(self.count)
            for pad, net in next(i for i in c.items if i.ref == f"U_T{tester}").nets.items()
            if pad in gpios
        }

    def on(self, net: str) -> bool:
        """Whether a net has a tester pin."""
        return any(n == net for _, n in self.left)

    def take(self, net: str, tester: int | None = None) -> Pin:
        """The one tester pin on a net, or the named tester's.

        Raises:
            ValueError: the net has none, or several.

        """
        found = [(t, n) for t, n in self.left if n == net and tester in {None, t}]
        if len(found) != 1:
            msg = f"{net}: {len(found)} tester pins, not one"
            raise ValueError(msg)
        return {"tester": found[0][0], "gpio": self.left.pop(found[0])}

    def control(self, states: Levels) -> dict[str, object]:
        """A control's states, by the levels of its nets."""
        pins = {net: self.take(net) for net in next(iter(states.values()))}
        return {"states": {s: [{"pin": pins[n], "level": v} for n, v in nets.items()] for s, nets in states.items()}}


def describe(c: Circuit, hints: dict[str, Hint], edges: dict[str, dict[str, float | None]]) -> dict[str, object]:
    """The whole description.

    Raises:
        ValueError: a tester pin in use that it doesn't name.

    """
    t = Testers(c)
    names = ["master", *(f"slave{n}" for n in range(1, t.count))]
    lines = {f"{net.lower()}_{name}": t.take(net, n) for net in ("SYNC", "TRIG") for n, name in enumerate(names)}
    lines["slave_swclk"] = t.take("SWD_CLK")
    lines |= {f"slave{n}_swdio": t.take(f"S{n}_SWDIO") for n in range(1, t.count)}
    controls = {
        name: t.control({state: {switch(s): level for s, level in on.items()} for state, on in states.items()})
        for name, states in SWITCH_STATES.items()
    }
    pins = {pin: _pin(c, t, pin, hints[pin], edges[pin]) for pin in hints}
    if t.left:
        msg = f"{min(t.left)}: a tester pin the description doesn't name"
        raise ValueError(msg)
    about = {"format": FORMAT, "board": NAME, "mcu": TARGET.mpn, "commit": version()}
    return about | {"lines": lines, "controls": controls, "pins": pins}


def _limits(pin: str, gpio: int, edges: dict[str, float | None]) -> dict[str, object]:
    """One target pin's limits, at its tester's GPIO."""
    most = m.TESTER_MEASURING_MOST if gpio in GROUPS[MEASURING] else m.TESTER_MOST
    limits: dict[str, object] = {
        "rail": next((rail for pins, rail in FED_BY.items() if re.fullmatch(pins, pin)), "VDD"),
        "max_v": math.floor(most * 100) / 100,
    }
    if used := uses(pin):
        limits["settle_ns"] = math.ceil(round(min(u.delay for u in used) * 1e9, 3))
    if edges:
        limits["min_edge_ns"] = edges
    if pin in LISTEN_ONLY:
        limits["listen_only"] = True
    return limits


def _pin(c: Circuit, t: Testers, pin: str, hint: Hint, edges: dict[str, float | None]) -> dict[str, object]:
    """One target pin."""
    at = t.take(next(net for net in (f"{pin}_R", f"{pin}_T", pin) if t.on(net)))
    limits = _limits(pin, at["gpio"], edges)
    others = CRYSTALS.items()
    crystal = {one: two for one, (two, _) in others} | {two: one for one, (two, _) in others}
    parts: dict[str, object] = {"series": {"ohm": ohm(c, f"R_{pin}_LINE")}} if hint.series is not None else {}
    if pin in crystal:
        parts["crystal"] = {"to": crystal[pin]}

    inputs = {}
    if t.on(f"{pin}_RECEIVE"):  # the comparator's output, low while the line is high
        inputs["pd_receive"] = {"pin": t.take(f"{pin}_RECEIVE"), "inverted": True}

    controls = {}
    for kinds in STATES.values():
        for name, states in kinds.items():
            if t.on(f"{pin}_{next(iter(states['off' if 'off' in states else 'none']))}"):
                resistor = {"ohm": ohm(c, f"R_{pin}_{RESISTORS[name]}")} if name in RESISTORS else {}
                other = {"to": USB_PAIR[pin]} if name == "connect" else {}
                nets = {state: {f"{pin}_{end}": v for end, v in ends.items()} for state, ends in states.items()}
                controls[name] = resistor | other | t.control(nets)
    for s, name in PIN_SWITCHES.items():
        if ON_PIN[s] == pin:
            states = {state: {switch(s): level} for state, level in ON.items()}
            controls[name] = {"ohm": ohm(c, f"R_{s.name}")} | t.control(states)

    more = {"parts": parts, "inputs": inputs, "controls": controls}
    return {"at": at, "limits": limits} | {field: value for field, value in more.items() if value}


def text(description: Mapping[str, object]) -> str:
    """A description to read: a line for each pin, line, and control."""
    out = []
    for name, value in description.items():
        inner = value.items() if isinstance(value, dict) else ()
        rows = ",\n".join(f"  {json.dumps(k)}: {json.dumps(v)}" for k, v in inner)
        out.append(f" {json.dumps(name)}: " + (f"{{\n{rows}\n }}" if rows else json.dumps(value)))
    return "{\n" + ",\n".join(out) + "\n}\n"


def image(description: Mapping[str, object]) -> bytes:
    """The image of a description, in whole rows."""
    body = zlib.compress(json.dumps(description, separators=(",", ":")).encode(), 9)
    out = MAGIC + len(body).to_bytes(2, "little") + body
    return out + bytes(-len(out) % ROW)


def write(c: Circuit, hints: dict[str, Hint], edges: dict[str, dict[str, float | None]]) -> None:
    """Writes the description and its image."""
    description = describe(c, hints, edges)
    RESULT.write_text(text(description))
    IMAGE.write_bytes(image(description))
