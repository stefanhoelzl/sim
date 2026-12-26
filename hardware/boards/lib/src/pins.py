"""The pin assignment (guidelines S-1, S-1a): one model decides the pins of each test unit, the tester of every wired
target pin, and the number of testers.

The testers stand around the target in a ring, the master first. Both chips count their pins the same way round, so the
lines run without a crossing if the testers' pins come in falling order along the target's rising ones. A tester's
lines go from its GPIO47 end towards GPIO0 and never on past GPIO0 to GPIO47: between those two lie its own pins (QSPI,
USB, the regulator), so a band passing there would run round the tester; this way the first line of a band is the
first at both chips, and the last the last. A tester's pins form four groups, within which nothing but the order tells
them apart (`GROUPS`); so the solver decides the group, and the order gives the pin. A pin whose group breaks the order
is out of order.
"""

import functools
import hashlib
import itertools
import json
import pathlib
import sys
from dataclasses import asdict, dataclass
from typing import TYPE_CHECKING

from ortools.sat.python import cp_model

from classes import CONFLICTS, PULL_UP, Class, Kind, Node
from roles import ANY, AUDIOCLK, BOOT0, CLOCK_32K, CLOCK_FAST, MARK, NRST, SWCLK, SWDIO
from supply import ASIDE, BESIDE, CIRCUITS, ON_PIN, PINS_A_SIDE, SIDE, SWITCH, SWITCHED, Supply
from supply import FILE as SUPPLY_FILE
from target import BUILD, FAST_AT_RESET, PIN_DATA, pin_numbers, positions
from units import UNITS

if TYPE_CHECKING:
    from ortools.sat.python.cp_model_helper import Literal

    from inputs import Role, TestUnit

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
    switch each pin of its rail (named with it: VDD/38), of which the solver picks one.
    """
    return positions() | {f"{s.name}/{n}": int(n) for s in SWITCHED for n in pin_numbers()[s.name]}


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


class Model:
    """The model, built from the roles, the classes, and the test units."""

    def __init__(self) -> None:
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
        self.single = [self._unit(u) for u in UNITS]
        for key, need in self.needs.items():  # and nothing else does, so that no GPIO counts as used that isn't
            self.m.add_bool_or(~need, *self.asked[key])
        self._capacity()
        self.next_turn: dict[str, Var] = {}
        self._order()
        self.far = [far for p, far in zip(self.pins, self._far(), strict=True) if p not in self.aside]
        self.wide = self._sides()

    def _order(self) -> None:
        """The rules of the lines' order: which pins lie out of it, how even the testers' bands are, and where in a
        tester's stretch a pin out of order lies.
        """
        self.out = self._ring()
        # in order besides: a pin with a circuit of its own, whose layout has no form that ends in a via
        for pin in {next(iter(role.pins(""))) for role in IN_ORDER} | (CIRCUITS.keys() & self.out.keys()):
            self.m.add(self.out[pin] == 0)
        # the bands as even as they can be: a short band lies on one side of the target, a long one round a corner
        self.fullest = self.m.new_int_var(0, len(self.pins), "lines of the fullest tester")
        for t in range(TESTERS):
            self.m.add(sum(on[t] for on in self.on.values()) <= self.fullest)
        self.holes, self.kept_in = self._stretches()
        for p in self.aside:  # in no order, and at an end of its tester's stretch
            self.m.add(self.out[p] == 1)
            self.m.add(self.kept_in[self.pins.index(p)] == 0)
        for t in range(TESTERS):  # a tester's pins out of order lie at one end of its stretch: their lines run together
            ends = []
            for g in range(ZONES):
                ends.append(self.m.new_bool_var(f"tester {t} group {g} has pins out of order"))
                for p in self.pins:
                    if p not in self.aside:
                        self.m.add_bool_or(~self.out[p], ~self.zone[p][t * ZONES + g], ends[-1])
            self.m.add_at_most_one(ends)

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
                for p in sorted(options[i] & set(self.pins)):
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
        for a, b in itertools.pairwise(t for i, t in at.items() if u.roles[i] not in SHARED):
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
            extra = [(need, extra_pins(c)) for (q, c), need in self.needs.items() if p == q]
            beside = sum(len(more) for s, more in BESIDE.items() if s.name == rail(p) != p)
            beside += sum(pin == p for pin in ON_PIN.values())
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

    def _stretches(self) -> tuple[list[Var], list[Var]]:
        """Per tester and group, the GPIOs its stretch of used ones passes over: what a group between the first and the
        last used one leaves free (those two fill up from the stretch's inside, `exact`). And per pin out of order
        whether it lies inside its tester's stretch: the tester has lines on both sides of its group.
        """
        holes: list[Var] = []
        kept_in = {p: self.m.new_bool_var(f"{p} inside") for p in self.pins}
        self.groups_used: list[list[Var]] = []
        for t, groups in enumerate(self.size):
            used = [self.m.new_bool_var(f"tester {t} group {g} used") for g in range(len(GROUPS))]
            self.groups_used.append(used)
            for g, pins in enumerate(groups):
                for v in pins:
                    self.m.add(v == 0).only_enforce_if(~used[g])
            for g in range(1, len(GROUPS) - 1):
                room = len(GROUPS[g]) - SHARED_PINS * (g == MIDDLE)
                hole = self.m.new_int_var(0, room, f"tester {t} group {g} left free")
                for a, b in itertools.product(range(g), range(g + 1, len(GROUPS))):
                    self.m.add(hole >= room - sum(groups[g])).only_enforce_if(used[a], used[b])
                holes.append(hole)
            for g in range(1, len(GROUPS) - 1):
                for a, b in itertools.product(range(g), range(g + 1, len(GROUPS))):
                    for p, zones in self.zone.items():
                        self.m.add_bool_or(~self.out[p], ~zones[t * ZONES + g], ~used[a], ~used[b], kept_in[p])
        return holes, list(kept_in.values())

    def _far(self) -> list[Var]:
        """Per pin whether it is out of order and lies at the far end of its tester's stretch. Its line joins the
        tester's others at the outside of their first or their last group (`exact`), and crosses every line between
        its pin and there. Going round the target from the pin, the tester's stretch comes after the stretches of
        some testers one way and of some the other way; the near end is the one with fewer of them between.
        """
        n = TESTERS * ZONES
        far = []
        for p in self.pins:
            far.append(self.m.new_bool_var(f"{p} at the far end"))
            steps = self.reached[p]  # steps[k - 1]: at this pin the ring has come to zone k
            for t, k in itertools.permutations(range(TESTERS), 2):  # its tester, and the one whose stretch it lies in
                ahead, behind = (t - k) % TESTERS, (k - t) % TESTERS
                if ahead == behind:
                    continue
                for turn, g in itertools.product((0, n), range(ZONES)):
                    low, high = k * ZONES + turn, (k + 1) * ZONES + turn
                    here = [~self.out[p], ~self.zone[p][t * ZONES + g]]
                    here += [~steps[low - 1]] if low else []
                    here += [steps[high - 1]] if high < 2 * n else []
                    # the near end is the stretch's first group if it lies ahead, else its last
                    for other in range(g) if ahead < behind else range(g + 1, ZONES):
                        self.m.add_bool_or(*here, ~self.groups_used[t][other], far[-1])
        return far

    def _sides(self) -> cp_model.LinearExprT:
        """How much wider than a side of the target is what stands in front of it, the four sides together, in um
        (`SIDE`, and what each pin takes of it).
        """
        fast: dict[str, list[Var]] = {}
        for u in UNITS:
            for (_, _, p), pick in self.picks[u.name].items() if u.needs.fast_edges else ():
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
        over = [self.m.new_int_var(0, round(4000 * SIDE), f"side {s} too wide") for s in range(len(sides))]
        for too_wide, widths in zip(over, sides, strict=True):
            self.m.add(too_wide >= sum(widths) - round(1000 * SIDE))
        return sum(over)

    def _ring(self) -> dict[str, Var]:
        """The pins out of order. Going once around the target, the ring's zones may only go forward, at most one turn;
        a pin in order lies in the zone that has been reached.
        """
        n = TESTERS * ZONES
        # reached[p][k]: at pin p the ring has come to zone k or further; zones beyond n are the next turn's
        reached = {p: [self.m.new_bool_var(f"{p} reached {k}") for k in range(1, 2 * n)] for p in self.pins}
        self.reached = reached
        out = {p: self.m.new_bool_var(f"{p} out of order") for p in self.pins}
        for p, steps in reached.items():
            self.next_turn[p] = steps[n - 1]
            for a, b in itertools.pairwise(steps):
                self.m.add_implication(b, a)
            bounds = [None, *steps, None]
            for z, here in enumerate(self.zone[p]):
                # in zone z, and in order: z has been reached and z + 1 not, on this turn or the next
                turns = [self._between(bounds[k], bounds[k + 1]) for k in (z, z + n)]
                self.m.add_bool_or(~here, out[p], *turns)
        for a, b in itertools.pairwise(self.pins):
            for x, y in zip(reached[a], reached[b], strict=True):
                self.m.add_implication(x, y)
        first, last = reached[self.pins[0]], reached[self.pins[-1]]
        for k in range(n - 1):
            self.m.add_implication(last[k + n], first[k])
        self.m.add(first[n - 1] == 0)
        return out

    def _between(self, low: Var | None, high: Var | None) -> Var:
        """Set only if `low` is and `high` isn't."""
        v = self.m.new_bool_var("")
        if low is not None:
            self.m.add_implication(v, low)
        if high is not None:
            self.m.add_implication(v, ~high)
        return v


def solve() -> Assignment:
    """The best assignment, each goal proven and held while the next is solved.

    Raises:
        RuntimeError: a goal without a proven optimum.

    """
    model = Model()
    m = model.m
    solver = cp_model.CpSolver()
    solver.parameters.num_workers = WORKERS
    goals = (
        ("target pins", -sum(v for on in model.on.values() for v in on)),
        ("testers", sum(model.used)),
        ("pins out of order", sum(model.out.values())),
        ("tests on several testers", sum(1 - v for v in model.single)),
        ("pins out of order inside a stretch", sum(model.kept_in)),
        ("pins out of order at the far end of a stretch", sum(model.far)),
        ("width beyond the target's sides, um", model.wide),
        ("lines of the fullest tester", model.fullest),
        ("unused tester pins between used ones", sum(model.holes)),
    )
    for name, goal in goals:
        m.minimize(goal)
        status = solver.solve(m)
        if status != cp_model.OPTIMAL:
            msg = f"{name}: {solver.status_name(status)}"
            raise RuntimeError(msg)
        best = round(solver.objective_value)
        sys.stderr.write(f"{name}: {abs(best)}, proven in {solver.wall_time:.0f} s\n")
        m.add(goal <= best)
        m.clear_hints()
        for i in range(len(m.proto.variables)):
            v = m.get_int_var_from_proto_index(i)
            m.add_hint(v, solver.value(v))
    return exact(model, solver)


def exact(model: Model, solver: cp_model.CpSolver) -> Assignment:
    """The tester pins: in each group, the lines in the order of the ring, each with its controls beside it."""
    value = solver.value
    zone = {p: next(z for z, v in enumerate(zs) if value(v)) for p, zs in model.zone.items() if value(sum(zs))}
    order = sorted(zone, key=lambda p: (zone[p], 1 - value(model.next_turn[p]), places()[p]))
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
    out = {p for p, v in model.out.items() if value(v)}
    lines, controls, free, passed_on = {}, {}, {}, {}
    for t in range(value(sum(model.used))):
        free[t] = [g for group in GROUPS for g in reversed(group)]
        here = [p for p in order if zone[p] // ZONES == t]
        begin, last = (f(zone[p] for p in here) % ZONES for f in (min, max))
        # a pin out of order lies at the outside of the first or the last group: before the others, or after them
        # and a switch aside lies outside them all, at an end of the stretch
        here.sort(key=lambda p: (zone[p], _outside(zone[p] % ZONES, begin, last, p in model.aside) if p in out else 0))
        # SYNC and TRIG on the two lowest pins both reaches hold: the tester's layout takes them out at its back
        shared = list(GROUPS[MIDDLE])[:SHARED_PINS]
        passed_on[str(t)] = shared
        free[t] = [g for g in free[t] if g not in shared]
        for z, pins in itertools.groupby(here, key=zone.__getitem__):
            group = [g for g in free[t] if g in GROUPS[z % len(GROUPS)]]
            pins_here = list(pins)
            count = sum(1 + extra[p] for p in pins_here)
            # the first group's lines take its low end, the others' their high end: the band has no gap
            take = iter(group[-count:] if z % ZONES == begin else group[:count])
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
        out_of_order=[rail(p) for p in sorted(out, key=places().__getitem__) if p not in model.aside],
    )


def _outside(group: int, begin: int, last: int, aside: bool) -> int:  # noqa: FBT001
    """Where in its group a pin out of order lies: before the others in the first group, after them in the last; a
    switch aside before or after those too, and in a tester's only group before.
    """
    side = (group == last) - (group == begin)
    return (2 * side or -2) if aside else side


@functools.cache
def assignment() -> Assignment:
    """The assignment, solved once for its inputs and then read back."""
    read = (
        repr(([(u.name, u.peripherals, u.roles, fast(u)) for u in UNITS], [s.name for s in Supply]))
        + pathlib.Path(__file__).read_text()
        + SUPPLY_FILE.read_text()
    )
    key = hashlib.sha256(read.encode() + PIN_DATA.read_bytes()).hexdigest()
    if RESULT.exists() and (kept := json.loads(RESULT.read_text()))["key"] == key:
        kept.pop("key")
        kept["supply"] = {s: tuple(g) for s, g in kept["supply"].items()}
        tuples = {
            "lines": {p: tuple(g) for p, g in kept["lines"].items()},
            "controls": {p: [tuple(g) for g in gs] for p, gs in kept["controls"].items()},
        }
        return Assignment(**kept | tuples)
    found = solve()
    RESULT.parent.mkdir(exist_ok=True)
    RESULT.write_text(json.dumps({"key": key} | asdict(found), indent=1))
    return found


if __name__ == "__main__":
    assignment()
