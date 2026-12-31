"""The pin assignment (guidelines S-1, S-1a): one model decides the pins of each test unit, the tester of every wired
target pin, and the number of testers.

The testers stand around the target in a ring, the master first. Both chips count their pins the same way round, so the
lines run without a crossing if the testers' pins come in falling order along the target's rising ones. A tester's
lines go from its GPIO47 end towards GPIO0 and never on past GPIO0 to GPIO47: between those two lie its own pins (QSPI,
USB, the regulator), so a band passing there would run round the tester; this way the first line of a band is the
first at both chips, and the last the last. A tester's pins form four groups, within which nothing but the order tells
them apart (`GROUPS`); so the solver decides the group, and the order gives the pin. A pin whose group breaks the order
is out of order: its line crosses under the others to its group's place (routing R-36), the fewer the better. The lines
that cross lie on one layer too, so they follow an order of their own: a second band.

Which target pins each group's lines take, in order, is a band. The groups and the bands together are too much for one
search, so they take turns (`crossing`): for the bands the solver finds every pin's group, for these groups `best_bands`
finds the bands, until neither gets better.
"""

import functools
import itertools
import json
import math
import sys
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass
from typing import TYPE_CHECKING

from ortools.sat.python import cp_model

from classes import CONFLICTS, PULL_UP, Class, Kind, Node
from roles import ANY, AUDIOCLK, BOOT0, CLOCK_32K, CLOCK_FAST, MARK, NRST, SWCLK, SWDIO
from supply import ASIDE, BESIDE, CIRCUITS, NO_ROOM, ON_PIN, PINS_A_SIDE, SIDE, SWITCH, SWITCHED, Supply
from target import BUILD, FAST_AT_RESET, pin_numbers
from units import UNITS

if TYPE_CHECKING:
    from collections.abc import Callable, Sequence

    from ortools.sat.python.cp_model_helper import Literal

    from inputs import Role, TestUnit

# What a line out of order costs: `HOP` for its two vias, `PASSED` for each line that it passes under, `FAR` more if it
# passes more than `LONGEST`, about what the 10 mm of a hop have room for (routing R-11), and 1 for each place that it
# lies outside the second band, where the others that cross are in its way. And a pin that has to stay in order
HOP, PASSED, LONGEST, FAR, NEVER = 5, 0.25, 36, 60, 10_000
WEIGHS = 100  # um beyond a side's length that count as much as 1 of that
# s: the search for a first band, and for any other goal; a goal that isn't proven by then takes the best that was found
START, LIMIT = 60, 30
WORTH = 0.98  # of what the last turn cost: a turn that saves less is the last one
STARTS = 3  # first bands tried side by side: each leads to another end, and the best is taken
EVEN = (
    0.88  # of an even share of the target's pins that each tester's stretch covers at least: the testers stand round it
)
WIDEST = (
    40  # places of the ring that a group covers at most: more than it has pins, since lines out of order lie in between
)
TESTERS = 4  # at most; three don't hold the test units
# An RP2350B's pins in falling order: GPIO40 to 47 measure voltages and take no 5 V; a PIO block reaches GPIO0 to 31 or
# 16 to 47 (RP2350 datasheet, GPIOBASE), so the pins of a reaction may not lie in the first and the last group's reach
GROUPS = (range(40, 48), range(32, 40), range(16, 32), range(16))
MEASURING, HIGH, MIDDLE, LOW = range(4)
ZONES = len(GROUPS)  # per tester: its groups, from GPIO47 down
GPIOS = 48
SHARED_PINS = 2  # SYNC and TRIG, on every tester, in the group both reaches hold
SWD_CLOCK = 1  # the master's pin for the SWD clock that all slaves share; each slave has a data pin of its own there
# The supply's switches and where they stand (`SWITCHED`, `BESIDE`, `ON_PIN`, `ASIDE`) are the board's (its
# `supply.py`), and what stands in front of a side of the target, which shares the side's length (routing R-22). What
# a wired pin takes of it, in mm, as the rows measure the layouts (`place._things`): a line's lane; a resistor on the
# line, which a pin has that drives its fastest edges (its series resistor, by the simulation) and may have that is
# pulled low (its pull-up); the board's `SWITCH` and `CIRCUITS` name the rest
LANE, RESISTOR = 0.277, 1.5
MASTER_ROLES = (NRST, BOOT0, SWDIO, SWCLK)  # on the master (guideline B-2)
# Those of them whose lines lie in the order of the target's pins like any other, on the top layer, their tester pins
# side by side: the target's SWD, the fast ones (the human's decision of 2026-12-25); NRST and BOOT0 may cross
IN_ORDER = (SWDIO, SWCLK)
# They and the clocks a tester gives run on their own, whichever tester drives them
SHARED = {*MASTER_ROLES, CLOCK_FAST, CLOCK_32K, AUDIOCLK}
# A signal seen by one tester, passed on over TRIG, and answered by another: twice 5 cycles from a pin's edge to
# another pin (RP2350 datasheet §11.5.6.3: 2 in the synchronizer, at most 1 to sample, WAIT and SET), at 150 MHz
TRIG = 2 * 5 / 150e6
WORKERS = 14
RESULT = BUILD / "pins.json"

type Var = cp_model.IntVar
type Ways = dict[int, tuple[float, list[int]]]  # by where they end: the cost, and where each zone ends
type Bands = tuple[list[int], list[int]]  # the lines in order, and those that cross under them


@dataclass(frozen=True)
class Assignment:
    """The result. A tester pin is its tester, 0 for the master, and its GPIO."""

    lines: dict[str, tuple[int, int]]  # of each wired target pin
    controls: dict[str, list[tuple[int, int]]]  # beside the line, what the classes on the target pin need
    sync_trig: dict[str, list[int]]  # per tester
    supply: dict[
        str, tuple[int, int]
    ]  # the tester pin per supply switch: a switched pin's any tester's, else the master's
    slave_swd: list[int]  # the master's GPIOs for the slaves' SWD: one per slave for its data, one for their clock
    stands: dict[str, int]  # the number of the target pin each supply's switch stands at
    units: dict[str, list[str | None]]  # each role's target pin; None: any pin does
    out_of_order: list[str]


def places() -> dict[str, int]:
    """Where each line of the assignment lies round the target, by its pin's number: a wired pin's, and for a supply's
    switch each pin of its rail (named with it: VDD/38) but those with no room for it (`NO_ROOM`), of which the solver
    picks one.
    """
    return {name: int(numbers[0]) for name, numbers in pin_numbers().items()} | {
        f"{s.name}/{n}": int(n) for s in SWITCHED for n in pin_numbers()[s.name] if int(n) not in NO_ROOM.get(s, ())
    }


def rail(place: str) -> str:
    """The supply whose switch a place is for; a wired pin's is its own name."""
    return place.split("/", maxsplit=1)[0]


def extra_pins(c: Class) -> int:
    """The tester pins a class needs beside its line: what it switches, drives, and receives apart from it."""
    return sum(p.kind is Kind.SWITCH or p.b is Node.CONTROL for p in c.parts)


def any_pin(role: Role) -> bool:
    """Whether every pin does: a tester always has one free, since it has more pins than a unit has roles."""
    return role in {MARK, ANY}


def fast(u: TestUnit) -> bool:
    """Whether a unit is faster than TRIG, so that it has to stay on one tester."""
    return u.needs.delay is not None and u.needs.delay < TRIG


def options(role: Role, u: TestUnit) -> frozenset[str]:
    """The pins a role of a unit may lie at, whichever peripheral the unit takes."""
    return frozenset[str]().union(*(o[u.roles.index(role)] for o in u.options().values()))


@functools.cache
def fixed() -> dict[str, frozenset[Class]]:
    """The classes that a pin carries in any case: those of the roles that have no other pin."""
    found: dict[str, set[Class]] = {}
    for u in UNITS:
        for role in u.roles:
            if not any_pin(role) and len(at := options(role, u)) == 1:
                found.setdefault(next(iter(at)), set()).update(c for c in role.classes if extra_pins(c))
    return {p: frozenset(cs) for p, cs in found.items()}


class Model:
    """The model, built from the roles, the classes, and test units: some of them, or all."""

    def __init__(self, units: Sequence[TestUnit] = UNITS) -> None:
        """Builds the variables and the rules.

        Raises:
            ValueError: a supply that the pin assignment gives no place.

        """
        placed = {*SWITCHED, *ON_PIN, *(more for some in BESIDE.values() for more in some)}
        if set(Supply) - placed:
            msg = (
                f"{min(s.name for s in set(Supply) - placed)}: a supply whose switch has no place in the pin assignment"
            )
            raise ValueError(msg)
        self.m = cp_model.CpModel()
        named = {p for u in UNITS for r in u.roles if r.peripheral != "GPIO" for o in u.peripherals for p in r.pins(o)}
        stands = [[p for p in places() if p != s.name and rail(p) == s.name] for s in SWITCHED]
        # a switch aside has one place, whichever: where it lies round the target says nothing
        stands = [some[:1] if s in ASIDE else some for s, some in zip(SWITCHED, stands, strict=True)]
        self.aside = [some[0] for s, some in zip(SWITCHED, stands, strict=True) if s in ASIDE]
        self.pins = sorted(named | {p for some in stands for p in some}, key=places().__getitem__)
        self.used = [self.m.new_bool_var(f"tester {t}") for t in range(TESTERS)]
        for a, b in itertools.pairwise(self.used):
            self.m.add_implication(b, a)
        self.zone = {p: [self.m.new_bool_var(f"{p} zone {z}") for z in range(TESTERS * ZONES)] for p in self.pins}
        self.on = {
            p: [self._any_of(z[t * ZONES : (t + 1) * ZONES]) for t in range(TESTERS)] for p, z in self.zone.items()
        }
        for p in self.pins:
            self.m.add_at_most_one(self.zone[p])
        for some in stands:  # a switch always has its line, at one of its rail's pins
            self.m.add_exactly_one(v for p in some for v in self.zone[p])
        for p in ON_PIN.values():  # and a pin that a supply is switched onto has its line
            self.m.add_exactly_one(self.zone[p])
        self.in_group = {
            p: [self._any_of(z[g :: len(GROUPS)]) for g in range(len(GROUPS))] for p, z in self.zone.items()
        }
        for role in MASTER_ROLES:
            self.m.add(self.on[next(iter(role.pins("")))][0] == 1)
        self.needs: dict[tuple[str, Class], Var] = {}
        self.asked: dict[tuple[str, Class], list[Var]] = {}  # the picks that make a pin need a class
        self.picks: dict[str, dict[tuple[str, int, str], Var]] = {}
        self.single = [self._unit(u) for u in units]
        for (p, c), need in self.needs.items():  # and nothing else does, so that no GPIO counts as used that isn't
            if c in fixed().get(p, ()):
                self.m.add(need == 1)
            else:
                self.m.add_bool_or(~need, *self.asked[p, c])
        self._capacity()
        self.ring = [p for p in self.pins if p not in self.aside]
        # the bands as even as they can be: a short band lies on one side of the target, a long one round a corner
        self.fullest = self.m.new_int_var(0, len(self.pins), "lines of the fullest tester")
        for t in range(TESTERS):
            self.m.add(sum(on[t] for on in self.on.values()) <= self.fullest)
        self.holes = self._stretches()
        self.widths = self._sides()

    def _any_of(self, literals: list[Var]) -> Var:
        """Set if one of these is; at most one of them ever is."""
        v = self.m.new_bool_var("")
        self.m.add(sum(literals) == v)
        return v

    def _need(self, pin: str, c: Class) -> Var:
        """Whether a pin carries a class."""
        if (pin, c) not in self.needs:
            self.needs[pin, c] = self.m.new_bool_var(f"{pin} {c.name}")
        return self.needs[pin, c]

    def _unit(self, u: TestUnit) -> Var:
        """A test unit: one of its peripherals, and a wired pin for each role, none twice. Returns whether one tester
        holds them all, the shared ones aside.
        """
        chosen = {o: self.m.new_bool_var(f"{u.name} by {o}") for o in u.peripherals}
        self.m.add_exactly_one(chosen.values())
        picks = self.picks[u.name] = {}
        at = {i: [self.m.new_bool_var("") for _ in range(TESTERS)] for i, r in enumerate(u.roles) if not any_pin(r)}
        ends = {i: (self.m.new_bool_var(""), self.m.new_bool_var("")) for i in at}  # in the low group, in an upper one
        for o, options in u.options().items():
            pins: dict[str, list[Var]] = {}
            for i, testers in at.items():
                role = []
                # a pin that a supply is switched onto has no room for the series resistor of fast edges
                barred = set(ON_PIN.values()) if u.needs.fast_edges else set()
                for p in sorted(options[i] & set(self.pins) - barred):
                    pick = picks[o, i, p] = self.m.new_bool_var(f"{u.name} {o} {i} {p}")
                    role.append(pick)
                    pins.setdefault(p, []).append(pick)
                    self._pick(u.roles[i], p, pick, testers)
                    self.m.add_implication(self.in_group[p][LOW], ends[i][0]).only_enforce_if(pick)
                    for g in (HIGH, MEASURING):
                        self.m.add_implication(self.in_group[p][g], ends[i][1]).only_enforce_if(pick)
                self.m.add(sum(role) == chosen[o])
            for same in pins.values():
                self.m.add_at_most_one(same)
        for testers in at.values():
            self.m.add_exactly_one(testers)
        self._together(u, at, ends)
        single = self.m.new_bool_var(f"{u.name} on one")
        for a, b in itertools.pairwise(t for i, t in at.items() if u.roles[i] not in SHARED and not u.roles[i].apart):
            self._same(a, b, single)
        if fast(u):
            self.m.add(single == 1)
        return single

    def _pick(self, role: Role, pin: str, pick: Var, testers: list[Var]) -> None:
        """A pin picked for a role: it is wired to the role's tester and carries what the role needs."""
        for t, v in enumerate(testers):
            self.m.add_implication(pick, self.on[pin][t]).only_enforce_if(v)
        if role.measured or role.five_volts:
            self.m.add(self.in_group[pin][MEASURING] == role.measured).only_enforce_if(pick)
        for c in role.classes:
            if extra_pins(c):
                self.m.add_implication(pick, self._need(pin, c))
                self.asked.setdefault((pin, c), []).append(pick)

    def _same(self, a: list[Var], b: list[Var], where: Literal) -> None:
        """Two roles on the same tester."""
        for x, y in zip(a, b, strict=True):
            self.m.add_bool_or(~x, y).only_enforce_if(where)

    def _together(self, u: TestUnit, at: dict[int, list[Var]], ends: dict[int, tuple[Var, Var]]) -> None:
        """A role is on the tester of the roles it follows and in one PIO block's reach with them, but TRIG passes on
        at most one of them per unit.
        """
        passed = {}
        for i, testers in at.items():
            for j, followed in at.items():
                if u.roles[j] in u.roles[i].follows:
                    passed.setdefault(j, self.m.new_bool_var(f"{u.name} passes {j}"))
                    self._same(testers, followed, ~passed[j])
                    for a, b in ((i, j), (j, i)):
                        self.m.add_bool_or(~ends[a][0], ~ends[b][1], passed[j])
        self.m.add_at_most_one(passed.values())

    def _capacity(self) -> None:
        """A group takes its lines and, beside them, what their classes and their switches need; SYNC, TRIG, and what
        the master controls need room too.
        """
        size = self.size = [[[] for _ in GROUPS] for _ in range(TESTERS)]
        for p, zones in self.zone.items():
            always = fixed().get(p, frozenset())
            extra = [(need, extra_pins(c)) for (q, c), need in self.needs.items() if p == q and c not in always]
            beside = sum(len(more) for s, more in BESIDE.items() if s.name == rail(p) != p)
            beside += sum(pin == p for pin in ON_PIN.values()) + sum(map(extra_pins, always))
            for z, v in enumerate(zones):
                here = size[z // ZONES][z % len(GROUPS)]
                here.append((1 + beside) * v)
                for need, n in extra:
                    both = self.m.new_bool_var("")
                    self.m.add_bool_or(~need, ~v, both)
                    self.m.add_implication(both, need)
                    self.m.add_implication(both, v)
                    here.append(n * both)
        for t, groups in enumerate(size):
            for g, pins in enumerate(groups):
                self.m.add(sum(pins) <= (len(GROUPS[g]) - SHARED_PINS * (g == MIDDLE)) * self.used[t])
            # the master's pins for the slaves' SWD: each slave's data, and with the first slave their clock
            control = sum(self.used) - 1 + SWD_CLOCK * self.used[1] if t == 0 else 0
            self.m.add(sum(map(sum, groups)) + control <= GPIOS - SHARED_PINS)
            # and they lie together at its lowest pins, at the end of its back where the bus leaves (`exact`)
            self.m.add(sum(groups[-1]) + control <= len(GROUPS[-1]))
        for a, b in CONFLICTS:
            for p in self.pins:
                if (p, a) in self.needs and (p, b) in self.needs:
                    self.m.add_at_most_one(self.needs[p, a], self.needs[p, b])

    def _stretches(self) -> list[Var]:
        """Per tester and group, the GPIOs its stretch of used ones passes over: what a group between the first and the
        last used one leaves free (those two fill up from the stretch's inside, `exact`). And a switch aside lies at an
        end of the stretch: its tester has no lines on both sides of its group.
        """
        holes: list[Var] = []
        for t, groups in enumerate(self.size):
            used = [self.m.new_bool_var(f"tester {t} group {g} used") for g in range(ZONES)]
            for g, pins in enumerate(groups):
                for v in pins:
                    self.m.add(v == 0).only_enforce_if(~used[g])
            for g in range(1, ZONES - 1):
                room = len(GROUPS[g]) - SHARED_PINS * (g == MIDDLE)
                hole = self.m.new_int_var(0, room, f"tester {t} group {g} left free")
                for a, b in itertools.product(range(g), range(g + 1, ZONES)):
                    self.m.add(hole >= room - sum(groups[g])).only_enforce_if(used[a], used[b])
                    for p in self.aside:
                        self.m.add_bool_or(~self.zone[p][t * ZONES + g], ~used[a], ~used[b])
                holes.append(hole)
        return holes

    def _sides(self) -> list[cp_model.LinearExprT]:
        """How wide what stands in front of each side of the target is, by what each pin takes of it, in um."""
        fast: dict[str, list[Var]] = {}
        for u in UNITS:
            for (_, _, p), pick in self.picks.get(u.name, {}).items() if u.needs.fast_edges else ():
                fast.setdefault(p, []).append(pick)
        sides: list[list[cp_model.LinearExprT]] = [[] for _ in range(max(places().values()) // PINS_A_SIDE)]
        for p in self.pins:
            wired = sum(self.zone[p])
            if p in self.aside:
                continue
            if rail(p) != p:
                width = round(1000 * SWITCH[Supply[rail(p)]]) * wired
            elif p in CIRCUITS:
                width = round(1000 * CIRCUITS[p]) * wired
            else:
                part = self.m.new_bool_var(f"{p} with a resistor")
                for v in (*fast.get(p, ()), *(need for (q, c), need in self.needs.items() if q == p and c is PULL_UP)):
                    self.m.add_implication(v, part)
                if p in FAST_AT_RESET:
                    self.m.add(part >= wired)
                width = round(1000 * LANE) * wired + round(1000 * (RESISTOR - LANE)) * part
            sides[(places()[p] - 1) // PINS_A_SIDE].append(width)
        return [sum(widths) for widths in sides]

    def in_order(self, testers: int) -> list[Var]:
        """The pins in order, for a band that is still open. Going once around the target, the ring's zones may only go
        forward, at most one turn; a pin in order lies in the zone that has been reached there. Each of
        so many testers has its share of the target (`share`).
        """
        n = TESTERS * ZONES
        # reached[i][k]: at the i-th pin the ring has come to zone k or further; zones beyond n are the next turn's
        reached = [[1, *(self.m.new_bool_var("") for _ in range(1, 2 * n)), 0] for _ in self.ring]
        for steps in reached:
            for a, b in itertools.pairwise(steps[1:-1]):
                self.m.add_implication(b, a)
        for one, two in itertools.pairwise(reached):
            for x, y in zip(one[1:-1], two[1:-1], strict=True):
                self.m.add_implication(x, y)
        for k in range(1, n):
            self.m.add_implication(reached[-1][k + n], reached[0][k])
        self.m.add(reached[0][n] == 0)
        found: list[Var] = []
        for p, steps in zip(self.ring, reached, strict=True):
            inside = [self.m.new_bool_var("") for _ in range(n)]
            for z, here in enumerate(self.zone[p]):
                self.m.add_implication(inside[z], here)
                self.m.add(inside[z] <= sum(steps[k] - steps[k + 1] for k in (z, z + n)))
            if p in stay():
                self.m.add(sum(inside) == sum(self.zone[p]))
            found += inside
        for t, used in enumerate(self.used):  # the testers' stretches are about even
            begin, end = t * ZONES, (t + 1) * ZONES
            covered = [
                wide * (steps[k] - steps[k + end - begin])
                for wide, steps in zip(widths(self.ring), reached, strict=True)
                for k in (begin, begin + n)
            ]
            self.m.add(sum(covered) >= share(testers) * used)
        return found

    def costs(self, bands: Bands) -> cp_model.LinearExprT:
        """What two bands cost: the lines out of order, and how much wider than a side of the target (`SIDE`) is what
        stands in front of it, the four sides together, in um.
        """
        count = len(self.ring)
        crossed = [
            round(WEIGHS * cost) * here
            for i, p in enumerate(self.ring)
            for z, here in enumerate(self.zone[p])
            if (cost := price(p, *(off(i, band[z], band[z + 1], count) for band in bands)))
        ]
        over = [self.m.new_int_var(0, round(4000 * SIDE), f"side {s} too wide") for s in range(len(self.widths))]
        for too_wide, width in zip(over, self.widths, strict=True):
            self.m.add(too_wide >= width - round(1000 * SIDE))
        total: cp_model.LinearExprT = cp_model.LinearExpr.sum([*crossed, *over])
        return total


@functools.cache
def stay() -> frozenset[str]:
    """The pins that have to stay in order: SWD's, and those with a circuit of their own."""
    return frozenset({next(iter(role.pins(""))) for role in IN_ORDER} | CIRCUITS.keys())


def share(testers: int) -> int:
    """How many of the target's pins the stretch of one of so many testers covers at least."""
    return math.ceil(EVEN * 4 * PINS_A_SIDE / testers)


def widths(ring: list[str]) -> list[int]:
    """How many of the target's pins lie from each pin of the ring to before the next."""
    at = [places()[p] for p in ring]
    return [(b - a) % (4 * PINS_A_SIDE) for a, b in zip(at, [*at[1:], at[0]], strict=True)]


def off(place: int, begin: int, end: int, count: int) -> int:
    """How many lines a pin's line crosses to the lines of the places from `begin` to before `end`, the shorter way
    round the ring of `count` places.
    """
    if (place - begin) % count < end - begin:
        return 0
    return min((begin - place) % count or count, (place - end) % count + 1)


def price(pin: str, passed: int, outside: int) -> float:
    """What a line costs that lies so many places outside the first band, and so many outside the second."""
    if not passed:
        return 0
    return NEVER if pin in stay() else HOP + PASSED * passed + FAR * (passed > LONGEST) + outside


def best_bands(ring: list[str], zones: dict[str, int], bands: Bands | None = None) -> Bands:
    """The two bands that cost the least with each pin's zone given, by turns, from two that are given or from none:
    first as if all that lie outside the first lay in the second. In the first each tester has its `share`.
    """
    count = len(ring)
    place = {p: i for i, p in enumerate(ring)}

    def outside(band: list[int], p: str) -> int:
        return off(place[p], band[zones[p]], band[zones[p] + 1], count)

    least = share(max(zones.values()) // ZONES + 1)
    found: tuple[float, Bands] | None = None
    second = bands[1] if bands else None
    while True:
        there = {p: outside(second, p) if second is not None else 0 for p in zones if p in place}
        _, first = best_band(ring, zones, lambda p, passed, there=there: price(p, passed, there[p]), least)
        passed = {p: outside(first, p) for p in there}
        cost, second = best_band(ring, zones, lambda p, out, passed=passed: price(p, passed[p], out))
        if found is not None and cost >= found[0]:
            return found[1]
        found = cost, (first, second)


def through(cost: list[list[float]], ways: Ways) -> Ways:
    """From the ways to where the zones so far end, the least costly to each place where one more zone ends."""
    after: Ways = {}
    for begin, (spent, way) in ways.items():
        for k, more in enumerate(cost[begin % len(cost)]):
            if begin + k not in after or spent + more < after[begin + k][0]:
                after[begin + k] = spent + more, [*way, begin + k]
    return after


def stretches(costs: list[list[list[float]]], upto: list[int], least: int) -> list[Ways]:
    """For one tester, by the place where its zones begin: how wide they may be in all, what that costs, and where each
    zone ends. `upto`: how many of the target's pins lie before each place; the zones cover `least` of them at least.
    """
    found = []
    count = len(costs[0])
    for a in range(count):
        ways: Ways = {a: (0, [])}
        for cost in costs:
            ways = through(cost, ways)
        found.append({end - a: way for end, way in ways.items() if end - a <= count and upto[end] - upto[a] >= least})
    return found


def best_band(
    ring: list[str], zones: dict[str, int], price: Callable[[str, int], float], least: int = 0
) -> tuple[float, list[int]]:
    """The band that costs the least with each pin's zone given, and what it costs, by what a pin costs so many places
    outside it: where each zone's lines begin along the ring, and where the last one's end, a turn after the first
    one's beginning. The zones of each tester that has lines cover so many of the target's pins at `least`.
    """
    count, testers = len(ring), max(zones.values()) // ZONES + 1
    most = min(count, WIDEST)
    upto = [0, *itertools.accumulate(widths(ring) * 2)]
    costs = []
    for z in range(testers * ZONES):
        mine = [(i, p) for i, p in enumerate(ring) if zones.get(p) == z]
        costs.append(
            [[sum(price(p, off(i, a, a + k, count)) for i, p in mine) for k in range(most + 1)] for a in range(count)]
        )
    each = [stretches(costs[t * ZONES : (t + 1) * ZONES], upto, least) for t in range(testers)]
    found: list[tuple[float, list[int]]] = []
    for first in range(count):
        ways: Ways = {first: (0, [first])}  # by where the testers so far end: the least they cost, and their zones
        for tester in each:
            after: Ways = {}
            for begin, (spent, way) in ways.items():
                for wide, (cost, ends) in tester[begin % count].items():
                    end = begin + wide
                    if end <= first + count and (end not in after or spent + cost < after[end][0]):
                        after[end] = spent + cost, [*way, *(begin - begin % count + e for e in ends)]
            ways = after
        if first + count in ways:
            spent, way = ways[first + count]
            found.append((spent, way + [first + count] * ((TESTERS - testers) * ZONES)))
    return min(found)


def reach(
    model: Model, name: str, goal: cp_model.LinearExprT, limit: float = LIMIT, start: int | None = None
) -> cp_model.CpSolver:
    """The best that is found for a goal in its time, from what was found before. `start`: which of the first bands it
    follows, while the others are searched beside it.

    Raises:
        RuntimeError: nothing was found.

    """
    m, solver = model.m, cp_model.CpSolver()
    solver.parameters.num_workers = WORKERS if start is None else WORKERS // STARTS
    solver.parameters.random_seed = start or 0
    solver.parameters.max_time_in_seconds = limit
    m.minimize(goal)
    status = solver.solve(m)
    if status not in (cp_model.OPTIMAL, cp_model.FEASIBLE):
        msg = f"{name}: {solver.status_name(status)}"
        raise RuntimeError(msg)
    best = round(solver.objective_value)
    how = "proven" if status == cp_model.OPTIMAL else f"not proven, at least {abs(round(solver.best_objective_bound))}"
    sys.stderr.write(f"{name}: {abs(best)}, {how}, {solver.wall_time:.0f} s\n")
    m.clear_hints()
    for i in range(len(m.proto.variables)):
        v = m.get_int_var_from_proto_index(i)
        m.add_hint(v, solver.value(v))
    return solver


def zones_of(model: Model, solver: cp_model.CpSolver) -> dict[str, int]:
    """Each wired pin's zone."""
    return {
        p: next(z for z, v in enumerate(zs) if solver.value(v)) for p, zs in model.zone.items() if solver.value(sum(zs))
    }


def first_band(wired: int, testers: int, start: int) -> tuple[dict[str, int], Bands]:
    """Bands to begin with: with the most pins in order, and of the test units those only that have no choice; with the
    pins' zones.
    """
    units = [u for u in UNITS if all(any_pin(r) or len(options(r, u)) == 1 for r in u.roles)]
    model = Model(units)
    model.m.add(sum(v for on in model.on.values() for v in on) == wired)
    model.m.add(sum(model.used) == testers)
    solver = reach(model, "first band: pins in order", -sum(model.in_order(testers)), START, start)
    zones = zones_of(model, solver)
    return zones, best_bands(model.ring, zones)


def crossing(wired: int, testers: int, start: int) -> tuple[Model, cp_model.CpSolver, Bands]:
    """The groups and the bands by turns, until a turn saves next to nothing; the last bands, and the
    solver with the groups.

    Raises:
        RuntimeError: a pin that has to stay in order doesn't.

    """
    zones, bands = first_band(wired, testers, start)
    model = Model()
    model.m.add(sum(v for on in model.on.values() for v in on) == wired)
    model.m.add(sum(model.used) == testers)
    for p, places_ in model.zone.items():  # to begin with; the test units left out may ask for others
        for z, here in enumerate(places_):
            model.m.add_hint(here, zones.get(p) == z)
    best: tuple[cp_model.CpSolver, Bands] | None = None
    while True:
        solver = reach(
            model, "lines crossed, and the sides' width", model.costs(bands), LIMIT if best else START, start
        )
        was = best[0].objective_value if best else math.inf
        if solver.objective_value < was:
            best = solver, bands
        if best and solver.objective_value > WORTH * was:
            break
        bands = best_bands(model.ring, zones_of(model, solver), bands)
    if best[0].objective_value >= WEIGHS * NEVER:
        msg = "a pin that has to stay in order is out of it"
        raise RuntimeError(msg)
    return model, *best


def solve() -> Assignment:
    """The best assignment that is found, goal after goal, each held while the next is solved."""
    model = Model()
    wired = sum(v for on in model.on.values() for v in on)
    count = round(-reach(model, "target pins", -wired).objective_value)
    model.m.add(wired == count)
    testers = round(reach(model, "testers", sum(model.used)).objective_value)
    with ThreadPoolExecutor(STARTS) as pool:
        runs = [pool.submit(crossing, count, testers, start) for start in range(STARTS)]
    ends = [run.result() for run in runs if run.exception() is None]
    if not ends:
        runs[0].result()  # says why
    model, solver, bands = min(ends, key=lambda end: end[1].objective_value)
    model.m.add(model.costs(bands) <= round(solver.objective_value))
    for name, goal in (
        ("tests on several testers", sum(1 - v for v in model.single)),
        ("lines of the fullest tester", model.fullest),
        ("unused tester pins between used ones", sum(model.holes)),
    ):
        solver = reach(model, name, goal)
        model.m.add(goal <= round(solver.objective_value))
    return exact(model, solver, bands[0])


def exact(model: Model, solver: cp_model.CpSolver, band: list[int]) -> Assignment:
    """The tester pins: in each group, the lines in the order of the ring, each with its controls beside it. A line out
    of order lies at the end of its group that it comes to first; a switch aside at the outside of its tester's stretch.
    """
    value, count = solver.value, len(model.ring)
    zone = zones_of(model, solver)
    lies = {p: off(i, band[zone[p]], band[zone[p] + 1], count) for i, p in enumerate(model.ring) if p in zone}

    def along(p: str) -> int:
        """Where a line comes to its group, counted on from the group's first."""
        begin, end = band[zone[p]], band[zone[p] + 1]
        after = (model.ring.index(p) - begin) % count
        return after if not lies[p] or after - (end - begin) + 1 == lies[p] else after - count

    order = sorted(zone, key=lambda p: (zone[p], 0 if p in model.aside else along(p)))
    picks = {
        u.name: {i: p for (_, i, p), v in model.picks[u.name].items() if value(v)} for u in UNITS
    }  # what the units really use decides the classes on a pin
    used = {(p, c) for u in UNITS for i, p in picks[u.name].items() for c in u.roles[i].classes}
    beside = {s.name: more for s, more in BESIDE.items()}
    extra = {
        p: sum(extra_pins(c) for q, c in used if p == q)
        + len(beside.get(rail(p), ()) if p != rail(p) else ())
        + sum(pin == p for pin in ON_PIN.values())
        for p in zone
    }
    lines, controls, free, passed_on = {}, {}, {}, {}
    for t in range(value(sum(model.used))):
        free[t] = [g for group in GROUPS for g in reversed(group)]
        here = [p for p in order if zone[p] // ZONES == t]
        begin, last = (f(zone[p] for p in here) % ZONES for f in (min, max))
        # a switch aside lies outside them all, before the first group's lines or after the last one's
        here.sort(key=lambda p: (zone[p], (1 if zone[p] % ZONES == last != begin else -1) * (p in model.aside)))
        # SYNC and TRIG on the two lowest pins both reaches hold: the tester's layout takes them out at its back
        shared = list(GROUPS[MIDDLE])[:SHARED_PINS]
        passed_on[str(t)] = shared
        free[t] = [g for g in free[t] if g not in shared]
        for z, pins in itertools.groupby(here, key=zone.__getitem__):
            group = [g for g in free[t] if g in GROUPS[z % len(GROUPS)]]
            pins_here = list(pins)
            low = z % ZONES == begin
            aside, count = (sum(1 + extra[p] for p in pins_here if (p in model.aside) == a) for a in (True, False))
            # the first group's lines take its low end, the others' their high end: the band has no gap; the switches
            # aside take the middle of what is left, where they lie furthest from the capacitors at its two ends
            left = len(group) - count
            middle = (left - aside) // 2 + (0 if low else count)
            apart = group[middle : middle + aside]
            lined = group[left:] if low else group[:count]
            take = iter(apart + lined if low else lined + apart)
            for p in pins_here:
                lines[p] = (t, next(take))
                controls[p] = [(t, next(take)) for _ in range(extra[p])]
        free[t] = sorted(
            set(free[t])
            - {g for tt, g in lines.values() if tt == t}
            - {g for cs in controls.values() for tt, g in cs if tt == t}
        )
    rest = iter(free[0])
    # a switched pin's line is its switch's control, the pins beside it the switch's others
    stands = {rail(p): p for p in lines if p != rail(p)}
    supply = {s.name: lines.pop(stands[s.name]) for s in SWITCHED}
    for s in SWITCHED:
        supply |= dict(zip((more.name for more in BESIDE.get(s, ())), controls.pop(stands[s.name], []), strict=True))
    supply |= {s.name: controls[pin].pop() for s, pin in ON_PIN.items()}  # the last of the pins beside its line
    return Assignment(
        lines=lines,
        controls={p: c for p, c in controls.items() if c},
        sync_trig=passed_on,
        supply={s.name: supply[s.name] for s in Supply},
        slave_swd=[next(rest) for _ in range(len(free) - 1 + SWD_CLOCK * (len(free) > 1))],
        stands={name: places()[p] for name, p in stands.items() if p not in model.aside},
        units={u.name: [picks[u.name].get(i) for i in range(len(u.roles))] for u in UNITS},
        out_of_order=[rail(p) for p in model.ring if lies.get(p, 0)],
    )


def solve_anew() -> None:
    """Solves the board's assignment and writes it, over the one it has once the new one is found."""
    found = solve()
    RESULT.parent.mkdir(exist_ok=True)
    RESULT.write_text(json.dumps(asdict(found), indent=1))


@functools.cache
def assignment() -> Assignment:
    """The board's assignment: read back if it has one, whatever has changed since, and solved only if it has none
    (`./x board build --force` solves it in any case).
    """
    if not RESULT.exists():
        solve_anew()
    kept = json.loads(RESULT.read_text())
    kept.pop("key", None)  # an older file's
    kept["supply"] = {s: tuple(g) for s, g in kept["supply"].items()}
    tuples = {
        "lines": {p: tuple(g) for p, g in kept["lines"].items()},
        "controls": {p: [tuple(g) for g in gs] for p, gs in kept["controls"].items()},
    }
    return Assignment(**kept | tuples)


if __name__ == "__main__":
    assignment()
