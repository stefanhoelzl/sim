"""The buses: each uninterrupted run of a tester's line pins leaves the tester as one, its lines closed up and
straight out as far as the tester's own parts stand in their way. Each line ends there on a point of the grid, and
goes on from it by itself (`room`).
"""

import itertools
import math
from dataclasses import dataclass, field
from typing import TYPE_CHECKING

import river
from river import GRID, PITCH, SLANT, STEPS, STRAIGHT, Field, Point

if TYPE_CHECKING:
    from lands import Box

STUBS = 3.5  # mm past its pins that nothing of a tester's reaches beyond
BESIDE = 0.9  # mm from a bus's outer pin: the pin beside it, and what stands in front of that
LEAVE = 0.1  # mm a line goes straight out past its pad before it turns into its lane
SHIFTS = [k * 0.05 for k in range(-24, 25)]  # mm a bus may lie aside from its pins
AGAINST = 3.0  # times as far a shift counts that lies away from where the bus's lines turn to: they come back by it


@dataclass
class Bus:
    """A run of a tester's pins: its nets in their order, their pads, and which way is out of the tester."""

    tester: str
    nets: list[str]
    pads: list[Point]
    out: Point
    tip: float  # mm from a pad's middle to its outer end
    ends: tuple[Point, Point]  # the first and the last pin of the tester's side it leaves from
    lanes: list[Point] = field(default_factory=list)  # where its lines end past the tester's stubs

    @property
    def step(self) -> int:
        """The step of the grid (`river.STEPS`) its lines go on along where they leave it."""
        return _leaves(self.out)[0]

    @property
    def pitch(self) -> float:
        """How far apart its lines lie, closed up."""
        return _leaves(self.out)[1]

    @property
    def half(self) -> float:
        """Half its width, to the middles of its outer lines."""
        return (len(self.nets) - 1) / 2 * self.pitch

    def name(self) -> str:
        """For a message."""
        return f"{self.tester} {self.nets[0]}..{self.nets[-1]}"


def left(d: Point) -> Point:
    """To the left of a direction, y running downwards (the side `river.offset` calls positive)."""
    return d[1], -d[0]


def dot(a: Point, b: Point) -> float:
    """The part of a along b."""
    return a[0] * b[0] + a[1] * b[1]


def ahead(p: Point, d: Point, by: float) -> Point:
    """A point moved along a direction."""
    return p[0] + d[0] * by, p[1] + d[1] * by


def reach(box: Box, out: Point, along: Point) -> tuple[float, float, float]:
    """How far out a box reaches, and from where to where along."""
    corners = list(itertools.product(box[::2], box[1::2]))
    aside = [dot(c, along) for c in corners]
    return max(dot(c, out) for c in corners), min(aside), max(aside)


def middle(points: list[Point]) -> Point:
    """The middle of some points."""
    return sum(x for x, _ in points) / len(points), sum(y for _, y in points) / len(points)


def _sense(points: list[Point], across: Point) -> float:
    """Whether points in their order run along a direction (1) or against it (-1)."""
    mean = (len(points) - 1) / 2
    return -1.0 if sum((k - mean) * dot(p, across) for k, p in enumerate(points)) < 0 else 1.0


def _leaves(out: Point) -> tuple[int, float]:
    """The step of the grid that lines go on along where they leave a tester's side, and how far apart they lie
    closed up: a spacing, or as far as the grid asks of lines side by side along that step, `STRAIGHT` points or
    `SLANT` slanted rows apart. Of the step along the grid and the slanted one, the one that asks less.
    """
    found = []
    for e, (sx, sy) in enumerate(STEPS):
        along = (sx * out[0] + sy * out[1]) / math.hypot(sx, sy)
        if along > 0:
            rows = SLANT * GRID / math.sqrt(2) if sx and sy else STRAIGHT * GRID
            found.append((max(PITCH, rows / along), -along, e))
    pitch, _, step = min(found)
    return step, pitch


def leave_tester(f: Field, alone: Field, bus: Bus, toward: Point) -> list[list[Point]] | None:
    """The bus's lines from its pins out between the tester's supply capacitors, closed up as far out as the
    capacitors reach that lie between it and where its lines begin (`toward`): of the tester's block `alone`, so that
    what stands further out doesn't draw them on toward it. Each ends on the point of the grid
    nearest there, its lane as far aside as that point lies. Each line runs straight from its pad's tip to its
    lane's end, so that the lines draw together like a fan; where something stands in that way, it steps aside
    into its lane right in front of its pin, at 45 degrees, and runs out in it.
    """
    across = left(bus.out)
    turns = math.copysign(1.0, dot(toward, across) - dot(middle(bus.pads), across))  # the side its lines turn to
    for shift in sorted(SHIFTS, key=lambda s: (abs(s) * (1.0 if s * turns >= 0 else AGAINST), -s * turns)):
        lanes = _closed(bus, shift)
        aside = [abs(dot(lane, across) - dot(pad, across)) for lane, pad in zip(lanes, bus.pads, strict=True)]
        deep = max(max(aside) + 2 * LEAVE, _passed(alone, bus, across, toward))
        fan, stepped = [], []
        for pad, lane in zip(bus.pads, lanes, strict=True):
            end = river.on_grid(ahead(lane, bus.out, bus.tip + deep), bus.step)
            tip = ahead(pad, bus.out, bus.tip + LEAVE)
            turn = LEAVE + abs(dot(end, across) - dot(pad, across))  # where the line reaches its lane, at 45 degrees
            foot = ahead(end, bus.out, dot(pad, bus.out) - dot(end, bus.out))  # its lane, where the pins lie
            fan.append([pad, tip, end])
            stepped.append([pad, tip, ahead(foot, bus.out, bus.tip + turn), end])
        for ways in (fan, stepped):
            if all(f.clear(way, net) for way, net in zip(ways, bus.nets, strict=True)):
                bus.lanes = [way[-1] for way in ways]
                return [river.corners(way) for way in ways]
    return None


def _closed(bus: Bus, shift: float) -> list[Point]:
    """A bus's lines closed up, side by side where its pins lie, a shift aside from the pins' middle."""
    across = left(bus.out)
    sense, mid, mean = _sense(bus.pads, across), middle(bus.pads), (len(bus.pads) - 1) / 2
    return [ahead(mid, across, shift + sense * (k - mean) * bus.pitch) for k in range(len(bus.pads))]


def _passed(f: Field, bus: Bus, across: Point, toward: Point) -> float:
    """How far from the pins' tips a bus must go out to turn to where its lines begin with nothing in its way: along
    its side of the tester as far as that lies, at least past the pin beside its own, at most to the side's end.
    """
    mid = middle(bus.pads)
    low, high = sorted(dot(p, across) - dot(mid, across) for p in bus.ends)
    least = max(abs(dot(p, across) - dot(mid, across)) for p in bus.pads) + BESIDE
    aside = dot(toward, across) - dot(mid, across)
    end = ahead(mid, across, min(max(math.copysign(max(abs(aside), least), aside), low), high))
    deep = STUBS
    while deep > LEAVE and f.clear([ahead(p, bus.out, bus.tip + deep) for p in (mid, end)], bus.nets[0]):
        deep -= river.GRID
    return deep + river.GRID
