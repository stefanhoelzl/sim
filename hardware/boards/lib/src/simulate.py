"""The simulation (guidelines S-3, S-4): each wired target pin's circuit, taken from the board, with the target at one
end and its tester at the other. It runs in the ways the pin's test units use it, at both ends of the parts' spread,
and judges the approved measures. From it come the resistors and the longest track of each pin.
"""

import functools
import json
import math
from dataclasses import asdict, dataclass

import models as m
import parts as p
import spice
from board import OUTER, board, ordered
from circuit import GND, Circuit, Item
from classes import DIGITAL, PULL_UP, Class
from inputs import Driver
from pins import GROUPS, MEASURING, assignment
from supply import Supply
from switches import LEVELS, V_LOWER
from target import (
    BUILD,
    FAST_AT_RESET,
    OWN_SUPPLY,
    SPEEDS,
    TARGET,
    TARGET_HIGH,
    TARGET_LEAST,
    TARGET_LOW,
    TARGET_MOST,
    TARGET_OVER,
    USB_DOWN,
)
from target_circuit import RAILS, SETTLED
from units import UNITS

RESULT = BUILD / "hints.json"
SERIES = (None, "22", "49.9", "100", "200", "330")  # basic values; the first that does is taken
PULLS = (None, "10k", "4.7k", "1.5k")
USB_PULLS = ("1.5k",)  # the standard's (USB 2.0 §7.1.5), against the other side's pull-down
LENGTHS = (250, 200, 150, 100)  # mm; a pin that doesn't reach the last one needs the next resistor
SLOW_ENOUGH = 1e-6  # s: what meets this meets every slower need too
RAISED = 10e-6  # s: for a level that only the chips' own pull-ups raise
# Whether 3.3 V from a tester is too much for a pin of the target at the lower supply. There the tester only pulls low
# and lets go, and the pull-ups raise the line
TOO_HIGH = m.V3["fast"] > V_LOWER["slow"] + TARGET_OVER
HOLD = 200e-9  # s
# Gear damps the solver's own ringing at a track's steps; the tolerances are far under any limit here
OPTIONS = ".options method=gear abstol=1e-9 vntol=1e-5"
ENDS: tuple[m.End, ...] = ("fast", "slow")


@dataclass(frozen=True)
class Use:
    """One way a pin is used: who drives it, whether it only pulls low, the target's setting and supply, and how soon
    the level has to arrive.
    """

    driver: str
    open_drain: bool
    fast: bool
    lower: bool
    delay: float


@dataclass(frozen=True)
class Run:
    """One run: a pin in one of its uses, with the target's speed setting, an end of the spread, and a track (mm)."""

    pin: str
    use: Use
    speed: m.Speed
    end: m.End
    length: float
    near: float = 0.0  # mm of track between the pin and its parts

    @property
    def supply(self) -> float:
        """The target's supply (V)."""
        return V_LOWER[self.end] if self.use.lower else m.V3[self.end]

    @property
    def hold(self) -> float:
        """How long each level is held (s): a driven one settles in far less, a pulled one takes its time."""
        return max(HOLD, 1.5 * self.use.delay) if self.use.open_drain else HOLD


@dataclass(frozen=True)
class Hint:
    """What a pin's line needs, and how close its worst run comes: the least room to a voltage limit (V), and the part
    of its time the latest level takes.
    """

    series: str | None
    pull: str | None
    longest: int  # mm
    room: float = 0.0
    time: float = 0.0


def uses(pin: str) -> list[Use]:
    """The ways the test units use a pin, each with its shortest time."""
    found: dict[tuple[str, bool, bool, bool], float] = {}
    for u in UNITS:
        for at, role in zip(assignment().units[u.name], u.roles, strict=True):
            for driver in (Driver.TARGET, Driver.TESTER):
                if at == pin and role.driver in {driver, Driver.BOTH}:
                    lower = Supply.VDD_LOWER in u.supply and pin not in OWN_SUPPLY
                    let_go = lower and TOO_HIGH and driver is Driver.TESTER
                    key = (driver.name, let_go or PULL_UP in role.classes, u.needs.fast_edges, lower)
                    # a pull-up that shows a device stands still
                    still = role.still or (pin in USB_DOWN and PULL_UP in role.classes)
                    delay = SLOW_ENOUGH if still or u.needs.delay is None else u.needs.delay
                    delay = RAISED if let_go else min(delay, SLOW_ENOUGH)
                    found[key] = min(delay, found.get(key, delay))
    return [Use(*key, delay) for key, delay in sorted(found.items())]


def network(c: Circuit, pin: str) -> list[str]:
    """What hangs on a pin, as ngspice elements: everything reached from it without passing a rail."""
    out: list[str] = []
    nets, seen = [pin], set[str]()
    while nets:
        net = nets.pop()
        for item in c.items:
            if item.ref in seen or net not in item.nets.values():
                continue
            if item.part not in {p.TESTER, TARGET, p.ANALOG_SWITCH}:
                seen.add(item.ref)
            elements, further = element(item, net)
            out += [e for e in elements if e not in out]
            nets += [n for n in further if n not in RAILS and n not in seen]
        seen.add(net)
    return out


def element(item: Item, net: str) -> tuple[list[str], list[str]]:
    """A part as seen from a net: its elements, and the nets it leads to."""
    by_name = {name: item.nets.get(pads[0], GND) for name, pads in item.part.pins.items()}
    if item.part is p.ANALOG_SWITCH:
        out: list[str] = []
        further: list[str] = []
        for n in "1234":
            a, b, select = (by_name[f"{x}{n}"] for x in ("S", "D", "SEL"))
            if net in {a, b}:
                out += [f"C{item.ref}s{n} {a} 0 {m.SWITCH_F}", f"C{item.ref}d{n} {b} 0 {m.SWITCH_F}"]
                if select.endswith("_LINE"):  # closed whenever the tester uses the pin
                    out.append(f"R{item.ref}_{n} {a} {b} {m.SWITCH_OHM}")
                    further = [a, b]
        return out, further
    if item.part.mpn in m.HANGING:
        return [f"C{item.ref} {net} 0 {m.HANGING[item.part.mpn]}"], []
    if item.part in {p.CRYSTAL_FAST, p.CRYSTAL_32K}:
        return [f"C{item.ref} {net} 0 {m.CRYSTAL_F}"], []
    if item.part in p.RESISTORS.values() or item.part in p.CAPACITORS.values():
        a, b = by_name["1"], by_name["2"]
        return [f"{item.ref} {a} {b} {item.part.value}"], [a, b]
    return [], []


def near(c: Circuit, pin: str) -> float:
    """The track between a pin and its parts: `OUTER` mm if it has any on its line, else none apart from the rest."""
    return OUTER if network(c, pin) else 0.0


def deck(c: Circuit, r: Run) -> str:
    """The netlist of one run: the line is low, goes high (or is let go), and goes low again, each held alike."""
    pin, use, end, supply, hold = r.pin, r.use, r.end, r.supply, r.hold
    tester, gpio = ordered(assignment()).lines[pin]
    item = next(i for i in c.items if i.ref == f"U_T{tester}")
    far = item.nets[p.TESTER.pins[f"GPIO{gpio}"][0]]
    body = network(c, pin)
    pad = m.pad(pin, r.speed, "1v8" if use.lower else "3v3", end)
    ours = use.driver == "TARGET"
    rise, fall = (pad.rise, pad.fall) if ours else (m.TESTER_EDGE[end],) * 2
    ohm, henry, farad = pad.package
    lines = [
        *(f"V{r} {r} 0 {supply if r == 'VDD' else m.V3[end]}" for r in sorted(RAILS - {GND, "VBUS"})),
        f"Vk k 0 pulse(0 1 {hold} {rise} {fall} {hold - rise} 1)",
        # a pin's parts lie `near` mm out (place.lanes), the track to the tester after them
        *(m.track("chip", pin, r.near, "near") if r.near else [f"Rnear chip {pin} {m.COPPER}"]),
        f"Rpackage chip inner {ohm}",
        f"Lpackage inner die {henry}",
        f"Cpackage chip 0 {farad}",
        f"Cdie die 0 {pad.die}",
        f"Bground die 0 i={m.current(pad.tables['gnd_clamp'], 'v(die)')}",
        f"Bpower die 0 i={m.current(pad.tables['power_clamp'], f'({supply}-v(die))')}",
        *m.track(far, "pad", r.length),
        f"Cpad pad 0 {m.TESTER_F}",
        *body,
    ]
    if ours:
        lines.append(f"Bdown die 0 i=(1-v(k))*{m.current(pad.tables['pulldown'], 'v(die)')}")
        if not use.open_drain:
            lines.append(f"Bup die 0 i=v(k)*{m.current(pad.tables['pullup'], f'({supply}-v(die))')}")
    elif use.open_drain:
        lines.append(f"Bout pad 0 i=(1-v(k))*v(pad)/{m.TESTER_OHM[end]}")
    else:
        lines += [f"Bout out 0 v=v(k)*{m.V3[end]}", f"Rout out pad {m.TESTER_OHM[end]}"]
    if use.open_drain:
        lines += [f"Rpull die VDD {m.PULL[end]}", f"Rcontrol {pin}_PULL +3V3 {m.TESTER_OHM[end]}"]
        if pin in USB_DOWN:
            lines.append(f"Rhost die 0 {USB_DOWN[pin]}")
    step = hold / 1000
    netlist = "\n".join([f"* {pin}", *lines, f".tran {step:.3g} {3 * hold:.4g} 0 {step:.3g}", OPTIONS, ".end", ""])
    return netlist.replace("+3V3", "V3V3").replace("+5V", "V5V").replace("+2V3", "V2V3")


def judge(r: Run, got: dict[str, list[float]]) -> tuple[float, float]:
    """The room to the nearest voltage limit, and the part of its time the later level takes; below 0 or over 1 the
    run fails. The track's own delay is known and counts for nothing.
    """
    pin, use, supply, hold = r.pin, r.use, r.supply, r.hold
    tester_pin = ordered(assignment()).lines[pin][1]
    most = m.TESTER_MEASURING_MOST if tester_pin in GROUPS[MEASURING] else m.TESTER_MOST
    limits = {"die": (TARGET_LEAST, min(supply + TARGET_OVER, TARGET_MOST)), "pad": (m.TESTER_LEAST, most)}
    room = min(min(min(got[n]) - low, high - max(got[n])) for n, (low, high) in limits.items())
    ours = use.driver == "TARGET"
    heard = got["pad" if ours else "die"]
    low, high = (m.TESTER_LOW, m.TESTER_HIGH) if ours else (TARGET_LOW * supply, TARGET_HIGH * supply)
    latest = 0.0
    for start, good in ((hold, lambda v: v >= high), (2 * hold, lambda v: v <= low)):
        wrong = [t for t, v in zip(got["time"], heard, strict=True) if start <= t < start + hold and not good(v)]
        late = max(wrong) - start if wrong else 0.0
        latest = max(latest, late if late < 0.99 * hold else 1.0)  # a level that never came
    return room, max(0.0, latest - m.DELAY * (r.near + r.length)) / use.delay


def check(values: dict[tuple[str, Class], str], pin: str, length: float) -> tuple[float, float]:
    """The worst of all runs of a pin with these values at this length, each use at the first speed that does."""
    c = board(values)
    worst: tuple[float, float] = (9.0, 0.0)
    for use in uses(pin):
        result = (-9.0, 9.0)
        for speed in (
            SPEEDS[-1:] if use.fast or pin in FAST_AT_RESET else SPEEDS if use.driver == "TARGET" else SPEEDS[:1]
        ):
            runs = [
                judge(r, spice.run(deck(c, r), ("die", "pad")))
                for r in (Run(pin, use, speed, e, length, near(c, pin)) for e in ENDS)
            ]
            result = min(room for room, _ in runs), max(time for _, time in runs)
            if _holds(result):
                break
        worst = min(worst[0], result[0]), max(worst[1], result[1])
        if not _holds(worst):
            break
    return worst


def size(pin: str) -> tuple[str, Hint | None]:
    """A pin's first resistors that reach the least length, and the longest track they hold; None: no values do."""
    if pin in SETTLED:
        return pin, Hint(SETTLED[pin], None, LENGTHS[0])
    pulls = USB_PULLS if pin in USB_DOWN else PULLS
    for pull in pulls if any(u.open_drain for u in uses(pin)) else (None,):
        for series in SERIES:
            values = {k: v for k, v in (((pin, DIGITAL), series), ((pin, PULL_UP), pull)) if v}
            if not _holds(check(values, pin, LENGTHS[-1])):
                continue
            for length in LENGTHS:
                worst = check(values, pin, length)
                if _holds(worst):
                    return pin, Hint(series, pull, length, *(round(x, 3) for x in worst))
    return pin, None


def _holds(worst: tuple[float, float]) -> bool:
    return worst[0] >= 0 and worst[1] <= 1


def hints() -> dict[str, Hint]:
    """Every wired pin's hint, written to `build/hints.json` too.

    Raises:
        ValueError: a pin that no values make work.

    """
    with spice.pool() as pool:
        found = dict(pool.map(size, assignment().lines, chunksize=1))
    failed = [pin for pin, hint in found.items() if hint is None]
    if failed:
        msg = f"no values make these pins work: {', '.join(failed)}"
        raise ValueError(msg)
    out = {pin: hint for pin, hint in found.items() if hint is not None}
    RESULT.write_text(json.dumps({pin: asdict(h) for pin, h in out.items()}, indent=1))
    return out


def edge(found: dict[str, Hint], pin: str) -> tuple[str, dict[str, float | None]]:
    """The fastest edge (ns, rounded down) the target may drive a pin with, at each level of its supply: that of its
    fastest setting which keeps the voltage limits over the pin's longest track, with every slower one; None: not even
    the slowest does. Nothing for a pin that isn't simulated.
    """
    if pin in SETTLED:
        return pin, {}
    c, length = board(values(found)), found[pin].longest
    out: dict[str, float | None] = {}
    for level, lower in LEVELS.items():
        use = Use("TARGET", open_drain=False, fast=True, lower=lower and pin not in OWN_SUPPLY, delay=SLOW_ENOUGH)
        out[level] = None
        for speed in SPEEDS:
            runs = [Run(pin, use, speed, e, length, near(c, pin)) for e in ENDS]
            if not all(_holds(judge(r, spice.run(deck(c, r), ("die", "pad")))) for r in runs):
                break
            pad = m.pad(pin, speed, "1v8" if use.lower else "3v3", "fast")
            out[level] = math.floor(min(pad.rise, pad.fall) * 1e11) / 100
    return pin, out


def edges(found: dict[str, Hint]) -> dict[str, dict[str, float | None]]:
    """Every wired pin's fastest edges."""
    with spice.pool() as pool:
        return dict(pool.map(functools.partial(edge, found), found, chunksize=1))


def values(found: dict[str, Hint]) -> dict[tuple[str, Class], str]:
    """The resistors the hints ask for, as the circuit takes them."""
    parts = [((pin, k), v) for pin, h in found.items() for k, v in ((DIGITAL, h.series), (PULL_UP, h.pull))]
    return {key: v for key, v in parts if v is not None}
