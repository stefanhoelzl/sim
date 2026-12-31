"""The placement (guideline S-5): the target in the middle, each tester beside the pins it serves, every small part at
the pin it belongs to. Nothing overlaps, because a part takes the nearest place that is free.
"""

import functools
import itertools
import math
from collections import Counter, defaultdict
from dataclasses import dataclass, field, replace
from typing import TYPE_CHECKING, Any, override

import around
import below
import bends
import bus
import front
import layouts
import parts as p
import river
import room
from circuit import GND, Circuit, Item
from formulas import number
from lands import Box, land, turned
from pins import assignment
from supply import ASIDE, SWITCHED
from target_circuit import RAILS

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator

GRID = 0.25  # mm
ROUND = 0.6  # mm around each courtyard, for the tracks between
TURNS = (0, 90, 180, 270)
FULL = 360.0
LARGE = 40  # a part with more pins is a large chip
EDGE = 50.0  # mm from the middle to the board's edge
AROUND = 1.0  # mm kept free around a large chip, for its tracks and their vias
RING = 34.0  # mm from the target's middle to a tester's
NEARER = 8.0  # mm a tester stands nearer the target than the ring at most, where the rows before it leave the room
HOLES = [(x, y) for x in (4 - EDGE, EDGE - 4) for y in (4 - EDGE, EDGE - 4)]  # M3, in the corners
HOLE = 3.5  # mm around a hole for its screw
USB = "J_USB"
USB_EDGE = 3.19  # mm from the socket's origin to the board's edge: HRO's drawing, 5.79 from the pegs at -2.6
USB_CORNER = 34.0  # mm from an edge's middle the socket lies at most: its block stays clear of the corner's hole
USB_ASIDE = 2  # mm further along that it makes way for the clock's block, step by step
USB_MASTER = 20.0  # mm along the edge from the master to the socket
DOWN = 2.0  # mm at most from the end of a circuit's line to the via it goes down at, if its pin is out of order
CLOCK_BEHIND = 12.0  # mm behind the master's middle that the clock's block lies
CLOCK_FAR = 15.0, 50.0  # mm from there at most, the next where it finds no room
CLOCK_STEP = 0.5  # mm between the places it tries
CLOCK_PAST = 5.0  # mm clockwise of the master's middle that the oscillator lies at least
CLOCK = "Y_CLOCK"
PROBE_STEP, PROBE_FAR, PROBE_SIZE = 0.5, 25.0, 1.5  # mm: a probe pad's search, and its size
PROBE_ROOM = river.PROBE_ROOM
# mm from a net's copper to its probe pad's middle, the nearest first
PROBE_OFF = (0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0)
PROBE_ALONG, PROBE_PITCH, PROBE_GAP = 2.0, 3.5, 8.0  # mm: a column of pads: moved at most, apart, and more at most
ASIDE_STEP, ASIDE_FAR = 0.5, 30.0  # mm between the places tried for it, and from its tester's pin at most
ON = 0.05  # mm: a point this close to a track lies on it
AGAIN = 2.0  # mm a tester moves before the ways of its lines are worked out again
STEP = 1.0  # mm between the places a tester tries, along the ring and toward the target
ASIDE_MOST = 45.0  # mm along the ring from the middle of its stretch that a tester stands at most, either way
DEEP = 0.5  # and toward the target or away from it
FURTHER = 5.0  # mm further out than the ring that a tester stands at most, where the bus round the board gives way
NEAR_TARGET = 0.1  # what a mm from the target counts beside a mm aside from the middle of its stretch
BETWEEN = 3.0  # mm between the blocks of two testers: ten lines pass
ROOMLESS = 1000.0  # mm aside that a mm of missing room counts as much as, where a tester stands
UPS_APART = (
    0.25  # mm more than their room between two lines that come up: their copper's rooms don't meet (`river.Field`)
)
LEAVE_PIN = 0.3  # mm straight out of a pin before its line can turn aside
CLOSE = 10.0  # how much more a circuit counts that must lie close to its pin, against the others of its side
SIDES = ((1, 0), (0, 1), (-1, 0), (0, -1))
# mm from a target pin's middle inwards to its via, for the nets of the planes
UNDER = {GND: 1.05, "VDD": 1.65}
SLOPE = 0.7  # mm aside per mm inwards: at 45 degrees two pins' ways to their vias would lie too near each other
BEYOND = 0.6  # mm from a capacitor's ground pad to its via
BESIDE = 0.58  # mm from the middle of a resistor to that of a line that passes it
RANK = 2.2  # mm from a single resistor to one that stands behind it
SHIFTED = 0.5  # mm a circuit lies aside from its pins before their ways run along the side to it
ROUNDED = 0.001  # mm: places are rounded to less
HERE, BEFORE, BOTH = range(3)  # who may go past a corner of the target: a side, the side before it, or both
CELL = 2.0  # mm of the grid the taken room is looked up in
CLAIM = 0.5  # mm: the pieces a track's room is claimed in
COURT = 0.03  # mm round a capacitor's courtyard that a line's middle keeps from it
SNUG = 1.0  # mm from where a circuit's offset points to the middle of its part nearest the pin
ESCAPE = 1.0  # mm out from a pin's tip where its circuit begins at the nearest
CLEARANCE = 0.1  # mm between copper of two nets (schematic.FAB)
LANE_CLEAR = river.VIA_SIZE / 2 + river.CLEARANCE + river.WIDTH / 2  # mm from a via's middle to a lane's at least
PAST = river.REACH - CLEARANCE + river.GRID  # mm a line's middle keeps from a claimed box, which holds the clearance
TIP = 0.65  # mm from a target pad's middle to its outer end
SUPPLIES = ("+3V3", "+5V")
LEAVE = 4.0  # mm in front of a large chip's pin, where its track leaves


@dataclass(frozen=True)
class Place:
    """Where a part lies: its middle (mm, y downwards) and its turn (degrees)."""

    x: float
    y: float
    turn: int

    def pad(self, item: Item, pad: str) -> tuple[float, float]:
        """The middle of one of the part's pads."""
        x, y = turned(land(item.part.land).pads[pad], self.turn)
        return self.x + x, self.y + y

    def box(self, item: Item, more: float = 0.0) -> Box:
        """The part's courtyard on the board."""
        x0, y0, x1, y1 = land(item.part.land).court
        corners = [turned(c, self.turn) for c in itertools.product((x0, x1), (y0, y1))]
        xs, ys = [self.x + c[0] for c in corners], [self.y + c[1] for c in corners]
        return min(xs) - more, min(ys) - more, max(xs) + more, max(ys) + more


def _way(chip: Place, pad: tuple[float, float]) -> Box:
    """The strip in front of a chip's pin, outwards."""
    (x, y), dx, dy = pad, pad[0] - chip.x, pad[1] - chip.y
    thin = 0.1
    if abs(dx) > abs(dy):
        return (min(x, x + math.copysign(LEAVE, dx)), y - thin, max(x, x + math.copysign(LEAVE, dx)), y + thin)
    return (x - thin, min(y, y + math.copysign(LEAVE, dy)), x + thin, max(y, y + math.copysign(LEAVE, dy)))


def overlap(a: Box, b: Box) -> bool:
    """Whether two boxes share an area."""
    return a[0] < b[2] and b[0] < a[2] and a[1] < b[3] and b[1] < a[3]


type Way = tuple[tuple[float, float], tuple[float, float]]


def distance(a: tuple[float, float], b: tuple[float, float]) -> float:
    """The straight way between two points."""
    return math.dist(a, b)


class Boxes(dict[str, Box]):
    """The room taken so far, by name, and looked up by place."""

    def __init__(self) -> None:
        """None yet."""
        super().__init__()
        self.cells: dict[tuple[int, int], set[Box]] = defaultdict(set)

    @staticmethod
    def _cells(box: Box) -> itertools.product[tuple[int, int]]:
        x0, y0, x1, y1 = (math.floor(v / CELL) for v in box)
        return itertools.product(range(x0, x1 + 1), range(y0, y1 + 1))

    @override
    def __setitem__(self, name: str, box: Box) -> None:
        """Takes room."""
        super().__setitem__(name, box)
        for c in self._cells(box):
            self.cells[c].add(box)

    def over(self, box: Box) -> bool:
        """Whether some of a box's room is taken."""
        return any(overlap(box, b) for c in self._cells(box) if c in self.cells for b in self.cells[c])


class Board:
    """The places found so far."""

    def __init__(self, circuit: Circuit) -> None:
        """An empty board for a circuit."""
        self.circuit, self.nets = circuit, circuit.nets()
        self.items = {i.ref: i for i in circuit.items}
        self.places: dict[str, Place] = {}
        self.boxes = Boxes()
        for n, (x, y) in enumerate(HOLES, 1):
            self.boxes[f"H{n}"] = (x - HOLE, y - HOLE, x + HOLE, y + HOLE)

        self.tracks: list[layouts.Track] = []  # those the layouts bring, and their vias and copper areas
        self.vias: list[layouts.Via] = []
        self.zones: list[layouts.Zone] = []
        self.ways: list[tuple[Box, str]] = []  # in front of each connected pin of a large chip, with its net
        self.fans: list[layouts.Track] = []  # the lines' first pieces at the testers
        self.beyond: list[tuple[float, float]] = []  # the testers' vias for which the bus round the board gives way
        self.exits: dict[str, list[layouts.Exit]] = {}  # per chip with a layout of its own: where its tracks end open
        self.planes: list[dict[str, Any]] = []  # the planes as they lie in the end (`below.planes`)
        self.lanes: dict[str, float] = {}  # per line in the ring round the target: how far out its lane lies
        coils = {n for i in circuit.items if i.block == "target" and i.ref.startswith("L_") for n in i.nets.values()}
        self.power = {*RAILS, *coils, *(n for n in self.nets if n.endswith("1V1"))}  # the nets that carry a supply
        self.sharp = 0  # bends sharper than 45 degrees that have no room to be cut
        self.close: set[str] = set()  # the resistors that stand in two ranks (`_ranks`): their courtyard is their room
        self.outside: set[str] = set()  # the parts at the board's edge, outside the bus round the board
        self.open = ""  # the first line or circuit that doesn't fit, and why

    def put(self, ref: str, place: Place) -> None:
        """Lays a part down."""
        item = self.items[ref]
        self.places[ref] = place
        self.boxes[ref] = place.box(item, self.margin(ref) + (AROUND if len(item.part.pins) > LARGE else 0))
        if len(item.part.pins) > LARGE:
            self.ways += [(_way(place, place.pad(item, pad)), net) for pad, net in item.nets.items() if net != GND]

    def margin(self, ref: str) -> float:
        """How much room round its courtyard a part keeps, for the tracks between."""
        return 0.0 if ref in self.close else ROUND / 2

    def free(self, ref: str, place: Place) -> bool:
        """Whether a part can lie there: on the board and over no other."""
        box = place.box(self.items[ref], self.margin(ref))
        return max(map(abs, box)) <= EDGE and not self.boxes.over(box)

    def width(self, net: str) -> float:
        """How wide a net's tracks are."""
        return river.POWER if net in self.power else river.WIDTH

    def pads(self, net: str) -> list[tuple[str, str]]:
        """The pads of a net on parts that already lie."""
        return [(ref, pad) for ref, pad in self.nets.get(net, []) if ref in self.places]


def testers(board: Board) -> None:
    """Where each tester stands at first: in front of the middle of its stretch of target pins, turned to the target
    (`_facing`); one whose own vias would lie in the lanes of the bus round the board there (near a corner, turned
    aslant) stands as far along the ring from there, either way, as keeps them out (`_in_lanes`). `make_way` moves
    it where a circuit needs the room; only then it is laid down.
    """
    board.put("U_TARGET", Place(0, 0, 0))
    for ref in _testers(board):
        x, y = _middle(board, ref)
        far = RING / max(abs(x), abs(y))
        first = round(x * far / GRID) * GRID, round(y * far / GRID) * GRID
        spots = (_round_ring(first, sense * k * GRID) for k in range(int(RING / GRID) + 1) for sense in (1, -1))
        board.places[ref] = next(at for at in (_facing(board, ref)(s) for s in spots) if not _in_lanes(board, ref, at))


def _round_ring(at: tuple[float, float], far: float) -> tuple[float, float]:
    """The place a way along the testers' ring from a place on it, round its corners; clockwise as seen if positive."""
    x, y = at
    while abs(far) > ROUNDED:
        # the side the place lies on, and the way along it: top to the right, right down, bottom to the left, left up
        way = next(
            w
            for w, on in (((1, 0), y == -RING), ((0, 1), x == RING), ((-1, 0), y == RING), ((0, -1), x == -RING))
            if on and (w[0] * x + w[1] * y) * math.copysign(1, far) < RING
        )
        step = min(abs(far), RING - (way[0] * x + way[1] * y) * math.copysign(1, far))
        x, y = x + math.copysign(step, far) * way[0], y + math.copysign(step, far) * way[1]
        far -= math.copysign(step, far)
    return x, y


def _in_lanes(board: Board, ref: str, at: Place) -> bool:
    """Whether a tester's own layout, with the tester at a place, has a via where the bus round the board runs. The bus
    gives way to a slave (`around.GIVES`), but not on the master's side, where the socket and the clock stand.
    """
    master = next(r for r in _testers(board) if board.items[r].block == "master")
    home = max(SIDES, key=lambda u: bus.dot(_middle(board, master), u))
    reach = around.INNER - LANE_CLEAR
    gives = {side: 0.0 if ref == master or side == home else around.GIVES for side in SIDES}
    vias = [via.at for via in _laid(board, ref, at)[2].vias]
    return any(bus.dot(via, side) > reach + more for via in vias for side, more in gives.items())


def _testers(board: Board) -> list[str]:
    """The testers, the master first."""
    return sorted(r for r, i in board.items.items() if i.part is p.TESTER)


def _stretch(board: Board, ref: str) -> list[tuple[int, str]]:
    """A tester's lines (target pin, tester pin) along its stretch of target pins."""
    target = board.items["U_TARGET"]
    count = len(land(target.part.land).pads)
    lines = sorted((int(a), b) for a, b in _lines(target, board.items[ref]))
    gaps = [(b[0] - a[0]) % count for a, b in zip(lines, lines[1:] + lines[:1], strict=True)]
    start = (gaps.index(max(gaps)) + 1) % len(lines)
    return lines[start:] + lines[:start]


def _middle(board: Board, ref: str) -> tuple[float, float]:
    """The target pad in the middle of a tester's stretch."""
    target = board.items["U_TARGET"]
    count = len(land(target.part.land).pads)
    lines = _stretch(board, ref)
    first, last = lines[0][0], lines[-1][0]
    return board.places["U_TARGET"].pad(target, str((first + (last - first) % count // 2 - 1) % count + 1))


def _facing(board: Board, ref: str) -> Callable[[tuple[float, float]], Place]:
    """A tester at each place it is asked for, turned so that the middle of its pins that have lines faces the target's
    middle (`_front`), to the nearest degree.
    """
    toward = _front(board.items[ref], [int(b) for _, b in _stretch(board, ref)])

    def facing(at: tuple[float, float]) -> Place:
        want = math.atan2(-at[1], -at[0])  # the target's middle
        exact = math.degrees(math.atan2(toward[1], toward[0]) - want)
        near = sorted({math.floor(exact) % int(FULL), math.ceil(exact) % int(FULL)})
        return Place(*at, min(near, key=lambda q: abs(_off(math.atan2(*turned(toward, q)[::-1]) - want))))

    return facing


def make_way(board: Board, stands: list[Stand]) -> None:
    """Moves the testers where the rows need the room they stand in: all of them together (`_together`), each as little
    aside from the middle of its stretch as it can, along the ring, round its corners too, and nearer the target or
    further out (`_spots`). The block of each is free of the others', with room for lines between them (`BETWEEN`), of
    every circuit of the rows and of every way out of a pin; between each of its lines, as it leaves the tester
    (`_fans`), and all that stands there is the room for the lines that lie between the two (`room.lacking`). Where no
    such places are, they stand where little room is missing; the line that finds no way says so when it is laid. The
    bus round the board gives way to a slave that stands further out (`_in_lanes`).

    Raises:
        ValueError: the testers have no places clear of the rows and of each other.

    """
    standing = _standing(board, stands)
    ring = _circle(board, _buses(board))
    stood, begun = _stood(board, stands, ring), _begun(board, stands, ring)
    refs = _testers(board)
    missing = {ref: _missing(board, ref, ring, stood, begun) for ref in refs}
    options = {ref: sorted(_spots(board, ref), key=lambda option: option[0]) for ref in refs}

    @functools.cache
    def lost(ref: str, at: Place) -> float:
        """What the room missing at a place counts, in mm aside; inf: no place for the tester."""
        if any(map(standing.over, _room(board, ref, at))) or _in_lanes(board, ref, at):
            return math.inf
        return ROOMLESS * missing[ref](at)

    found = _together(board, options, lost)
    if found is None:
        msg = f"the testers find no places clear of the rows and of each other: {', '.join(refs)}"
        raise ValueError(msg)
    board.places.update(found)
    beyond = around.INNER - LANE_CLEAR
    vias = [via.at for ref in refs for via in _laid(board, ref, found[ref])[2].vias]
    board.beyond = [at for at in vias if max(map(abs, at)) > beyond]


def _spots(board: Board, ref: str) -> Iterator[tuple[float, Place]]:
    """Where a tester may stand, and what each place counts, in mm: along the ring, `STEP` by `STEP` either way from in
    front of the middle of its stretch, and from each place there straight toward the target and away from it. It
    counts how far aside the place lies, how far further out than the ring, and a little how far from the target.
    """
    facing = _facing(board, ref)
    x, y = _middle(board, ref)
    far = RING / max(abs(x), abs(y))
    for k in range(-round(ASIDE_MOST / STEP), round(ASIDE_MOST / STEP) + 1):
        spot = _round_ring((x * far, y * far), k * STEP)
        for n in range(-round(FURTHER / DEEP), round(NEARER / DEEP) + 1):
            away = math.hypot(*spot) - n * DEEP
            near = away / math.hypot(*spot)
            at = facing((round(spot[0] * near / GRID) * GRID, round(spot[1] * near / GRID) * GRID))
            yield abs(k) * STEP + max(-n * DEEP, 0.0) + away * NEAR_TARGET, at


def _wider(box: Box, by: float) -> Box:
    """A box, wider on every side."""
    return box[0] - by, box[1] - by, box[2] + by, box[3] + by


def _in_turn(places: dict[str, Place]) -> list[str]:
    """Testers in the order in which they stand round the target, from the first by name."""
    order = sorted(places, key=lambda ref: math.atan2(places[ref].y, places[ref].x))
    first = order.index(min(order))
    return order[first:] + order[:first]


def _together(
    board: Board, options: dict[str, list[tuple[float, Place]]], lost: Callable[[str, Place], float]
) -> dict[str, Place] | None:
    """A place for each tester of those it may take (what it counts, the least first), none nearer another's than
    `BETWEEN`, and in the order round the target in which they stand now: those that count least in all, with what is
    `lost` at each place, which is worked out only where the count alone doesn't rule a place out. None: there are
    none.
    """
    rooms = functools.cache(lambda ref, at: _room(board, ref, at))
    wide = functools.cache(lambda ref, at: [_wider(box, BETWEEN) for box in rooms(ref, at)])
    apart = functools.cache(lambda a, at, b, to: not any(overlap(x, y) for x in wide(a, at) for y in rooms(b, to)))

    def alone(ref: str) -> float:
        """What a tester's best place costs with no other in its way."""
        least = math.inf
        for length, at in options[ref]:
            if length >= least:
                break
            least = min(least, length + lost(ref, at))
        return least

    refs = sorted(options, key=lambda ref: -len(board.items[ref].nets))
    rest = [sum(map(alone, refs[n:])) for n in range(len(refs) + 1)]
    turn = _in_turn({ref: board.places[ref] for ref in refs})
    best, found = math.inf, None

    def seek(chosen: dict[str, Place], cost: float) -> None:
        nonlocal best, found
        if len(chosen) == len(refs):
            best, found = cost, chosen
            return
        ref, after = refs[len(chosen)], rest[len(chosen) + 1]
        for length, at in options[ref]:
            if cost + length + after >= best:
                break
            more = {**chosen, ref: at}
            if _in_turn(more) != [r for r in turn if r in more]:
                continue
            if cost + length + lost(ref, at) + after < best and all(apart(o, to, ref, at) for o, to in chosen.items()):
                seek(more, cost + length + lost(ref, at))

    seek({}, 0.0)
    return found


def _missing(
    board: Board, ref: str, ring: list[str], stood: list[tuple[Box, int, int]], begun: dict[str, tuple[float, float]]
) -> Callable[[Place], float]:
    """How much room is missing between a tester's lines and what stands at the target, with the tester at a place;
    its lines leave it as they do near there.
    """
    order = _run(board, ref, [b for b in _buses(board) if b.tester == ref])
    first, sense = ring.index(order[0]), 1 if ring[(ring.index(order[0]) + 1) % len(ring)] in order[1:2] else -1

    def among(n: int) -> int:  # a line of the ring, counted as the tester's
        return sense * ((n - first + len(ring) // 2) % len(ring) - len(ring) // 2)

    things = [(box, among(a), among(b)) if sense > 0 else (box, among(b), among(a)) for box, a, b in stood]
    fans: dict[Place, list[tuple[int, list[tuple[float, float]]]]] = {}

    def missing(at: Place) -> float:
        near = min(fans, key=lambda f: math.dist((f.x, f.y), (at.x, at.y)), default=None)
        if near is None or math.dist((near.x, near.y), (at.x, at.y)) > AGAIN:
            was, board.places[ref] = board.places[ref], at
            ways = _fans(board, ref, [b for b in _buses(board) if b.tester == ref], begun)
            board.places[ref], near = was, at
            fans[at] = [(order.index(net), _points(way)) for net, way in ways.items() if net in order]
        return room.lacking([(k, [_carried(q, near, at) for q in way]) for k, way in fans[near]], things)

    return functools.cache(missing)


def _points(way: list[tuple[float, float]], apart: float = GRID) -> list[tuple[float, float]]:
    """Points along a way, `apart` at most."""
    found: list[tuple[float, float]] = [way[0]]
    for a, b in itertools.pairwise(way):
        steps = math.ceil(math.dist(a, b) / apart) or 1
        found += [bus.ahead(a, (b[0] - a[0], b[1] - a[1]), k / steps) for k in range(1, steps + 1)]
    return found


def _carried(q: tuple[float, float], was: Place, at: Place) -> tuple[float, float]:
    """A point of a tester's block as it lies when the tester stands at another place."""
    x, y = turned((q[0] - was.x, q[1] - was.y), at.turn - was.turn)
    return at.x + x, at.y + y


def _fans(
    board: Board, ref: str, buses: list[bus.Bus], begun: dict[str, tuple[float, float]]
) -> dict[str, list[tuple[float, float]]]:
    """A tester's lines as they leave it where it stands (`bus.leave_tester`), with nothing but its own block round
    them: each net's way from its pin (`begun`: where the lines begin at the target). A bus that finds no way out is
    left out; it says so when it is laid.
    """
    field = _block(board, ref)
    ways: dict[str, list[tuple[float, float]]] = {}
    middle = board.places["U_TARGET"]
    for b in buses:  # a bus turns to where its lines in order begin; one with none, to the target
        toward = [begun[n] for n in b.nets if n in begun] or [(middle.x, middle.y)]
        found = bus.leave_tester(field, field, b, bus.middle(toward))
        for net, way in zip(b.nets, found or [], strict=False):
            ways[net] = way
            river.draw(field, net, way)
    return ways


def _block(board: Board, ref: str) -> river.Field:
    """A tester's own block where it stands, with nothing else round it."""
    field = river.Field()
    _, _, done = _laid(board, ref, board.places[ref])
    for r, ((x, y), turn) in done.parts.items():
        river.add_part(field, board.items[r], (x, y, turn))
    river.add_copper(field, done.tracks, done.vias)
    return field


def _circle(board: Board, buses: list[bus.Bus]) -> list[str]:
    """Every line's net in the order the lines begin round the target: tester after tester, each tester's lines in
    the order of its pins.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]

    ups = coming_up(board)

    def place(net: str) -> float:
        return room.round_one(ups[net].at if net in ups else at.pad(target, _pad_of(board, net)))

    runs = []
    for ref in _testers(board):
        run = _run(board, ref, [b for b in buses if b.tester == ref])
        steps = [place(b) - place(a) for a, b in itertools.pairwise(run)]
        rising = sum(1 for d in steps if 0 < d < 2 * room.ROUND or d < -2 * room.ROUND)  # a step back past the start
        falling = sum(1 for d in steps if -2 * room.ROUND < d < 0 or d > 2 * room.ROUND)
        runs.append(run if rising >= falling else run[::-1])
    return [net for run in sorted(runs, key=lambda run: place(run[0])) for net in run]


def _run(board: Board, ref: str, buses: list[bus.Bus]) -> list[str]:
    """A tester's lines in order, in the order of its pins, from its back on (`_from_back`); a line out
    of order among them, since it comes up at the target at its place in that order.
    """
    item = board.items[ref]
    number = {net: int(q) for q, net in item.nets.items()}
    order, ups = _pins_of_lines(board), coming_up(board)
    nets = (n for b in buses for n in b.nets if n in ups or _pin_of(board, n) in order)
    return sorted(nets, key=lambda n: _from_back()[number[n]])


def _begun(board: Board, stands: list[Stand], ring: list[str]) -> dict[str, tuple[float, float]]:
    """Where each line begins at the target as the rows are worked out: the outermost point of its net's copper
    there, of its way out of the pin or of its circuit's tracks and pads.
    """
    points: dict[str, list[tuple[float, float]]] = defaultdict(list)
    groups = _groups(board)
    for stand in stands:
        for pin, out, aside in stand.circuits:
            spots, tracks, _ = _drawn(board, pin, groups[pin], (out, aside))
            for t in tracks:
                points[t.net] += [t.start, t.end]
            for ref, spot in spots.items():
                for q, net in board.items[ref].nets.items():
                    points[net].append(spot.pad(board.items[ref], q))
        for net, way in stand.lines:
            points[net] += way
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    begun = {net: way[-1] for stand in stands for net, way in stand.ups}
    for net in (n for n in ring if n not in begun):
        out = _target_side(board, net)
        found = points[net] or [at.pad(target, _pad_of(board, net))]
        begun[net] = max(found, key=lambda q, out=out: q[0] * out[0] + q[1] * out[1])
    return begun


def _stood(board: Board, stands: list[Stand], ring: list[str]) -> list[tuple[Box, int, int]]:
    """What stands at the target as the rows are worked out (`_standing`'s boxes), each with its place among the
    lines round the target (`ring`): the first and the last line it is part of. A circuit's parts are part of each
    of the circuit's lines; what is part of no line stands between two: the line after it, then the line before it.
    """
    spot = {net: n for n, net in enumerate(ring)}
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    ups = coming_up(board)
    places = [room.round_one(ups[n].at if n in ups else at.pad(target, _pad_of(board, n))) for n in ring]

    def beside(pad: tuple[float, float]) -> tuple[int, int]:
        mine = room.round_one(pad)
        after = min(range(len(ring)), key=lambda n: (places[n] - mine) % (4 * room.ROUND))
        return after, (after - 1) % len(ring)

    def own(net: str, span: tuple[int, int]) -> tuple[int, int]:
        return (spot[net], spot[net]) if net in spot and net not in ups else span  # at its pin it is another's

    found: list[tuple[Box, int, int]] = []
    groups = _groups(board)
    for stand in stands:
        for pin, out, aside in stand.circuits:
            spots, tracks, vias = _drawn(board, pin, groups[pin], (out, aside))
            nets = {n for items in groups[pin].values() for i in items.values() for n in i.nets.values()} & (
                set(spot) - set(ups)
            )
            pad = at.pad(target, _pad_at(board, pin))
            span = (min(spot[n] for n in nets), max(spot[n] for n in nets)) if nets else beside(pad)
            boxes = [(place.box(board.items[ref], ROUND / 2), span) for ref, place in spots.items()]
            boxes += [(_box(t), own(t.net, span)) for t in tracks]
            boxes += [(_hole(v), own(v.net, span)) for v in vias]
            found += [(box, first, last) for box, (first, last) in boxes]
        for net, way in stand.lines:
            first, last = own(net, beside(way[0]))
            for a, b in itertools.pairwise(way):
                found += [(box, first, last) for box in _pieces(layouts.Track(net, "F.Cu", a, b, board.width(net)))]
        found += [(box, spot[net], spot[net]) for net, way in stand.ups for box in _up(net, way)]
    return found


def _standing(board: Board, stands: list[Stand]) -> Boxes:
    """The room the rows take as they are worked out: each circuit's parts, tracks, and vias, and each way out of a
    pin.
    """
    taken, groups = Boxes(), _groups(board)
    for stand in stands:
        for at, out, aside in stand.circuits:
            spots, tracks, vias = _drawn(board, at, groups[at], (out, aside))
            boxes = [spot.box(board.items[ref], ROUND / 2) for ref, spot in spots.items()]
            for box in (*boxes, *map(_box, tracks), *map(_hole, vias)):
                taken[str(len(taken))] = box
        for net, way in stand.lines:
            for a, b in itertools.pairwise(way):
                for box in _pieces(layouts.Track(net, "F.Cu", a, b, board.width(net))):
                    taken[str(len(taken))] = box
        for net, way in stand.ups:
            for box in _up(net, way):
                taken[str(len(taken))] = box
    return taken


def _room(board: Board, ref: str, at: Place) -> list[Box]:
    """The room a tester takes at a place: its block as it is laid there (`put`, `_own_layout`)."""
    _, _, done = _laid(board, ref, at)
    parts = [Place(x, y, turn).box(board.items[r], ROUND / 2) for r, ((x, y), turn) in done.parts.items() if r != ref]
    return [at.box(board.items[ref], ROUND / 2 + AROUND), *parts, *map(_box, done.tracks)]


def _laid(board: Board, chip: str, at: Place) -> tuple[str, dict[str, Item], layouts.Layout]:
    """A chip's own layout with the chip at a place: its name, its parts by role, and what it draws there."""
    items = {i.layout.split(":")[1]: i for i in board.circuit.items if i.layout and i.at == chip}
    name = items[next(iter(items))].layout.split(":")[0]
    nets = {
        role: items[r].nets[q]
        for (r, q), role in layouts.layout(name).nets.items()
        if r in items and q in items[r].nets
    }
    done = layouts.placed(name, (at.x, at.y), at.turn, {r: i.ref for r, i in items.items()}, nets)
    return name, items, replace(done, tracks=below.widened(board, done.tracks))


def _own_layout(board: Board, chip: str) -> None:
    """A chip's own layout around it (a tester's: Raspberry Pi's), turned with it: its parts, tracks, vias, and copper
    areas as drawn.
    """
    name, items, done = _laid(board, chip, board.places[chip])
    _check({name: items})
    for ref, ((x, y), turn) in done.parts.items():
        if ref != chip:
            board.put(ref, Place(x, y, turn))
    for n, t in enumerate(done.tracks):
        board.tracks.append(t)
        board.boxes[f"{chip} {n}"] = _box(t)
    board.vias += done.vias
    board.zones += done.zones
    board.exits[chip] = done.exits


def _split(board: Board, lines: list[tuple[int, str]]) -> int:
    """Where a band of lines (target pin, tester pin) divides: at the corner of the target nearest its middle, or at
    its middle; the index of the first line after it.
    """
    side = len(land(board.items["U_TARGET"].part.land).pads) // 4
    turns = [k for k in range(1, len(lines)) if (lines[k - 1][0] - 1) // side != (lines[k][0] - 1) // side]
    return min(turns, key=lambda k: abs(k - len(lines) / 2)) if turns else max(1, len(lines) // 2)


@functools.cache
def _from_back() -> dict[int, int]:
    """Each pin of a tester, counted from its back on: the longest run of its pins that are no GPIO, where the bus round
    the board leaves it.
    """
    count = len(land(p.TESTER.land).pads) - 1  # the last is the pad under the chip
    lines = sorted(int(q) for name, pads in p.TESTER.pins.items() if name.startswith("GPIO") for q in pads)
    gaps = [(b - a) % count for a, b in zip(lines, lines[1:] + lines[:1], strict=True)]
    first = lines[(gaps.index(max(gaps)) + 1) % len(lines)]
    return {(first + k - 1) % count + 1: k for k in range(count)}


def _front(tester: Item, used: list[int]) -> tuple[float, float]:
    """The middle of the stretch of a tester's pins that have lines, in its own frame: it faces the target, and its
    back (`_from_back`) faces away.
    """
    pads = land(tester.part.land).pads
    count = len(pads) - 1  # the last is the pad under the chip
    used = sorted(used, key=_from_back().__getitem__)
    middle = used[0] + ((used[-1] - used[0]) % count) / 2
    a, b = (pads[str((k - 1) % count + 1)] for k in (math.floor(middle), math.ceil(middle)))
    return (a[0] + b[0]) / 2, (a[1] + b[1]) / 2


def _off(angle: float) -> float:
    """An angle in radians, brought to between -pi and pi."""
    return (angle + math.pi) % (2 * math.pi) - math.pi


def _lines(target: Item, tester: Item) -> list[tuple[str, str]]:
    """The pads a tester's lines join, at the target and at the tester, without the few out of order; the line of a
    switched supply pin joins it through its load switch.
    """
    crossing = assignment().out_of_order
    own = {n.removesuffix("_T").removesuffix("_R").removeprefix("SWITCH_"): pad for pad, n in tester.nets.items()}
    own = {n: pad for n, pad in own.items() if n not in crossing}
    switched = {s.name for s in SWITCHED if s not in ASIDE}  # a switch at no pin has no line to one
    return [
        (pad, own[n])
        for pad, n in target.nets.items()
        if n in own and pad == _first(target, n) and (n in assignment().lines or n in switched)
    ]


@dataclass(frozen=True)
class Comes:
    """Where a line out of order comes up beside the target: its net, the side, and its place there in the row of the
    pads, between the two lines that its tester pin lies between.
    """

    net: str
    side: tuple[int, int]
    at: tuple[float, float]


def coming_up(board: Board) -> dict[str, Comes]:
    """Each line out of order that has a tester pin, and those of the controls in its circuit, by its net: its place
    in the bus (routing R-36).
    """
    target = board.items["U_TARGET"]
    count = len(land(target.part.land).pads)
    nets = {net for name in assignment().out_of_order for net in _of_pin(board, name)}
    found = {}
    for ref in _testers(board):
        item = board.items[ref]
        ours = {int(b): a for a, b in _stretch(board, ref)}  # the target pad of each tester pin in order
        crossing = {int(q): n for q, n in item.nets.items() if n in nets}
        pins = sorted(ours.keys() | crossing.keys(), key=_from_back().__getitem__)
        inner = [ours[q] for q in pins if q in ours]
        if sum((b - a) % count < count / 2 for a, b in itertools.pairwise(inner)) * 2 < len(inner) - 1:
            pins.reverse()  # the target's pads rise along them
        for crosses, run in itertools.groupby(range(len(pins)), key=lambda k: pins[k] in crossing):
            if not crosses:
                continue
            here = list(run)
            before = ours[pins[here[0] - 1]] if here[0] else None
            after = ours[pins[here[-1] + 1]] if here[-1] + 1 < len(pins) else None
            for n, k in enumerate(here, 1):
                net = crossing[pins[k]]
                part = n / (len(here) + 1)
                found[net] = Comes(net, *_between(board, _pad_of(board, net), (before, after), part))
    return found


def _of_pin(board: Board, name: str) -> set[str]:
    """The nets of a target pin and of its circuit, without the supplies."""
    target = board.items["U_TARGET"]
    found = {target.nets[_first(target, name)]}
    found |= {net for i in board.circuit.items if i.at == f"U_TARGET.{name}" for net in i.nets.values()}
    return {net for net in found if net not in below.NETS and not net.startswith("+")}


def _between(
    board: Board, pad: str, beside: tuple[int | None, int | None], part: float
) -> tuple[tuple[int, int], tuple[float, float]]:
    """The place in the row of the target's pads between two of them, a part of the way: on one side of the target; or,
    where they lie on two or one is missing, close to the one that lies nearer to the line's own pin.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    pads = [at.pad(target, str(q)) if q is not None else None for q in beside]
    before, after = pads
    if before is not None and after is not None and _side(before) == _side(after):
        return _side(before), (before[0] + (after[0] - before[0]) * part, before[1] + (after[1] - before[1]) * part)
    own = at.pad(target, pad)
    near = min((q for q in pads if q is not None), key=lambda q: math.dist(q, own))
    side = _side(near)
    pitch = math.dist(at.pad(target, "1"), at.pad(target, "2"))
    sense = 1.0 if near == before else -1.0  # the pads rise the way `_things` counts along a side
    along = (side[1] * sense, -side[0] * sense)
    return side, bus.ahead(near, along, pitch * (part if near == before else 1 - part))


def rows(board: Board) -> list[Stand]:
    """What stands in front of each side of the target, the whole side at once (`_stand`): its circuits and its plain
    lines in the order of their pins, as near to them as they fit, beyond the supply pins' capacitors (`_supply`). A
    capacitor that its pin's lane has no room for is such a circuit. Worked out before the
    testers have their places, with each in front of the middle of its stretch: a plain line runs out as far as its way
    there asks (`_turn`).

    Raises:
        ValueError: more stands in front of a side than fits there, or a circuit at the target stands in no row.

    """
    if not any(ref.startswith("C_TARGET") for ref in board.places):
        _supply(board)
    board.tracks = below.widened(board, board.tracks)
    fronts = {side: _things(board, side) for side in SIDES}
    ends = _ends(board, fronts)
    corners = _corners(board, fronts, ends)
    stood: dict[tuple[int, int], Stand] = {}
    for side in SIDES:
        stood[side] = _stand(board, side, fronts[side], ends[side], corners[side])
    stands = [stood[side] for side in SIDES]
    left = _groups(board).keys() - {at for stand in stands for at, _, _ in stand.circuits}
    if left:
        msg = f"{min(left)}: its circuit stands in no row"
        raise ValueError(msg)
    _come_up(board, stands)
    return stands


def wire(board: Board, stands: list[Stand]) -> str:
    """The lines from the target to the testers. First the circuits of the rows (`rows`) are laid, and the pins
    joined to them from the inside (`_join`), and the lines out of order cross to their places (`_crossings`). Then
    the lines leave their testers, bus by bus (`_buses`), and each
    tester's lines are laid from there to their pins, one by one (`_lay`). The first that doesn't fit stops it, since
    the pin assignment makes every line routable; returns what it is, or nothing.
    """
    fault = _rows_laid(board, stands)
    if fault:
        return fault
    field = _field(board)
    return (
        _bus_round(board, field)  # before the lines, which keep away from what it has on the top layer
        or next(filter(None, (_join(board, field, stand) for stand in stands)), "")
        or _crossings(board, field, stands)
        or _lines_laid(board, field, {net: way[-1] for stand in stands for net, way in stand.ups})
        or beside_testers(board)
        or probes(board)
    )


def _rows_laid(board: Board, stands: list[Stand]) -> str:
    """Lays the circuits of the rows; the first that lies over something, or nothing."""
    for stand in stands:
        for at, d, s in stand.circuits:
            try:
                _fit(board, at, _groups(board)[at], [(d, s)])
            except ValueError:
                return f"{at}: its circuit lies over something"
    return ""


def _bus_round(board: Board, field: river.Field) -> str:
    """Lays the bus round the board (`around.lay`), as far as it comes; what keeps it from being laid, or nothing."""
    fault, tracks, vias = around.lay(board, field, below.lower(board))
    _claim(board, [t for t in tracks if t.layer == "F.Cu"])
    board.tracks += [t for t in tracks if t.layer != "F.Cu"]
    for via in vias:
        board.vias.append(via)
        board.boxes[f"{via.net} {via.at}"] = _hole(via)
    return fault


def _crossings(board: Board, field: river.Field, stands: list[Stand]) -> str:
    """Each line out of order down at its pin, across on the bottom layer, and up at its place in the bus; the first
    that finds no way, or nothing.
    """
    ways = {net: way for stand in stands for net, way in stand.ups}
    laid, holes = len(board.tracks), len(board.vias)
    fault = below.cross(board, {net: way[0] for net, way in ways.items()})
    if fault:
        return fault
    for via in board.vias[holes:]:
        board.boxes[f"{via.net} {via.at}"] = _hole(via)
    ups = [via for via in board.vias[holes:] if via.at == ways[via.net][0]]
    river.add_copper(field, board.tracks[laid:], [via for via in board.vias[holes:] if via not in ups])
    for net in ways:  # what lies at its pin counts as another's from here on: the line begins where it comes up
        at = board.places[below.tester(board, net)]
        field.rename(
            net, f"{net} at its pin", (at.x - room.REACH, at.y - room.REACH, at.x + room.REACH, at.y + room.REACH)
        )
    river.add_copper(field, [], ups)
    for net, way in ways.items():
        if not field.clear(way, net):
            return f"{net}: its way from where it comes up is not free"
        _claim(board, river.draw(field, net, way))
    return ""


def _lines_laid(board: Board, field: river.Field, ups: dict[str, tuple[float, float]]) -> str:
    """The lines leave their testers, bus by bus, and each tester's are laid to their pins, or to where they
    come up (`ups`); the first that doesn't fit, or nothing.
    """
    buses = _buses(board)
    blocks = {ref: _block(board, ref) for ref in _testers(board)}
    for b in buses:
        ways = bus.leave_tester(field, blocks[b.tester], b, bus.middle(_starts(board, b, ups)[0]))
        if ways is None:
            return f"{b.name()}: no way out between the tester's stubs"
        for net, way in zip(b.nets, ways, strict=True):
            board.fans += river.draw(field, net, way)
            river.draw(blocks[b.tester], net, way)
    _claim(board, board.fans)
    lines = {ref: _in_order(board, ref, [b for b in buses if b.tester == ref], ups) for ref in _testers(board)}
    ring = _circle(board, buses)
    for n, ref in enumerate(_testers(board)):
        fault = _lay(board, field, ref, (lines[ref], _beside(lines, ring, ref, set(_testers(board)[n + 1 :]))), ups)
        if fault:
            return fault
    return ""


def probes(board: Board) -> str:
    """The bare pads to probe at, each on or beside the copper of its net (`_beside_copper`), as near it as it finds
    room clear of the parts, the tracks, and the vias, and of those places the nearest to the pad of its net on the part
    it stands beside (to that part, where it has no such pad); a line's anywhere along the line. The supplies' pads
    stand in a column: the pad of the supply that has no plane (the 5 V) beside its copper, moved along as far as
    the column needs, and under it the pads of those that have one, in the planes' order, each with its via in the
    pad (where VDD's island reaches it). What finds no place, or nothing.
    """
    top = bends.copper(board)
    board.planes = below.planes(board)
    steps = range(-round(PROBE_FAR / PROBE_STEP), round(PROBE_FAR / PROBE_STEP) + 1)
    rings = sorted(itertools.product(steps, steps), key=lambda ij: math.hypot(*ij))
    reach = PROBE_SIZE / 2 + PROBE_ROOM

    rooms: dict[str, Boxes] = {}  # per net the room taken, but for its own tracks: its pad may lie on them

    def fits(net: str, x: float, y: float) -> bool:
        if net not in rooms:
            rooms[net] = _but(board.boxes, f"{net} ")
        return (
            max(abs(x), abs(y)) + reach <= EDGE - PROBE_ROOM
            and not rooms[net].over((x - reach, y - reach, x + reach, y + reach))
            and top.free((net, (x, y), (x, y), PROBE_ROOM + PROBE_SIZE / 2))
            and (net not in below.NETS or below.in_reach(board, net, (x, y)))
        )

    def put(ref: str, x: float, y: float) -> None:
        board.put(ref, Place(round(x, 2), round(y, 2), 0))
        board.boxes[ref] = (x - reach, y - reach, x + reach, y + reach)  # with the room for a probe's tip and name
        for taken in rooms.values():
            taken[ref] = board.boxes[ref]

    def spots(item: Item) -> list[tuple[float, float]]:
        near, net = board.items[item.at], item.nets["1"]
        pad = next((q for q, n in near.nets.items() if n == net), None)
        at = board.places[near.ref]
        anchor = at.pad(near, pad) if pad is not None else (at.x, at.y)
        found = _beside_copper(board, net, anchor, far=math.inf if near.part is p.TESTER else PROBE_FAR)
        # or the nearest free place: with a via of its own down to its net's plane, or, for a line that runs between
        # others all along, joined to it by a hop under them
        around_ = [(anchor[0] + i * PROBE_STEP, anchor[1] + j * PROBE_STEP) for i, j in rings]
        if net not in below.NETS:  # the nearest to the line first: its hop is the shortest from there
            lines = [t for t in board.tracks if t.net == net and t.layer == "F.Cu"]
            around_.sort(key=lambda q: min((river.to_piece(q, t.start, t.end) for t in lines), default=0.0))
        return [*found, *around_]

    items = [i for i in board.circuit.items if i.part is p.PROBE]
    planes = [i for i in items if i.nets["1"] in below.NETS]
    planes.sort(key=lambda i: below.NETS.index(i.nets["1"]))  # VDD's before the 3.3 V's: nearer its island
    head = next((i for i in items if i not in planes and board.items[i.at].part is not p.TESTER), None)
    column = _column(head, planes, spots(head), fits) if head is not None else None
    for item, (x, y) in column or []:
        put(item.ref, x, y)
    for item in (i for i in items if i.ref not in board.places):
        net = item.nets["1"]
        spot = next(((x, y) for x, y in spots(item) if fits(net, round(x, 2), round(y, 2))), None)
        if spot is None:
            return f"{item.ref}: no free place beside the copper of {net}"
        put(item.ref, *spot)
    return ""


def _but(boxes: Boxes, own: str) -> Boxes:
    """The room taken, but for what a name begins with (a net's tracks)."""
    rest = Boxes()
    for name, box in boxes.items():
        if not name.startswith(own):
            rest[name] = box
    return rest


def _column(
    head: Item, under: list[Item], spots: list[tuple[float, float]], fits: Callable[[str, float, float], bool]
) -> list[tuple[Item, tuple[float, float]]] | None:
    """A column of probe pads: the first at the first of its places that fits, moved inwards along the board's x as
    far as the column fits, `PROBE_ALONG` at most; the others under it (down the board), `PROBE_PITCH` apart or as
    much further as each needs, up to `PROBE_GAP` more. None: no such column.
    """
    first = next(((x, y) for x, y in spots if fits(head.nets["1"], x, y)), None)
    if first is None:
        return None
    for k in range(round(PROBE_ALONG / PROBE_STEP), -1, -1):  # as far in from the bus at the edge as the column fits
        x = first[0] - math.copysign(k * PROBE_STEP, first[0])
        if not fits(head.nets["1"], x, first[1]):
            continue
        found, y = [(head, (x, first[1]))], first[1]
        for item in under:
            tries = (y + PROBE_PITCH + n * PROBE_STEP for n in range(round(PROBE_GAP / PROBE_STEP) + 1))
            y = next((q for q in tries if fits(item.nets["1"], x, q)), math.nan)
            if math.isnan(y):
                break
            found.append((item, (x, y)))
        else:
            return found
    return None


def _beside_copper(board: Board, net: str, anchor: tuple[float, float], far: float) -> list[tuple[float, float]]:
    """The places beside a net's copper on the top layer (its tracks, to both sides, and its pads, all round) that
    lie within `far` of a place, a probe pad's width and room off: the nearest to the copper first, and of those the
    nearest to the place. A pad there joins its net by a short track.
    """
    found = []
    for off in PROBE_OFF:
        for t in board.tracks:
            if t.net == net and t.layer == "F.Cu" and (length := math.dist(t.start, t.end)) > 0:
                ahead = ((t.end[0] - t.start[0]) / length, (t.end[1] - t.start[1]) / length)
                for k in range(math.ceil(length / PROBE_STEP) + 1):
                    on = bus.ahead(t.start, ahead, min(k * PROBE_STEP, length))
                    found += [(off, bus.ahead(on, (-side * ahead[1], side * ahead[0]), off)) for side in (1, -1)]
        for ref, q in board.pads(net):
            on = board.places[ref].pad(board.items[ref], q)
            found += [(off, bus.ahead(on, turned((1.0, 0.0), turn), off)) for turn in range(0, 360, 45)]
    near = [(off, math.dist(spot, anchor), spot) for off, spot in found if math.dist(spot, anchor) <= far]
    return [spot for _, _, spot in sorted(near)]


def beside_testers(board: Board) -> str:
    """The switches that stand at no pin (`supply.ASIDE`), one after the other. What is wrong, or nothing."""
    ways: list[tuple[float, float]] = []
    return next((wrong for s in ASIDE if (wrong := _beside_tester(board, f"U_{s.name}", ways))), "")


def _beside_tester(board: Board, chip: str, ways: list[tuple[float, float]]) -> str:
    """A switch's block that stands at no pin, with its layout, beside its tester: where its lines to the tester are
    shortest (`river.Reach`: past what lies, and the lines of the switches before it, `ways`, which take its own),
    in the room the lines leave (`_has_room`). What is wrong, or nothing.
    """
    pins = {
        n: board.places[r].pad(board.items[r], q)
        for i in board.circuit.items
        if chip in (i.ref, i.at)
        for n in i.nets.values()
        for r, q in board.nets[n]
        if board.items[r].part is p.TESTER and n not in below.NETS
    }
    field = below.upper_layer(board)
    reach = {net: river.Reach(field, net, pin, ways) for net, pin in pins.items()}
    drawn = {turn: _laid(board, chip, Place(0.0, 0.0, turn))[2] for turn in (0, 90, 180, 270)}
    count = round(EDGE / ASIDE_STEP)
    tries = [
        (cost, turn, (x, y))
        for turn, there in drawn.items()
        for x, y in itertools.product((k * ASIDE_STEP for k in range(-count, count + 1)), repeat=2)
        if (cost := sum(reach[e.net].far((e.at[0] + x, e.at[1] + y)) for e in there.exits if e.net in pins))
        <= ASIDE_FAR * len(pins)
    ]
    has_room = _has_room(board)
    turn, (x, y) = next(((turn, by) for _, turn, by in sorted(tries) if has_room(drawn[turn], by)), (-1, (0.0, 0.0)))
    if turn < 0:
        return f"{chip}: no room for its block within {ASIDE_FAR:.0f} mm of its tester's pin"
    done = _laid(board, chip, Place(x, y, turn))[2]
    ways += [q for e in done.exits if e.net in pins for q in reach[e.net].way(e.at)]
    for ref, ((px, py), q) in done.parts.items():
        board.put(ref, Place(px, py, q))
    _claim(board, done.tracks)
    board.vias += done.vias
    board.zones += done.zones
    board.exits[chip] = done.exits
    return ""


def _has_room(board: Board) -> Callable[[layouts.Layout, tuple[float, float]], bool]:
    """Whether a block, moved by so far, keeps clear of all that lies, on both layers, and each of its vias reaches its
    rail's plane, if the rail has one (`below.in_reach`).
    """
    top, low = bends.copper(board), around.lower_copper(board)
    board.planes = below.planes(board)  # as they lie so far: what a via of the block has to reach

    def fits(block: layouts.Layout, by: tuple[float, float]) -> bool:
        x, y = by
        if not all(board.free(ref, Place(px + x, py + y, turn)) for ref, ((px, py), turn) in block.parts.items()):
            return False
        for t in block.tracks:
            x0, y0, x1, y1 = _box(t)
            if board.boxes.over((x0 + x, y0 + y, x1 + x, y1 + y)):
                return False
        for v in block.vias:
            at = v.at[0] + x, v.at[1] + y
            hole = v.net, at, at, v.size / 2
            if not (
                top.free(hole) and low.free(hole) and (v.net not in below.NETS or below.in_reach(board, v.net, at))
            ):
                return False
        return True

    return fits


@dataclass
class Stand:
    """What stands in front of a side of the target: each circuit's pin and offset (`_fit`'s), and each plain line's
    net and way.
    """

    circuits: list[tuple[str, float, float]]
    lines: list[tuple[str, list[tuple[float, float]]]]
    first: list[str] = field(default_factory=list)  # the pins' nets, those whose ways run nearest to the pins first
    # the lines out of order: each one's net, and its way from the via at which it comes up
    ups: list[tuple[str, list[tuple[float, float]]]] = field(default_factory=list)


def _supply(board: Board) -> None:
    """The target's supply pins: each pin without a line on the top layer with a via under the chip, and in front of
    each supply pin its smallest capacitor, lengthwise in the pin's own lane, so that the lines beside run straight
    past it; its ground goes back to the ground pin beside, or down to the plane. A pin whose net is led out to its
    row (`_led_out`) has the capacitor in the lane of the ground pin beside, joined to its way. A chip with two rows of
    pads has its own way for both (`_fan`, `_close`).
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    size, drill = river.TRACKS["via_diameter"], river.TRACKS["via_drill"]
    lines = {target.nets[q] for q in _with_lines(board).values()}
    under = [(q, net) for q, net in target.nets.items() if net in UNDER or net not in lines or _apart(target, net)]
    apart = size + CLEARANCE
    if land(target.part.land).second:
        _fan(board, under)
        _close(board)
        return
    for q, net in sorted(under, key=lambda pin: pin[1] not in UNDER):  # the planes' first, each at its own depth
        pad = at.pad(target, q)
        s = _side(pad)
        # another pin's via goes as deep as VDD's, or where that comes too near a via round the corner, less or more
        depths = [UNDER[net]] if net in UNDER else [UNDER["VDD"], UNDER[GND], 2 * UNDER["VDD"] - UNDER[GND]]
        spots = [bus.ahead(pad, s, -deep) for deep in depths]
        others = [v.at for v in board.vias if v.net != net]
        spot = next(
            (
                spot
                for spot in spots
                if all(
                    math.dist(spot, o) >= apart and river.to_piece(o, pad, spot) >= apart / 2 + river.WIDTH
                    for o in others
                )
            ),
            spots[0],
        )
        board.vias.append(layouts.Via(net, spot, size, drill))
        board.tracks.append(layouts.Track(net, "F.Cu", pad, spot, river.WIDTH))
    led_out = _led_out(board)
    for q, item in _capacitors(board):
        ground, aside = _ground(board, q), q in led_out
        pad = at.pad(target, ground if aside and ground is not None else q)
        s = _side(pad)
        first, second = ("2", "1") if aside else ("1", "2")
        turn = min(TURNS, key=lambda k: bus.dot(turned(land(item.part.land).pads[first], k), s))
        court = land(item.part.land).court[2]
        edge = land(target.part.land).court[2] + court + ON
        while True:  # beside another supply pin's, it goes behind that one
            spot = bus.ahead(pad, s, edge - bus.dot(pad, s))
            box = Place(*spot, turn).box(item)
            if not any(overlap(box, board.places[r].box(board.items[r])) for r in board.places if r != "U_TARGET"):
                break
            edge += GRID
        board.put(item.ref, Place(*spot, turn))
        near, far = (board.places[item.ref].pad(item, k) for k in (first, second))
        tracks = [layouts.Track(item.nets[first], "F.Cu", pad, near, river.WIDTH)]
        if aside:
            own = at.pad(target, q)
            beside = bus.ahead(own, s, bus.dot(far, s) - bus.dot(own, s))
            ways = ((far, beside), (own, bus.ahead(beside, s, BEYOND)))
            tracks += [layouts.Track(target.nets[q], "F.Cu", a, b, river.WIDTH) for a, b in ways]
        elif ground is not None and edge < land(target.part.land).court[2] + 2 * court:
            back = at.pad(target, ground)
            beside = bus.ahead(back, s, bus.dot(far, s) - bus.dot(back, s))
            tracks += [layouts.Track(GND, "F.Cu", a, b, river.WIDTH) for a, b in ((far, beside), (beside, back))]
        else:
            hole = bus.ahead(far, s, BEYOND)
            board.vias.append(layouts.Via(GND, hole, size, drill))
            board.boxes[f"{item.ref} via"] = _box(
                layouts.Track(GND, "F.Cu", hole, hole, size + river.WIDTH + 2 * river.GRID)
            )
            tracks.append(layouts.Track(GND, "F.Cu", far, hole, river.WIDTH))
        for n, track in enumerate(tracks):
            board.tracks.append(track)
            board.boxes[f"{item.ref} {n}"] = _box(track)


def _fan(board: Board, pins: list[tuple[str, str]]) -> None:
    """The ways from the target's pins (each its number and its net) to their vias under it, for a chip with two rows
    of pads, whose pins lie too near each other for a via straight behind each: straight in past the inner row, there
    aside aslant (`SLOPE`) as little as leaves the vias of a side their room, and on to the vias, all at one depth; or,
    where a side has more than fit so, by turns at one of two depths, the ways to the deeper ones between the others.
    Two neighbours of one net round a corner share the second one's via: under the chip there is no room for both.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    shape = land(target.part.land)
    inner = max(max(abs(x), abs(y)) for x, y in shape.pads.values()) - shape.second
    tip = max(b[2] - b[0] for _, b in shape.copper) / 2  # from a pad's middle to its end
    size, drill = river.TRACKS["via_diameter"], river.TRACKS["via_drill"]
    alone, by_turns = (size + CLEARANCE + river.GRID) / 2, (size / 2 + river.POWER / 2 + CLEARANCE + river.GRID) / 2
    past = inner - tip - bus.LEAVE
    nets, pads = dict(pins), {q: at.pad(target, q) for q, _ in pins}
    shared = {q: n for q in nets if nets.get(n := str(int(q) + 1)) == nets[q] and _side(pads[q]) != _side(pads[n])}
    for q, other in shared.items():
        s, t = _side(pads[q]), _side(pads[other])
        meet = bus.ahead(pads[other], t, past - bus.dot(pads[other], t))
        turn = bus.ahead(
            pads[q], s, bus.dot(meet, s) + abs(bus.dot(meet, t) - bus.dot(pads[q], t)) - bus.dot(pads[q], s)
        )
        for a, b in ((pads[q], turn), (turn, meet)):
            board.tracks.append(layouts.Track(nets[q], "F.Cu", a, b, river.WIDTH))

    def ways(s: tuple[int, int], ends: list[float]) -> list[tuple[str, list[tuple[float, float]]]]:
        along = (-s[1], s[0])
        mine = [(pad, nets[q]) for q, pad in pads.items() if q not in shared and _side(pad) == s]
        mine.sort(key=lambda pin: bus.dot(pin[0], along))
        half = alone if len(mine) * alone <= inner - tip else by_turns
        things = [front.Thing(bus.dot(pad, along), -half, half, 1.0) for pad, _ in mine]
        aside = [x - t.pin for x, t in zip(front.spread(things, *ends), things, strict=True)]
        deep = min(inner - UNDER["VDD"], past - max(map(abs, aside), default=0.0) / SLOPE - alone)
        found = []
        for n, ((pad, net), by) in enumerate(zip(mine, aside, strict=True)):
            depth = deep - (2 * alone if half != alone and n % 2 else 0.0)
            turn = bus.ahead(pad, s, past - bus.dot(pad, s))
            level = bus.ahead(bus.ahead(turn, along, by), s, -abs(by) / SLOPE)
            found.append((net, river.corners([pad, turn, level, bus.ahead(level, s, depth - bus.dot(level, s))])))
        return found

    # round a corner the vias of two sides may come too near each other: then one side's stay further from it
    far = inner - tip - (size / 2 + CLEARANCE + ON - by_turns)  # a via stays clear of the next side's pads too
    ends = {s: [-far, far] for s in SIDES}
    for s, other in zip(SIDES, SIDES[1:] + SIDES[:1], strict=True):
        end = int(bus.dot(other, (-s[1], s[0])) > 0)  # which of its ends lies toward the next side
        while _too_near(ways(s, ends[s]), ways(other, ends[other]), size):
            ends[s][end] += river.GRID * (-1 if end else 1)
    for s in SIDES:
        for net, way in ways(s, ends[s]):
            board.vias.append(layouts.Via(net, way[-1], size, drill))
            board.tracks += [layouts.Track(net, "F.Cu", a, b, river.WIDTH) for a, b in itertools.pairwise(way)]


def _too_near(
    some: list[tuple[str, list[tuple[float, float]]]], others: list[tuple[str, list[tuple[float, float]]]], size: float
) -> bool:
    """Whether a via of one side comes too near a via or a way of the other, of another net."""
    least = size / 2 + CLEARANCE + river.POWER / 2 + ON
    return any(
        net != name
        and (
            math.dist(a[-1], b[-1]) < size + CLEARANCE + ON
            or any(river.to_piece(a[-1], *piece) < least for piece in itertools.pairwise(b))
            or any(river.to_piece(b[-1], *piece) < least for piece in itertools.pairwise(a))
        )
        for (net, a), (name, b) in itertools.product(some, others)
    )


def _apart(target: Item, net: str) -> bool:
    """Whether a net has pins of the target that lie apart: a rail, whose pins join under the target."""
    pads = sorted(int(q) for q, n in target.nets.items() if n == net)
    return bool(pads) and pads[-1] - pads[0] >= len(pads)


def _close(board: Board) -> None:
    """The supply pins' smallest capacitors of a chip whose pins lie so close that a capacitor takes the room of three
    lanes: each in front of the middle between its pin and one beside that has no line, the ground pin if it can be,
    so that the lines on both sides run straight past it. A pin that has no such place has its capacitor behind the
    others: beside its own way, if that is free between them; behind the one that stands in it, beside the pin's way if
    its net is led out (`_led_out`), and else joined through a via of its own.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    led_out, lines = _led_out(board), set(_in_rows(board).values())
    first, second = (at.pad(target, q) for q in ("1", "2"))
    pitch = min(abs(first[0] - second[0]), abs(first[1] - second[1]))  # along the side: the two lie in both rows
    aside = 1.5 * pitch  # from a capacitor's middle to the lines beside it
    stood: dict[tuple[int, int], list[float]] = {s: [] for s in SIDES}  # those in the first row, along each side
    later = []

    def middles(q: str) -> list[float]:
        # between the pin and one beside it that has no line, the ground pin first
        pad = at.pad(target, q)
        s = _side(pad)
        beside = {k: str(int(q) + k) for k in (1, -1)}
        ways = [k for k, n in beside.items() if n not in lines or n not in target.nets or _side(at.pad(target, n)) != s]
        ways.sort(key=lambda k: target.nets.get(beside[k]) != GND)
        x = bus.dot(pad, (s[1], -s[0]))  # the way the pads' numbers rise
        return [] if q in led_out else [x + k * pitch / 2 for k in ways]

    for q, item in sorted(_capacitors(board), key=lambda c: c[0] in led_out):  # a stable order: the pins' own
        pad = at.pad(target, q)
        s = _side(pad)
        along = (s[1], -s[0])
        middle = next((m for m in middles(q) if all(abs(m - o) > 2 * aside - ON for o in stood[s])), None)
        if middle is None:
            later.append((q, item))
            continue
        stood[s].append(middle)
        _capacitor(board, item, (s, along), middle, [pad])
    for q, item in later:
        pad = at.pad(target, q)
        s = _side(pad)
        along = (s[1], -s[0])
        x = bus.dot(pad, along)
        before = min(stood[s], key=lambda o: abs(o - x), default=None)
        if before is None or (abs(before - x) > aside - ON and q not in led_out):
            _capacitor(board, item, (s, along), next(iter(middles(q)), x), [pad])
        elif q in led_out:
            _capacitor(board, item, (s, along), before, [pad, None])
        else:
            _capacitor(board, item, (s, along), before, [])


def _capacitor(
    board: Board,
    item: Item,
    way: tuple[tuple[int, int], tuple[int, int]],
    x: float,
    pin: list[tuple[float, float] | None],
) -> None:
    """A supply pin's capacitor in front of a side (`way`: outwards, and along it), lengthwise, at a place along it and
    behind whatever stands there, its ground down to the plane behind it. Its pin joins it straight; where the
    pin's own way runs past it (`pin` with a second place), by a track aside from there; and with no pin, by a via.
    """
    s, along = way
    size, drill = river.TRACKS["via_diameter"], river.TRACKS["via_drill"]
    shape = land(item.part.land)
    turn = min(TURNS, key=lambda k: bus.dot(turned(shape.pads["1"], k), s))
    edge = land(board.items["U_TARGET"].part.land).court[2] + shape.court[2] + ON + (0.0 if pin else BEYOND)
    while True:
        spot = bus.ahead(bus.ahead((0.0, 0.0), along, x), s, edge)
        box = Place(*spot, turn).box(item, ON)
        near, far = (Place(*spot, turn).pad(item, k) for k in ("1", "2"))
        holes = [(GND, bus.ahead(far, s, BEYOND))] + ([] if pin else [(item.nets["1"], bus.ahead(near, s, -BEYOND))])
        boxes = [box, *(_box(layouts.Track(n, "F.Cu", h, h, size + river.WIDTH + 2 * river.GRID)) for n, h in holes)]
        others = [board.places[r].box(board.items[r]) for r in board.places if r != "U_TARGET"]
        others += [b for n, b in board.boxes.items() if n.startswith("C_TARGET")]
        if not any(overlap(b, o) for b in boxes for o in others):
            break
        edge += GRID
    board.put(item.ref, Place(*spot, turn))
    tracks = [layouts.Track(GND, "F.Cu", far, holes[0][1], river.WIDTH)]
    if not pin:
        tracks.append(layouts.Track(item.nets["1"], "F.Cu", holes[1][1], near, river.WIDTH))
    elif pin[0] is not None:
        level = bus.ahead(pin[0], s, bus.dot(near, s) - bus.dot(pin[0], s))
        ends = [pin[0], level, near] if len(pin) > 1 else [pin[0], bus.ahead(near, along, bus.dot(pin[0], along) - x)]
        tracks += [layouts.Track(item.nets["1"], "F.Cu", a, b, river.WIDTH) for a, b in itertools.pairwise(ends)]
    for n, (net, hole) in enumerate(holes):
        board.vias.append(layouts.Via(net, hole, size, drill))
        board.boxes[f"{item.ref} via{n or ''}"] = boxes[1 + n]
    for n, track in enumerate(tracks):
        board.tracks.append(track)
        board.boxes[f"{item.ref} {n}"] = _box(track)


def _ground(board: Board, q: str) -> str | None:
    """The ground pin beside a target pin, on its side."""
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    around = [k for k in (str(int(q) - 1), str(int(q) + 1)) if target.nets.get(k) == GND]
    return next((k for k in around if _side(at.pad(target, k)) == _side(at.pad(target, q))), None)


def _capacitors(board: Board) -> list[tuple[str, Item]]:
    """Each supply pin of the target with the smallest capacitor of its rail that no other pin has, unless a layout
    serves it, or its net is led out of it and no ground pin lies beside (a chip with two rows of pads needs none:
    `_close`).
    """
    target = board.items["U_TARGET"]
    free = [i for i in board.circuit.items if i.block == "target" and i.ref.startswith("C_TARGET") and not i.layout]
    value = {part: number(v) for v, part in p.CAPACITORS.items()}
    free.sort(key=lambda i: value[i.part])
    served = _served(board)
    found: list[tuple[str, Item]] = []
    led_out, second = _led_out(board), land(target.part.land).second
    for q, net in sorted(target.nets.items(), key=lambda n: int(n[0])):
        name = next(n for n, pads in target.part.pins.items() if q in pads)
        ours = [i for i in free if i.nets["1"] == net and i.at in ("", f"U_TARGET.{name}")]
        # a pin whose net is led out has it in the lane of the ground pin beside
        lane = q not in led_out or second or _ground(board, q) is not None
        if ours and not served[q] and lane:
            free.remove(ours[0])
            found.append((q, ours[0]))
    return found


@dataclass
class Front:
    """What stands in front of a side of the target, in the order of its pins: the pins, each one's circuit or plain
    line, how far out that reaches, its nearest and its furthest, the places of the pins that are joined to it, and
    its rank (`_ranks`).
    """

    pins: list[str]
    things: list[front.Thing]
    depths: list[tuple[float, float]]
    own: list[list[float]]
    ranks: list[int]


def _things(board: Board, side: tuple[int, int]) -> Front:
    """What stands in front of a side."""
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    along, groups = (side[1], -side[0]), _groups(board)

    def place(pad: str) -> float:
        x, y = at.pad(target, pad)
        return x * along[0] + y * along[1]

    pads = _in_rows(board)
    circuits = {i.at for i in board.items.values() if i.layout}
    # a pin that a circuit of this side takes in (a crystal's second pin) is no plain line beside it
    inputs = {
        net
        for n, named in groups.items()
        if _side(at.pad(target, _pad_at(board, n))) == side
        for net in _own_nets(board, named)
    }
    mine = [
        n
        for n, q in pads.items()
        if _side(at.pad(target, q)) == side and (n in groups or (n not in circuits and target.nets[q] not in inputs))
    ]
    mine.sort(key=lambda n: place(pads[n]))
    lanes = _lanes(board, side)
    things, depths, own = [], [], []
    for n in mine:
        pin, low, high, near, far, weight = place(pads[n]), -river.PITCH / 2, river.PITCH / 2, 0.0, 0.0, 1.0
        nets = {target.nets[pads[n]]}
        # a plain line stays between the capacitors beside its pin
        between = (
            max((b for _, b in lanes if b <= pin), default=-math.inf),
            min((a for a, _ in lanes if a >= pin), default=math.inf),
        )
        if n in groups:
            low, high, near, far = _extent(board, n, groups[n], side)
            nets = _own_nets(board, groups[n]) - (
                {target.nets[pads[n]]} if _apart(target, target.nets[pads[n]]) else set()
            )
            weight = CLOSE if any(_near(i) for items in groups[n].values() for i in items.values()) else 1.0
            between = -math.inf, math.inf
        things.append(front.Thing(pin, low, high, weight, *between))
        depths.append((near, far))
        own.append(
            sorted(
                place(q)
                for q, net in target.nets.items()
                if (net in nets or (q == pads[n] and net not in UNDER)) and _side(at.pad(target, q)) == side
            )
        )
    ups = coming_up(board)
    x0, y0, x1, y1 = board.boxes["U_TARGET"]
    length = (x1 - x0) * abs(along[0]) + (y1 - y0) * abs(along[1])
    full = sum(t.high - t.low for t in things) > length  # side by side they'd be wider than the side
    alone = [full and n in groups and set(groups[n]) == {"digital"} and n not in ups for n in mine]
    plain = [n not in groups for n in mine]
    ranks = _ranks(alone)
    board.close |= {i.ref for n, one in zip(mine, alone, strict=True) if one for i in groups[n]["digital"].values()}
    for k in (k for k, one in enumerate(alone) if one):  # to its neighbours it keeps only what their copper needs

        def half(other: int, court: float) -> float:
            if not 0 <= other < len(mine):
                return court
            return BESIDE / 2 if alone[other] else BESIDE - river.PITCH / 2 if plain[other] else court

        things[k] = replace(things[k], low=-half(k - 1, -things[k].low), high=half(k + 1, things[k].high))
    return Front(mine, things, depths, own, ranks)


def _ranks(alone: list[bool]) -> list[int]:
    """How far back each thing of a side stands, -1 for what is no single resistor: of those side by side every other
    one stands behind the two beside it, so that the lines of each pass between those of the other rank.
    """
    ranks: list[int] = []
    for one in alone:
        ranks.append(int(bool(ranks) and ranks[-1] == 0) if one else -1)
    return ranks


def _behind(begin: list[float], ranks: list[int]) -> None:
    """Moves the second rank out behind the first."""
    for k in (k for k, rank in enumerate(ranks) if rank > 0):
        begin[k] = max([begin[k], *(begin[j] + RANK for j in (k - 1, k + 1) if j < len(ranks) and ranks[j] == 0)])


def _lanes(board: Board, side: tuple[int, int]) -> list[tuple[float, float]]:
    """Where the supply pins' capacitors stand in front of a side of the target, from where to where along it: each
    capacitor, and its tracks and vias, with the room a line's middle keeps from them.
    """
    along = (side[1], -side[0])
    caps = {
        ref: at
        for ref, at in board.places.items()
        if board.items[ref].block == "target" and ref != "U_TARGET" and _side((at.x, at.y)) == side
    }
    keep = 0.0 if land(board.items["U_TARGET"].part.land).second else COURT  # there the lines beside are counted on
    lanes = [bus.reach(at.box(board.items[ref], keep), side, along)[1:] for ref, at in caps.items()]
    for name, box in board.boxes.items():
        if name.startswith("C_TARGET") and name not in caps and _side((box[0], box[1])) == side:
            _, low, high = bus.reach(box, side, along)
            lanes.append((low - PAST, high + PAST))
    return lanes


def _own_nets(board: Board, named: dict[str, dict[str, Item]]) -> set[str]:
    """The nets of a pin's circuit that run only between the target, the circuit, and the testers."""
    parts = {i.ref for items in named.values() for i in items.values()}
    return {net for r in parts for net in board.items[r].nets.values() if _ours(board, net, parts)}


def _pad_at(board: Board, at: str) -> str:
    """The pad of the target a circuit stands in front of: of a rail with several, the one the pin assignment gives its
    switch, or else the first that no line's circuit serves (`_served`).
    """
    target, name = board.items["U_TARGET"], at.split(".")[1]
    pads = target.part.pins.get(name, ())
    if name in assignment().stands or len(pads) <= 1:
        return _first(target, name)
    served = _served(board)
    return next((q for q in pads if not served[q]), pads[0])


def _first(target: Item, name: str) -> str:
    """The pad of a target pin that is in the pin assignment."""
    return str(assignment().stands.get(name, target.part.pins.get(name, ("",))[0]))


def _ends(board: Board, fronts: dict[tuple[int, int], Front]) -> dict[tuple[int, int], tuple[float, float]]:
    """How far along each side its things may lie. At a corner only one of the two sides goes past the room round the
    target: what stands in front of it lies further out than the other side reaches. The corners go to the sides that
    need them more: so that every side's things fit, and all together lie as little off their pins as they can
    (`front.spread`'s measure). A corner that the one side is given and does not use, the other may use.

    Raises:
        ValueError: whichever sides go past the corners, a side's things don't fit.

    """
    room = {s: _edge(board, s) for s in SIDES}

    def off(side: tuple[int, int], low: float, high: float) -> tuple[float, float, float]:
        """How far off their pins a side's things lie between two ends, and from where to where they reach."""
        things = fronts[side].things
        try:
            places = front.spread(things, low, high)
        except ValueError:
            return math.inf, 0.0, 0.0
        cost = sum(t.weight * (x - t.pin) ** 2 for t, x in zip(things, places, strict=True))
        reach = [(x + t.low, x + t.high) for t, x in zip(things, places, strict=True)] or [(0.0, 0.0)]
        return cost, min(a for a, _ in reach), max(b for _, b in reach)

    found: tuple[float, dict[tuple[int, int], tuple[float, float]]] | None = None
    # each side's far end meets the near end of the side before it in `SIDES`. Who may go past that corner: this
    # side, the side before it, or both, if then only one of them does
    for past in itertools.product((HERE, BEFORE, BOTH), repeat=len(SIDES)):
        ends = {
            s: (-room[s] if past[(k + 1) % len(SIDES)] == HERE else -EDGE, room[s] if past[k] == BEFORE else EDGE)
            for k, s in enumerate(SIDES)
        }
        lie = {s: off(s, *ends[s]) for s in SIDES}
        twice = any(
            lie[s][2] > room[s] + front.EXACT and lie[SIDES[k - 1]][1] < -room[SIDES[k - 1]] - front.EXACT
            for k, s in enumerate(SIDES)
        )
        cost = sum(c for c, _, _ in lie.values())
        if not twice and cost < (found[0] if found else math.inf):
            found = cost, ends
    if found is None:
        full = max(SIDES, key=lambda s: sum(t.high - t.low for t in fronts[s].things) - 2 * room[s])
        front.spread(fronts[full].things, -room[full], room[full])  # says how much too much
        msg = "the sides' things fit nowhere round the target"
        raise ValueError(msg)
    return found[1]


def _corners(
    board: Board, fronts: dict[tuple[int, int], Front], ends: dict[tuple[int, int], tuple[float, float]]
) -> dict[tuple[int, int], tuple[float, float]]:
    """How far out a side's ways run at least that go into the corner at its near end, and at its far one: where the
    ways of both sides come into a corner, those of the side that reaches further run round all that the other has
    there. 0: the other side stays out of that corner, or runs round this one's.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    line = max(max(map(abs, at.pad(target, q))) for q in target.nets)  # the outermost pads
    near = line + TIP + LEAVE_PIN - river.PITCH / 2  # where the other side's ways begin to run
    reach = {}
    for s, f in fronts.items():
        places = front.spread(f.things, *ends[s])
        spans = [(x + t.low, x + t.high) for t, x in zip(f.things, places, strict=True)] or [(0.0, 0.0)]
        reach[s] = -min(a for a, _ in spans), max(b for _, b in spans)
    found = dict.fromkeys(SIDES, (0.0, 0.0))
    for k, s in enumerate(SIDES):
        before = SIDES[k - 1]  # its near end meets this side's far one
        mine, other = reach[s][1], reach[before][0]
        if min(mine, other) > near:
            if mine > other:
                found[s] = found[s][0], other
            else:
                found[before] = mine, found[before][1]
    return found


def _seen_from(box: Box, side: tuple[int, int], along: tuple[int, int]) -> Box:
    """A box as it lies in front of a side: from where to where along it (the first and the third), and how far out."""
    a, b = ((x * along[0] + y * along[1], x * side[0] + y * side[1]) for x, y in (box[:2], box[2:]))
    return min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])


def _come_up(board: Board, stands: list[Stand]) -> None:
    """Where the lines out of order come up in front of the sides, once these are worked out: each as near to its place
    in the bus and to the target as it finds a place from which it runs to its tester past all that stands there, with
    the room on both sides for the lines that lie between (`room.come_up`): in a gap of the row, or behind it. The
    lines of a side find their places one after the other, in the order that brings them all nearest.
    """
    target = board.places["U_TARGET"].box(board.items["U_TARGET"])
    ring, coming = _circle(board, _buses(board)), coming_up(board)
    number = {net: n for n, net in enumerate(ring)}
    stood = _stood(board, stands, ring)
    begun = {net: at for net, at in _begun(board, stands, ring).items() if net not in coming}
    buses = _buses(board)
    to = {net: (board.places[b.tester].x, board.places[b.tester].y) for b in buses for net in b.nets}
    for ref in _testers(board):  # where each line leaves its tester
        to |= {net: way[-1] for net, way in _fans(board, ref, [b for b in buses if b.tester == ref], begun).items()}
    caps = [place.box(board.items[ref], ROUND / 2) for ref, place in board.places.items() if ref.startswith("C_TARGET")]
    caps += [box for name, box in board.boxes.items() if name.startswith("C_TARGET") and name not in board.places]

    def off(n: int, own: int) -> int:
        """A line's place counted from another's."""
        return (n - own + len(ring) // 2) % len(ring) - len(ring) // 2

    for side, stand in zip(SIDES, stands, strict=True):
        along = (-side[1], side[0])  # the way the lines' numbers rise
        mine = sorted((n for n in coming if coming[n].side == side), key=number.__getitem__)
        wish = {net: bus.dot(coming[net].at, along) for net in mine}

        def seen_at(q: tuple[float, float], side: tuple[int, int] = side) -> tuple[float, float]:
            return bus.dot(q, (-side[1], side[0])), bus.dot(q, side)

        least = bus.reach(target, side, along)[0] + river.VIA_SIZE / 2
        there = [(_seen_from(box, side, along), first, last) for box, first, last in stood]
        clear = [(_seen_from(box, side, along), 0, 0) for box in caps]
        found: list[tuple[float, dict[str, list[tuple[float, float]]]]] = []
        middle = sorted(mine, key=lambda n: abs(mine.index(n) - len(mine) / 2))
        for order in (mine, mine[::-1], middle, middle[::-1]):
            ways: dict[str, list[tuple[float, float]]] = {}
            things, far = list(there), 0.0
            for net in order:
                own = number[net]
                seen = [(box, off(first, own), off(last, own)) for box, first, last in things] + clear
                begins = begun | {n: w[0] for n, w in ways.items()}
                lines = [(seen_at(q), seen_at(to[n]), off(number[n], own)) for n, q in begins.items()]
                lines = [line for line in lines if line[0][1] > 0]  # those in front of this side
                more = (river.VIA_SIZE - river.WIDTH) / 2 + UPS_APART
                (x, out), missing = room.come_up(seen, lines, ((wish[net], least), seen_at(to[net])), more)
                foot = bus.ahead((0.0, 0.0), along, x)
                ways[net] = [bus.ahead(foot, side, out + more) for more in (0.0, LEAVE_PIN)]
                things += [(_seen_from(box, side, along), own, own) for box in _up(net, ways[net])]
                far += out + abs(x - wish[net]) + room.ASTRAY * missing
            found.append((far, ways))
        _, ways = min(found, key=lambda f: f[0])
        stand.ups = [(net, ways[net]) for net in mine]
        stood += [(box, number[net], number[net]) for net in mine for box in _up(net, ways[net])]


def _edge(board: Board, side: tuple[int, int]) -> float:
    """How far out the room round the target reaches on a side."""
    x0, y0, x1, y1 = board.boxes["U_TARGET"]
    return max(x0 * side[0], x1 * side[0]) + max(y0 * side[1], y1 * side[1])


def _stand(
    board: Board,
    side: tuple[int, int],
    f: Front,
    ends: tuple[float, float],
    corners: tuple[float, float],
) -> Stand:
    """Works out a side of the target: how far along each circuit and plain line lies (`front.spread`), how far
    out the ways come that pass between it and the pins (`front.deepest`), and so how far out it begins. `corners`:
    how far out its ways into the corners run at least (`_corners`).
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    mine, things, depths, own = f.pins, f.things, f.depths, f.own
    along, groups = (side[1], -side[0]), _groups(board)
    pads = {pin: _pad_at(board, pin) for pin in mine}

    def place(pad: str) -> float:
        return bus.dot(at.pad(target, pad), along)

    edge = _edge(board, side)
    places = front.spread(things, *ends)
    # each pin's way to its place; a circuit's pins go there together
    runs = [(q, q + x - t.pin, k) for k, (t, x) in enumerate(zip(things, places, strict=True)) for q in own[k]]
    # the supply pins' capacitors, whose lanes lie right at the pins: how far out each reaches, from where to where
    caps = {
        ref: place_
        for ref, place_ in board.places.items()
        if board.items[ref].block == "target" and ref != "U_TARGET" and _side((place_.x, place_.y)) == side
    }
    row = {ref: bus.reach(place_.box(board.items[ref], ROUND / 2), side, along) for ref, place_ in caps.items()}
    row |= {  # their tracks and vias, each with the room a way's middle keeps from it
        n: bus.reach((b[0] - PAST, b[1] - PAST, b[2] + PAST, b[3] + PAST), side, along)
        for n, b in board.boxes.items()
        if n.startswith("C_TARGET") and n not in row and _side((b[0], b[1])) == side
    }
    # a way goes out past those that lie on its own way: as wide as the capacitor itself, as far out as its room
    lanes = [(row[ref][0], *bus.reach(place_.box(board.items[ref]), side, along)[1:]) for ref, place_ in caps.items()]
    lanes += [reach for n, reach in row.items() if n not in caps]
    line = max((bus.dot(at.pad(target, q), side) for q in pads.values()), default=0.0)  # the side's pads
    floors = [
        max([LEAVE_PIN, *(out - line - TIP for out, low, high in lanes if low < max(a, b) and high > min(a, b))])
        for a, b, _ in runs
    ]
    # a way that runs past the corner goes out past the room there first: the side round it stands up to that
    floors = [
        max(floor, edge - line - TIP + river.PITCH / 2) if abs(b) > edge else floor
        for floor, (_, b, _) in zip(floors, runs, strict=True)
    ]
    near = line + TIP + LEAVE_PIN - river.PITCH
    floors = [
        max(floor, corners[b > 0] - line - TIP + river.PITCH / 2) if abs(b) > near else floor
        for floor, (_, b, _) in zip(floors, runs, strict=True)
    ]
    leaves, climbs = front.climb([(a, b) for a, b, _ in runs], floors, river.PITCH)
    begin = []
    for k, (thing, x) in enumerate(zip(things, places, strict=True)):
        under = [  # how far out the ways come that pass under it, its own pins' among them
            leave + (up if j == k else front.deepest((a, b), up, x + thing.low, x + thing.high))
            for (a, b, j), leave, up in zip(runs, leaves, climbs, strict=True)
            if abs(a - b) > ON and (j == k or front.deepest((a, b), up, x + thing.low, x + thing.high) >= 0)
        ]
        past = max((out for out, low, high in row.values() if low < x + thing.high and high > x + thing.low), default=0)
        free = max(edge - line - TIP, past - line - TIP, max(under) + river.PITCH if under else 0)
        begin.append(max(ESCAPE, free + ON - depths[k][0]))
    _behind(begin, f.ranks)
    end = [b + depth[1] if n in groups else 0.0 for b, depth, n in zip(begin, depths, mine, strict=True)]
    # a plain line runs out as far as the circuits between it and the corner it turns to, and as the circuit right
    # beside it on its other side: that one's lines to the tester come out beside it, and it lies after them
    testers = {str(q): ref for q, _, ref in _sequence(board)}
    turns = [_turn(board, testers.get(pads[n], ""), side) for n in mine]
    deep = [max(end[max(k - 1, 0) :] if turns[k] > 0 else end[: k + 2]) for k in range(len(mine))]
    stand = Stand([], [])
    for k, n in enumerate(mine):
        if n in groups:
            inner = line - bus.dot(at.pad(target, pads[n]), side)  # a pad of the inner row lies that much further in
            stand.circuits.append((n, inner + begin[k], places[k] - things[k].pin))
            continue
        leave, up = next((o, c) for o, c, (_, _, j) in zip(leaves, climbs, runs, strict=True) if j == k)
        a, by = at.pad(target, pads[n]), places[k] - things[k].pin
        out = line - bus.dot(a, side) + TIP + leave
        steps = [(0.0, 0.0), (0.0, out), (math.copysign(up, by), out + up), (by, out + up)]
        steps.append((by, max(out + up + LEAVE_PIN, out - leave + deep[k])))
        way = [(a[0] + along[0] * s + side[0] * d, a[1] + along[1] * s + side[1] * d) for s, d in steps]
        if deep[k] or abs(by) > ON:
            stand.lines.append((target.nets[pads[n]], river.corners(way)))
    names = {place(q): net for q, net in target.nets.items() if _side(at.pad(target, q)) == side}
    # a circuit's pins run to in front of it in the same order
    for (a, b, k), leave, up in zip(runs, leaves, climbs, strict=True):
        if mine[k] in groups and abs(a - b) > SHIFTED:
            out = line + TIP + leave
            steps = [(a, line), (a, out), (a + math.copysign(up, b - a), out + up), (b, out + up)]
            way = [(along[0] * s + side[0] * d, along[1] * s + side[1] * d) for s, d in steps]
            stand.lines.append((names[a], [p for p, q in itertools.pairwise(way) if p != q] + way[-1:]))
    # those furthest along the way they shift are joined first: the others come beside them
    stand.first = [names[a] for a, b, _ in sorted(runs, key=lambda r: -r[0] if r[1] > r[0] else r[0])]
    return stand


def _turn(board: Board, tester: str, side: tuple[int, int]) -> float:
    """Which way a line turns from a side of the target to its tester: 1 along the side as `_stand` counts, or -1; 0:
    it has none.
    """
    if not tester:
        return 0.0
    at = board.places[tester]
    return 1.0 if at.x * side[1] - at.y * side[0] > 0 else -1.0


def _extent(
    board: Board, at: str, named: dict[str, dict[str, Item]], side: tuple[int, int]
) -> tuple[float, float, float, float]:
    """How far a pin's circuit reaches along the side, to both sides of the pin, and out from the pin's tip, its
    nearest and its furthest, when it lies at offset 0.
    """
    spots, tracks, vias = _drawn(board, at, named, (0.0, 0.0))
    boxes = [spot.box(board.items[ref], ROUND / 2) for ref, spot in spots.items()]
    boxes += [_box(t) for t in tracks] + [_hole(v) for v in vias]
    x, y = board.places["U_TARGET"].pad(board.items["U_TARGET"], _pad_at(board, at))
    points = [(u - x, v - y) for b in boxes for u in b[::2] for v in b[1::2]]
    aside = [u * side[1] - v * side[0] for u, v in points]
    out = [u * side[0] + v * side[1] - TIP for u, v in points]
    return min(aside) - ROUNDED, max(aside) + ROUNDED, min(out), max(out)


def _join(board: Board, field: river.Field, stand: Stand) -> str:
    """Joins the pins of a side to what stands in front of it; what is wrong, or nothing."""
    for net, way in stand.lines:
        if not field.clear(way, net):
            return f"{net}: its way out is not free"
        _claim(board, _wide(board, field, river.draw(field, net, way)))
    parts = {at: {r for r, i in board.items.items() if i.at == at and i.layout} for at, _, _ in stand.circuits}
    nets = {n for refs in parts.values() for r in refs for n in board.items[r].nets.values() if _ours(board, n, refs)}
    # a pin's own net that has other pins and parts too (a rail): only this pin into its circuit
    target = board.items["U_TARGET"]
    rails = {target.nets[_pad_at(board, at)]: at for at in parts}
    rails = {net: at for net, at in rails.items() if net not in nets and net not in UNDER}
    joined = nets | rails.keys()
    for net in [*(n for n in stand.first if n in joined), *sorted(joined - set(stand.first))]:
        if not _inputs(board, field, net, rails.get(net, "")):
            return f"{net}: no way into its circuit"
    return ""


def _in_order(board: Board, ref: str, buses: list[bus.Bus], ups: dict[str, tuple[float, float]]) -> list[room.Line]:
    """A tester's lines in the order of its pins (`_run`), each with its two ends."""
    ends = {
        net: room.Line(net, tip, b.step, begin, river.STEPS.index(s))
        for b in buses
        for net, tip, begin, s in zip(b.nets, b.lanes, *_starts(board, b, ups), strict=True)
    }
    return [ends[net] for net in _run(board, ref, buses)]


def _beside(lines: dict[str, list[room.Line]], ring: list[str], ref: str, later: set[str]) -> room.Beside:
    """The lines of the tester whose lines begin at the target next before a tester's first line, and of the one
    next after its last (`ring`: all lines round the target), each from the nearest: of the testers laid `later`
    only, whose lines still have to pass. And how many lines still to come lie before each line that is laid already.
    """
    whose = {line.net: (r, line) for r, found in lines.items() for line in found}
    first, last = ring.index(lines[ref][0].net), ring.index(lines[ref][-1].net)
    step = 1 if ring[(first + 1) % len(ring)] in [line.net for line in lines[ref][1:2]] else -1

    def walk(n: int, step: int) -> list[room.Line]:
        n = (n + step) % len(ring)
        tester = whose[ring[n]][0]
        found = []
        while tester in later and whose[ring[n]][0] == tester:
            found.append(whose[ring[n]][1])
            n = (n + step) % len(ring)
        return found

    count = len(lines[ref])
    others = [ring[(last + step * k) % len(ring)] for k in range(1, len(ring) - count + 1)]  # from its last line on
    laid = {}
    for k, net in enumerate(others):
        if whose[net][0] not in later:
            after = 2 * k < len(others)
            between = sum(whose[n][0] in later for n in (others[:k] if after else others[k + 1 :]))
            laid[net] = count + between if after else between + (between > 0)
    return room.Beside(walk(first, -step), walk(last, step), laid)


def _lay(
    board: Board,
    field: river.Field,
    ref: str,
    lines: tuple[list[room.Line], room.Beside],
    ups: dict[str, tuple[float, float]],
) -> str:
    """Lays a tester's lines, one by one in the order of its pins: each the shortest way from where it leaves the
    tester to its pin at the target, with the room the lines after it need (`room.Room`: its own tester's, and those
    `_beside` it), and only as far as where it meets the copper of its net that lies at the target already. What is
    wrong, or nothing.
    """
    at = board.places[ref]
    need = room.Room(field, lines[0], (at.x, at.y, at.turn), lines[1])
    fans = set(board.fans)
    for k, line in enumerate(lines[0]):
        field.shut = need.kept(k)
        lying = [t for t in board.tracks if t.net == line.net and t not in fans]
        # to where its copper begins, if a track ends there: its net may lie round its circuit, as far as behind the
        # beginnings of the lines after it, and a line that went for its pin that way would shut those in
        ends = [t for t in lying if min(math.dist(line.begin, t.start), math.dist(line.begin, t.end)) < GRID]
        if line.net in ups:  # to its via, whatever of it lies on the way
            ends = lying = []
        end = line.begin if ends or line.net in ups else _root(board, line.net)
        tracks = river.join(field, line.net, (line.tip, river.STEPS[line.out]), end, ends or lying)
        if tracks is None:
            return f"{line.net}: no way from its tester to its pin"
        _claim(board, tracks)
    field.keep([])
    return ""


def _root(board: Board, net: str) -> tuple[float, float]:
    """Where a line's copper at the target begins: the pad of its net that lies nearest the target, the pin itself or
    the pin of the part its circuit ends it with.
    """
    side, piece = _target_side(board, net), _copper(board, net)[0]
    pads = [at for ref, at in piece if ref] or [at for _, at in piece]
    return min(pads, key=lambda q: q[0] * side[0] + q[1] * side[1])


def _starts(
    board: Board, b: bus.Bus, ups: dict[str, tuple[float, float]]
) -> tuple[list[tuple[float, float]], list[tuple[int, int]]]:
    """Where each line of a bus starts, the outermost point of its copper at the target or the via where it comes up,
    and which way is out there.
    """
    coming = coming_up(board)
    sides = [coming[n].side if n in ups else _target_side(board, n) for n in b.nets]
    return [
        ups[n] if n in ups else max((at for _, at in _copper(board, n)[0]), key=lambda q, s=s: bus.dot(q, s))
        for n, s in zip(b.nets, sides, strict=True)
    ], sides


def _claim(board: Board, tracks: list[layouts.Track]) -> None:
    """Puts tracks on the board, and the room they take, in short pieces, for the parts placed after them."""
    for t in tracks:
        board.tracks.append(t)
        for k, box in enumerate(_pieces(t)):
            board.boxes[f"{t.net} {t.start} {k}"] = box


def _pieces(t: layouts.Track) -> list[Box]:
    """The room a track takes, in short pieces: a long slanted one would take the whole rectangle round it."""
    straight = t.start[0] == t.end[0] or t.start[1] == t.end[1]
    pieces = 1 if straight else math.ceil(math.dist(t.start, t.end) / CLAIM) or 1
    way = t.end[0] - t.start[0], t.end[1] - t.start[1]
    ends = [bus.ahead(t.start, way, k / pieces) for k in range(pieces + 1)]
    return [_box(layouts.Track(t.net, t.layer, c, d, t.width)) for c, d in itertools.pairwise(ends)]


def _pin_of(board: Board, net: str) -> str:
    """The target pin a line belongs to, as the parts at it name it."""
    target = board.items["U_TARGET"]
    parts = [board.items[r] for r, _ in board.nets[net] if board.items[r].at.startswith("U_TARGET.")]
    if parts:
        return parts[0].at
    pad = next(q for q, n in target.nets.items() if n == net)
    return f"U_TARGET.{next(name for name, pads in target.part.pins.items() if pad in pads)}"


def _target_side(board: Board, net: str) -> tuple[int, int]:
    """The side of the target a line's pin is on."""
    return _side(board.places["U_TARGET"].pad(board.items["U_TARGET"], _pad_of(board, net)))


def _pad_of(board: Board, net: str) -> str:
    """The pad of a line's target pin."""
    return _pad_at(board, _pin_of(board, net))


def _pins_of_lines(board: Board) -> dict[str, tuple[int, int]]:
    """The lines' target pins in their order (`_sequence`), each with its pad and the next one's."""
    target = board.items["U_TARGET"]
    names = {pad: name for name, pads in target.part.pins.items() for pad in pads}
    return {f"U_TARGET.{names[str(q)]}": (q, later) for q, later, _ in _sequence(board)}


def _with_lines(board: Board) -> dict[str, str]:
    """The target pins whose lines begin in a row, each with its pad: those of the lines in their order, and those out
    of order that have a circuit, which stands in its row like every other.
    """
    pads = {pin: str(q) for pin, (q, _) in _pins_of_lines(board).items()}
    out = {f"U_TARGET.{name}" for name in assignment().out_of_order}
    target = board.items["U_TARGET"]
    ends = {i.at for i in board.circuit.items if i.layout and i.at in out}
    return pads | {at: _first(target, at.removeprefix("U_TARGET.")) for at in sorted(ends)}


def _in_rows(board: Board) -> dict[str, str]:
    """The target pins that stand in a row, each with its pad: those of the lines (`_with_lines`), and every other pin
    that has a circuit: a supply pin with a capacitor that its lane has no room for.
    """
    circuits = {i.at for i in board.circuit.items if i.layout and i.at.startswith("U_TARGET.")}
    return _with_lines(board) | {at: _pad_at(board, at) for at in sorted(circuits)}


def _led_out(board: Board) -> set[str]:
    """The target pads whose net is led out of them on the top layer, to what stands in their row: every pad in a row
    but those of a plane's net, which reaches its circuit through the plane.
    """
    target = board.items["U_TARGET"]
    return {q for q in _in_rows(board).values() if target.nets[q] not in UNDER}


def _buses(board: Board) -> list[bus.Bus]:
    """Each uninterrupted run of line pins on a side of a tester, whichever sides of the target its lines come from,
    in order or out of it, tester by tester, from its corner that faces the target outwards, so that each goes round
    those before it.
    """
    testers_ = {r for r, i in board.items.items() if i.part is p.TESTER}
    found = []
    for ref in sorted(testers_):
        item, at = board.items[ref], board.places[ref]
        shape = land(item.part.land)
        size = {q: (b[2] - b[0], b[3] - b[1]) for q, b in shape.copper}
        run: list[tuple[int, str]] = []
        count = len(shape.pads) - 1  # the last is the pad under the chip
        first = min(range(1, count + 1), key=lambda q, at=at, item=item: math.hypot(*at.pad(item, str(q))))
        for q in range(1, len(shape.pads) + 2):
            net = item.nets.get(str(q), GND)
            ends = {r for r, _ in board.nets[net]} if net not in (GND, *SUPPLIES) else set()
            line = any(r == "U_TARGET" or board.items[r].at.startswith("U_TARGET.") for r in ends)
            same = (
                run and q == run[-1][0] + 1 and _side(shape.pads[str(q - 1)]) == _side(shape.pads.get(str(q), (0, 0)))
            )
            if run and not (line and same):
                side = _side(shape.pads[str(run[0][0])])
                w, h = size[str(run[0][0])]
                pads = [at.pad(item, str(k)) for k, _ in run]
                steps = min(min((k - first) % count, (first - k) % count) for k, _ in run)
                out = turned(side, at.turn)
                across = bus.left(out)
                along = sorted(
                    (at.pad(item, str(k)) for k in range(1, count + 1) if _side(shape.pads[str(k)]) == side),
                    key=lambda q, across=across: bus.dot(q, across),
                )
                found.append(
                    (ref, steps, bus.Bus(ref, [n for _, n in run], pads, out, max(w, h) / 2, (along[0], along[-1])))
                )
                run = []
            if line:
                run.append((q, net))
    return [b for _, _, b in sorted(found, key=lambda f: f[:2])]


def _sequence(board: Board) -> list[tuple[int, int, str]]:
    """The target pins of the lines in the human's order: tester by tester, from where its band divides at a corner of
    the target (`_split`), the two pins there first, then outwards along the band, one from each side by turns; each
    with the pin next to it whose line comes later.
    """
    order = []
    for ref in _testers(board):
        lines = _stretch(board, ref)
        k = _split(board, lines)
        for n in range(len(lines)):
            sides = ((k - 1 - n, -1), (k + n, 1))
            order.extend((lines[m][0], lines[m][0] + step, ref) for m, step in sides if 0 <= m < len(lines))
    return order


def _field(board: Board) -> river.Field:
    """The field of everything on the board."""
    field = river.Field()
    for ref in board.places:
        river.add(field, board, ref)
    river.add_copper(field, board.tracks, board.vias)
    return field


def _wide(board: Board, field: river.Field, tracks: list[layouts.Track]) -> list[layouts.Track]:
    """A net's new tracks as wide as it asks (`below.widened`), into the field."""
    done = below.widened(board, tracks)
    river.add_copper(field, [t for t in done if t not in tracks], [])
    return done


def _ours(board: Board, net: str, parts: set[str]) -> bool:
    """Whether a net runs only between the target, a pin's circuit, and the testers: a line's own."""
    allowed = parts | {"U_TARGET"} | {r for r, i in board.items.items() if i.part is p.TESTER}
    return all(r in allowed for r, _ in board.nets[net])


def _inputs(board: Board, field: river.Field, net: str, at: str = "") -> bool:
    """Joins a net's copper at the target: the pin into its circuit, and the circuit's own pieces; of a net that has
    other pins and parts too, only the pin `at` and its circuit. Whether it could.
    """
    pad = board.places["U_TARGET"].pad(board.items["U_TARGET"], _pad_at(board, at)) if at else None
    mine = {r for r, i in board.items.items() if i.at == at and i.layout}

    def pieces() -> list[list[tuple[str, tuple[float, float]]]]:
        found = _copper(board, net)
        return [g for g in found if any(r in mine or q == pad for r, q in g)] if at else found

    while len(groups := pieces()) > 1:
        a, b = min(((a, b) for _, a in groups[0] for g in groups[1:] for _, b in g), key=lambda ab: math.dist(*ab))
        wide = board.width(net) > river.WIDTH
        tracks = river.lay(below.upper_layer(board, river.POWER) if wide else field, net, a, b)
        if tracks is None:
            return False
        tracks = river.onto(tracks, [t for t in board.tracks if t.net == net])
        _claim(board, _wide(board, field, tracks) if wide else tracks)
    return True


def _copper(board: Board, net: str) -> list[list[tuple[str, tuple[float, float]]]]:
    """A net's pieces of copper at the target as they are joined so far: each its points, a pad's middle (named by its
    part) or a track's end (named ""), the piece with the target's pad first.
    """
    pads = [(r, q) for r, q in board.nets[net] if r in board.places]
    pads = [(r, q) for r, q in pads if board.items[r].part is not p.TESTER]
    tracks = [t for t in board.tracks if t.net == net and t not in board.fans]
    pieces: list[tuple[set[tuple[str, tuple[float, float]]], list[layouts.Track]]] = [
        ({(r, board.places[r].pad(board.items[r], q))}, [t for t in tracks if _touches(board, r, q, t)])
        for r, q in pads
    ]
    pieces += [({("", t.start), ("", t.end)}, [t]) for t in tracks]
    done: list[tuple[set[tuple[str, tuple[float, float]]], list[layouts.Track]]] = []
    for piece in pieces:  # what shares a track, or whose tracks meet, is one
        points, own = set(piece[0]), list(piece[1])
        for other in [d for d in done if any(_meet(a, b) for a in own for b in d[1])]:
            done.remove(other)
            points |= other[0]
            own += other[1]
        done.append((points, own))
    return sorted((sorted(d[0]) for d in done), key=lambda g: not any(r == "U_TARGET" for r, _ in g))


def _touches(board: Board, ref: str, pad: str, track: layouts.Track) -> bool:
    """Whether a track ends on a pad."""
    at, boxes = board.places[ref], [b for q, b in land(board.items[ref].part.land).copper if q == pad]
    ends = [turned((x - at.x, y - at.y), -at.turn) for x, y in (track.start, track.end)]
    return any(b[0] - ON <= x <= b[2] + ON and b[1] - ON <= y <= b[3] + ON for b in boxes for x, y in ends)


def _meet(a: layouts.Track, b: layouts.Track) -> bool:
    """Whether one of two tracks ends on the other."""
    return (
        min(
            *(river.to_piece(e, b.start, b.end) for e in (a.start, a.end)),
            *(river.to_piece(e, a.start, a.end) for e in (b.start, b.end)),
        )
        < ON
    )


def _groups(board: Board) -> dict[str, dict[str, dict[str, Item]]]:
    """The layouts at the target's pins not placed yet: the pin, its layouts, each its parts by role."""
    groups: dict[str, dict[str, dict[str, Item]]] = {}
    for item in board.circuit.items:
        if item.layout and item.at.startswith("U_TARGET.") and item.ref not in board.places:
            name, role = item.layout.split(":")
            groups.setdefault(item.at, {}).setdefault(name, {})[role] = item
    return groups


def _check(named: dict[str, dict[str, Item]]) -> None:
    """That each part has the footprint its layout draws it with, and each of the layout's nets is one of the
    circuit's.

    Raises:
        ValueError: a part of another footprint, or a net of the layout on two of the circuit's.

    """
    seen: dict[str, str] = {}
    for name, items in named.items():
        for role, item in items.items():
            if layouts.layout(name).lands[role] != item.part.land.split(":")[1]:
                msg = f"{item.ref}: {item.part.land}, but {name} draws {layouts.layout(name).lands[role]}"
                raise ValueError(msg)
        for (r, q), net in layouts.layout(name).nets.items():
            real = items[r].nets.get(q) if r in items else None
            if real is not None and seen.setdefault(net, real) != real:
                msg = f"{name}: its net {net} is {seen[net]} and {real} in the circuit"
                raise ValueError(msg)


def _served(board: Board) -> Counter[str]:
    """The target pads that the target's capacitors in a line's layout already serve: of each supply net such a
    capacitor is on, the pad nearest the layout's pin, so that the net's other capacitors take its other pads.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    served: Counter[str] = Counter()
    lines = _with_lines(board)
    for item in board.circuit.items:
        if not (item.layout and item.at in lines and item.ref.startswith("C_TARGET")):
            continue
        own = lines[item.at]
        pin = at.pad(target, own)
        for net in set(item.nets.values()) - {GND, target.nets[own]}:  # a switch leaves its own pin its capacitor
            pads = [q for q, n in target.nets.items() if n == net]
            if len(pads) > 1:
                served[min(pads, key=lambda q: distance(at.pad(target, q), pin))] += 1
    return served


def _fit(board: Board, at: str, named: dict[str, dict[str, Item]], offsets: list[tuple[float, float]]) -> None:
    """A pin's layouts in front of it, turned to the pin's side, at the first offset where they fit: how far out from
    its tip, and how far aside along the side (counterclockwise round the target).

    Raises:
        ValueError: no room.

    """
    _check(named)
    for offset in offsets:
        spots, tracks, vias = _drawn(board, at, named, offset)
        if all(board.free(ref, spot) for ref, spot in spots.items()) and not any(
            board.boxes.over(box) for box in (*map(_box, tracks), *map(_hole, vias))
        ):
            break
    else:
        msg = f"{at}: no room for its layouts"
        raise ValueError(msg)
    for ref, spot in spots.items():
        board.put(ref, spot)
    for n, t in enumerate(tracks):
        board.tracks.append(t)
        board.boxes[f"{at} {n}"] = _box(t)
    for n, via in enumerate(vias):
        board.vias.append(via)
        board.boxes[f"{at} via {n}"] = _hole(via)


def _drawn(
    board: Board, at: str, named: dict[str, dict[str, Item]], offset: tuple[float, float]
) -> tuple[dict[str, Place], list[layouts.Track], list[layouts.Via]]:
    """A pin's layouts, drawn to fit together, as one in front of it at an offset (`_fit`): their parts' places, their
    tracks, and their vias.
    """
    chip = "U_TARGET"
    pad = board.places[chip].pad(board.items[chip], _pad_at(board, at))
    side = _side(pad)
    turn = layouts.turn_to(side)
    # a net's role is one across the pin's layouts: the series resistor's OUT is the line the pull-up's tracks pass
    nets = {
        role: items[r].nets[q]
        for name, items in named.items()
        for (r, q), role in layouts.layout(name).nets.items()
        if r in items and q in items[r].nets  # a part the circuit hasn't, or a pad it leaves open, has no net
    }
    # the offset counts from the part nearest the pin, wherever its layout draws it (outwards is up, -y)
    nearest = min(-y for name in named for (_, y), _ in layouts.layout(name).parts.values())
    out, aside = TIP + offset[0], offset[1]  # along is (side[1], -side[0]), counterclockwise
    spot = (pad[0] + side[0] * out + side[1] * aside, pad[1] + side[1] * out - side[0] * aside)
    back = turned((0.0, nearest - SNUG), turn)
    middle = (spot[0] + back[0], spot[1] + back[1])
    spots: dict[str, Place] = {}
    tracks: list[layouts.Track] = []
    vias: list[layouts.Via] = []
    for name, items in named.items():
        done = layouts.placed(name, middle, turn, {r: i.ref for r, i in items.items()}, nets)
        done = replace(done, tracks=below.widened(board, done.tracks))
        spots |= {ref: Place(x, y, q) for ref, ((x, y), q) in done.parts.items()}
        tracks += done.tracks
        vias += done.vias
    if at.removeprefix("U_TARGET.") in assignment().out_of_order:
        _ended(board, side, (spots, tracks, vias))
    return spots, tracks, vias


def _ended(
    board: Board, side: tuple[int, int], drawn: tuple[dict[str, Place], list[layouts.Track], list[layouts.Via]]
) -> None:
    """Ends each line of a circuit whose pin is out of order in a via, straight out from where its copper ends, as near
    as it has room beside the circuit's other copper: there it goes down (routing R-18).

    Raises:
        ValueError: it has no room within `DOWN` mm.

    """
    spots, tracks, vias = drawn
    coming = coming_up(board)
    pads = [
        (board.items[ref].nets[q], turned_box(box, spot))
        for ref, spot in spots.items()
        for q, box in land(board.items[ref].part.land).copper
        if q in board.items[ref].nets
    ]
    ends: dict[str, list[tuple[float, float]]] = defaultdict(list)
    for t in tracks:
        ends[t.net] += [t.start, t.end]
    for net, (x0, y0, x1, y1) in pads:
        ends[net].append(((x0 + x1) / 2, (y0 + y1) / 2))
    far = {net: max(ends[net], key=lambda q: bus.dot(q, side)) for net in ends if net in coming}
    keep = below.SIZE / 2 + river.CLEARANCE + ON
    for net, end in sorted(far.items(), key=lambda e: bus.dot(e[1], side)):
        for k in range(1, round(DOWN / below.STEP) + 1):
            spot = bus.ahead(end, side, k * below.STEP)
            clear = (
                all(math.dist(spot, v.at) >= keep + v.size / 2 for v in vias)
                and all(river.to_piece(spot, t.start, t.end) >= keep + t.width / 2 for t in tracks if t.net != net)
                and all(
                    math.hypot(max(b[0] - spot[0], spot[0] - b[2], 0), max(b[1] - spot[1], spot[1] - b[3], 0)) >= keep
                    for _, b in pads
                )
            )
            if clear:
                break
        else:
            msg = f"{net}: no room for the via behind its circuit"
            raise ValueError(msg)
        tracks.append(layouts.Track(net, "F.Cu", end, spot, river.WIDTH))
        vias.append(_via(net, spot))


def turned_box(box: Box, spot: Place) -> Box:
    """A pad's box as its part lies, turned by quarters."""
    corners = [turned(c, spot.turn) for c in (box[:2], box[2:])]
    (a, b), (c, d) = corners
    return spot.x + min(a, c), spot.y + min(b, d), spot.x + max(a, c), spot.y + max(b, d)


def _up(net: str, way: list[tuple[float, float]]) -> list[Box]:
    """The room a line out of order takes where it comes up: its via, and its way from there."""
    ways = itertools.pairwise(way)
    return [_hole(_via(net, way[0])), *(b for q in ways for b in _pieces(layouts.Track(net, "F.Cu", *q, river.WIDTH)))]


def _via(net: str, at: tuple[float, float]) -> layouts.Via:
    """A via at a place."""
    return layouts.Via(net, at, below.SIZE, below.DRILL)


def _hole(via: layouts.Via) -> Box:
    """The room a via takes."""
    return _box(layouts.Track(via.net, "F.Cu", via.at, via.at, via.size))


def _box(t: layouts.Track) -> Box:
    """The room a layout's track takes: its copper and the clearance on both sides."""
    half = t.width / 2 + CLEARANCE
    xs, ys = (t.start[0], t.end[0]), (t.start[1], t.end[1])
    return min(xs) - half, min(ys) - half, max(xs) + half, max(ys) + half


def _side(at: tuple[float, float]) -> tuple[int, int]:
    """Outwards from the target's middle, on the side a point lies."""
    return max(((1, 0), (-1, 0), (0, 1), (0, -1)), key=lambda u: at[0] * u[0] + at[1] * u[1])


def _near(item: Item) -> bool:
    """Whether a part works only close to its pins: a supply pin's capacitor, the regulator's coil, a crystal. The rest
    lies `OUTER` mm out, where the lines have spread.
    """
    return item.ref.startswith(("Y_", "L_")) or (item.ref.startswith("C_") and item.block == "target")


def _past_lines(board: Board, stands: list[Stand], ref: str) -> Callable[[list[Box]], bool]:
    """Whether a block may lie somewhere beside a tester that stands in its place: clear of what stands in the target's
    rows, and beside all of the tester's lines, each on its straight way to where it begins at the target, with the
    room for those that lie between (`room.lacking`).
    """
    standing, buses = _standing(board, stands), _buses(board)
    begun = _begun(board, stands, _circle(board, buses))
    mine = [b for b in buses if b.tester == ref]
    order, fans = _run(board, ref, mine), _fans(board, ref, mine, begun)
    ways = [(k, _points([*fans[net], begun[net]], CLOCK_STEP)) for k, net in enumerate(order) if net in fans]

    def free(boxes: list[Box]) -> bool:
        low, high = ([f(box[k] for box in boxes) for k in ks] for f, ks in ((min, (0, 1)), (max, (2, 3))))
        whole = (low[0], low[1], high[0], high[1])
        return not any(map(standing.over, boxes)) and any(  # before the tester's first line, or after its last
            not room.lacking(ways, [(whole, n, n)]) for n in (-1, len(order))
        )

    return free


def _clock_at(
    board: Board, free: Callable[[list[Box]], bool], at: Place, side: tuple[int, int], far: float
) -> Place | None:
    """Where the clock's oscillator lies with its block just inside the bus round the board at a side, clockwise of the
    master (which stands at `at`), as far that way as it finds room, `far` from behind the master at most, where it is
    `free` of the target's rows and the master's lines (`_past_lines`). None: it finds none.
    """
    along, corner = (abs(side[1]), abs(side[0])), float(side[0] - side[1])
    behind = bus.ahead((at.x, at.y), turned((0.0, -1.0), at.turn), CLOCK_BEHIND)
    start = Place(*behind, layouts.turn_to(side))  # its lines set out toward the edge, straight across the lanes
    done = _laid(board, CLOCK, start)[2]
    parts = {ref: Place(x, y, q) for ref, ((x, y), q) in done.parts.items()}
    tracks, holes = [_box(track) for track in done.tracks], [_hole(via) for via in done.vias]
    # its parts lie on the top layer, over no lane; its vias keep a track's distance from the innermost lane
    inside = [spot.box(board.items[ref]) for ref, spot in parts.items()] + [(*v.at, *v.at) for v in done.vias]
    reach = around.INNER - LANE_CLEAR
    # and its lines meet every lane before the lanes turn to cut the corner
    turns = around.CUT - around.INSIDE - around.PITCH

    def moved(boxes: list[Box], by: tuple[float, float]) -> list[Box]:
        return [(x0 + by[0], y0 + by[1], x1 + by[0], y1 + by[1]) for x0, y0, x1, y1 in boxes]

    def lies(by: tuple[float, float]) -> bool:
        spots = {ref: Place(spot.x + by[0], spot.y + by[1], spot.turn) for ref, spot in parts.items()}
        past = bus.dot((start.x + by[0] - at.x, start.y + by[1] - at.y), along) * corner
        copper = moved([*tracks, *holes], by)
        return (
            past > CLOCK_PAST  # clockwise of the master: its lines set out, and pass it on their way along the bus
            and all((bus.dot(e.at, along) + bus.dot(by, along)) * corner <= turns for e in done.exits)
            and all(board.free(ref, spot) for ref, spot in spots.items())
            and not any(map(board.boxes.over, copper))  # clear of the master's own block
            and free([*(spot.box(board.items[ref], ROUND / 2) for ref, spot in spots.items()), *copper])
        )

    steps = [k * CLOCK_STEP for k in range(-round(far / CLOCK_STEP), round(far / CLOCK_STEP) + 1)]
    # as far clockwise as it finds room (toward the bus there, out of the way of the master's own lines), and of those
    # places the nearest
    low = [max(-reach - box[k] for box in inside) for k in (0, 1)]
    high = [min(reach - box[k + 2] for box in inside) for k in (0, 1)]
    columns, rows_ = ([v for v in steps if low[k] <= v <= high[k]] for k in (0, 1))
    options = sorted(
        itertools.product(columns, rows_), key=lambda by: (-round(bus.dot(by, along) * corner, 4), math.hypot(*by))
    )
    return next((Place(start.x + x, start.y + y, start.turn) for x, y in options if lies((x, y))), None)


def beside_master(board: Board, front_of: list[Stand]) -> str:
    """What belongs to the master, each with its layout. The USB socket at the board's edge, its mouth outwards, a
    fixed way from the master along the edge, clockwise of it as seen from above (the bus round the board runs
    counterclockwise, away from it): at the edge the master's back looks at, or at the next nearest it where the
    corner's hole leaves the socket no room; and further along where the clock's block needs the room. That block
    lies at the edge the master's back looks at, or round the corner from there, clockwise of the master, as near the
    corner's hole as it finds room, turned so that its lines set out the way the bus runs. Returns what finds no room,
    or nothing.
    """
    master = next(r for r, i in board.items.items() if i.part is p.TESTER and i.block == "master")
    at = board.places[master]
    back = turned((0.0, -1.0), at.turn)

    # the edge the master's back looks at, or the next nearest it where the corner's hole leaves the socket no room
    def socket_at(side: tuple[int, int]) -> float:  # along that edge, clockwise of the master as seen from above
        return bus.dot((at.x, at.y), (abs(side[1]), abs(side[0]))) + (side[0] - side[1]) * USB_MASTER

    facing = sorted(SIDES, key=lambda u: -bus.dot(back, u))
    side = next((u for u in facing if abs(socket_at(u)) <= USB_CORNER), facing[0])
    along, stands, clockwise = (abs(side[1]), abs(side[0])), socket_at(side), side[0] - side[1]
    mouth = {(1, 0): 90, (-1, 0): 270, (0, 1): 0, (0, -1): 180}[side]
    # the clock's block: behind the master, just inside the bus round the board, which runs round it: at the side it
    # faces whose corner lies clockwise, or where the corner leaves no room there, round it
    faced = sorted((u for u in SIDES if bus.dot(back, u) > ROUNDED), key=lambda u: -bus.dot(back, (-u[1], u[0])))
    free = _past_lines(board, front_of, master)
    # the socket makes way for it, along the edge
    for aside in range(0, math.floor(USB_CORNER - stands * clockwise) + 1, USB_ASIDE):
        spot = bus.ahead(bus.ahead((0.0, 0.0), side, EDGE - USB_EDGE), along, stands + aside * clockwise)
        socket = Place(*spot, mouth)
        room_ = _room(board, USB, socket)

        def clear(boxes: list[Box], room_: list[Box] = room_) -> bool:  # between the master and the socket
            ends = [_seen_from(box, side, (along[0] * clockwise, along[1] * clockwise)) for box in (*boxes, *room_)]
            return max(e[2] for e in ends[: len(boxes)]) < min(e[0] for e in ends[len(boxes) :]) and free(boxes)

        found = (_clock_at(board, clear, at, u, far) for far in CLOCK_FAR for u in faced)
        block = next(filter(None, found), None)
        if block is not None:
            break
    else:
        return "the clock's block finds no room beside the master"
    board.put(USB, socket)
    _own_layout(board, USB)
    board.put(CLOCK, block)
    _own_layout(board, CLOCK)
    board.outside = {USB}
    return ""


def place(circuit: Circuit) -> Board:
    """The whole placement: the target; what stands in front of its sides, with the places where the lines out of order
    come up, each line on its way to the middle of its tester's stretch; then the testers, clear of all of it; and what
    is left.
    """
    board = Board(circuit)
    testers(board)
    try:
        stands = rows(board)
    except ValueError as fault:
        stands, board.open = [], str(fault)
    make_way(board, stands)
    for ref in _testers(board):
        board.put(ref, board.places[ref])
        _own_layout(board, ref)
    board.open = beside_master(board, stands) or board.open
    if not board.open:
        board.open = wire(board, stands)
    board.sharp = bends.ease(board)
    board.planes = below.planes(board)
    if not board.open:
        board.open = "; ".join(below.finish(board))
        bends.trim(board)
        bends.trim(board, around.lower_copper(board))
        board.sharp = bends.ease(board)  # what was joined since has corners too, and a lead that is cut back
        bends.straighten(board)
        # pieces in one line are one now, and long enough for a cut; the bottom layer's corners too
        board.sharp = bends.ease(board, around.lower_copper(board))
        bends.snap(board)
    return board
