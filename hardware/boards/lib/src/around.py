"""The lines between the master and the slaves (SYNC, TRIG, SWD, the clock): a bus round the board on the bottom layer,
outside everything else. A slave's lines reach it at its back, where its layout brings them under the chip, and each
slave has a bundle of lanes of its own from the master: nothing branches at a slave. The bus runs from the master
both ways round the board, to each slave the shorter way, and is open on the far side. The way that leads to more
slaves is the way the bus runs: the lines set out along it, and their columns lie that way behind the master. The
lanes of a slave that lies the other way run back from the columns, past the master; they are the innermost that are
free all along (where the USB socket stands at the edge: those that pass between its legs). The other slaves take
the lanes that are left, the first slave's innermost.

A line that begins on the bottom layer (the master's, which its layout brings out under the chip) runs into its lane
there. A line that begins on the top layer (at a pin of the master, at the clock's block) stays on it, over the lanes,
as far as its column behind the master, and goes down there, at a via on its lane; each such line has a column of its
own. A net with several lanes (one that reaches every slave) is joined at its column too, by a bridge on the top
layer. A line that reaches no lane of its own (a slave's clock, from the clock's block) runs outside the others to
its column, and in over its bridge.
"""

import itertools
import math
from typing import TYPE_CHECKING

import bends
import parts as p
import river
from lands import land, turned
from layouts import Track, Via

if TYPE_CHECKING:
    from bends import Copper
    from place import Board
    from river import Point

INNER = 42.6  # mm from the middle to the innermost lane at most: a tester's own vias stay inside it
GIVES = 3.0  # mm further out that it lies at most at a side where a slave's vias need the room (`Board.beyond`)
BEHIND = 1.55  # mm from what stands furthest out at a side of the board to the innermost lane there
CUT = 86.7  # where the outermost of the slaves' lanes cuts a corner (x + y), inside the corner's mounting hole
CLOSER = 5  # lanes nearer the middle, at most, that a slave's lanes lie where they run alone, and one
PITCH = 0.4  # mm between the lanes: a via on a lane keeps its distance from the lane beside
BRIDGES = 1.0  # mm between two columns
CORNER = 1.0  # mm more behind what stands furthest out at a corner: the slaves' lines meet the lanes along the sides
FLAT = 0.7  # the cosine of the sharpest bend with which a slave's line meets its lane straight on
NEAR = 1.5  # times as far as the nearest stretch of a lane: a stretch that still counts as near
AHEAD = 25.0  # mm past where a line comes in that its column lies at most
LEAVE = 0.6  # mm a line runs straight out of its pin before it turns to its lane
PASSED = 4.0  # mm the master's lines run straight out where they meet the lanes in a corner's cut: past its capacitors
ASIDE = (0.0, 0.1, -0.1, 0.2, -0.2, 0.3, -0.3)  # mm that they step aside for that, all together
EXACT = 1e-6  # mm
INSIDE = river.EDGE - river.BORDER - river.WIDTH / 2  # mm from the middle that a track's middle may lie
BUS = ("master", "slave", "supply")  # the blocks whose parts a line of the bus joins
SIDES = ((1, 0), (-1, 0), (0, 1), (0, -1))
LANES, OVER = "B.Cu", "F.Cu"  # the layer of the lanes, and the layer over them
KEPT = "kept"  # the top layer over the lanes, as the lines that come down at their columns will take it

type End = tuple[str, Point, Point, str]  # a line's net, where it begins, which way it points there, and its layer
type Begun = tuple[float, list[Point], str]  # how far along its lane a line comes in, its way there, and its layer
type Outside = tuple[
    float, float, list[Point]
]  # a line's lane outside the slaves', how far along it comes in, its way there


class BusError(Exception):
    """What keeps the bus from being laid."""


class Bus:
    """The bus as it is laid: its copper, checked against the board's, and into the fields for what comes later."""

    def __init__(self, board: Board, top: river.Field, bottom: river.Field) -> None:
        """Nothing laid yet."""
        self.board, self.fields = board, {OVER: top, LANES: bottom}
        self.copper = {OVER: bends.copper(board), LANES: lower_copper(board), KEPT: bends.Copper()}
        self.tracks: list[Track] = []
        self.vias: list[Via] = []

    def clear(self, net: str, way: list[Point], layer: str) -> Point | None:
        """Where a way first comes too near to other copper; None: nowhere."""
        pieces = ((net, a, b, river.WIDTH / 2) for a, b in itertools.pairwise(way))
        return next((piece[1] for piece in pieces if not self.copper[layer].free(piece)), None)

    def keep(self, net: str, way: list[Point]) -> None:
        """Keeps a way on the top layer for a line that is laid at its column."""
        for a, b in itertools.pairwise(way):
            self.copper[KEPT].add((net, a, b, river.WIDTH / 2))

    def line(self, net: str, way: list[Point], layer: str) -> None:
        """A track along a way.

        Raises:
            BusError: other copper lies in the way.

        """
        way = [q for q, _ in itertools.groupby(way)]
        at = next((q for q in way if max(map(abs, q)) > INSIDE), None) or self.clear(net, way, layer)
        if at is not None:
            msg = f"{net}: its way round the board is not free at ({at[0]:.1f}, {at[1]:.1f})"
            raise BusError(msg)
        for a, b in itertools.pairwise(way):
            self.copper[layer].add((net, a, b, river.WIDTH / 2))
        self.tracks += river.draw(self.fields[layer], net, way)

    def via(self, net: str, at: Point) -> None:
        """A via between the layers.

        Raises:
            BusError: other copper lies too near.

        """
        piece = (net, at, at, river.VIA_SIZE / 2)
        if not all(self.copper[layer].free(piece) for layer in self.fields):
            msg = f"{net}: no room for its via at ({at[0]:.1f}, {at[1]:.1f})"
            raise BusError(msg)
        via = Via(net, at, river.VIA_SIZE, river.VIA_DRILL)
        self.vias.append(via)
        for layer, field in self.fields.items():
            self.copper[layer].add(piece)
            river.add_copper(field, [], [via])


def lay(board: Board, top: river.Field, bottom: river.Field) -> tuple[str, list[Track], list[Via]]:
    """Lays the bus. What keeps it from being laid, or nothing; its tracks and its vias, as far as it came."""
    bus = Bus(board, top, bottom)
    try:
        _lay(bus)
    except BusError as fault:
        return str(fault), bus.tracks, bus.vias
    return "", bus.tracks, bus.vias


def _lay(bus: Bus) -> None:
    """The slaves' ends first, which say what each lane carries; then the lines into their lanes, the innermost first:
    one that begins on the bottom layer is laid at once, one that begins on the top layer keeps its way there; then
    the columns (`_columns`).

    Raises:
        BusError: a line that begins on the bottom layer finds no lane of its own.

    """
    board = bus.board
    master, slaves, back, lanes = _round(board)
    drops = _lanes(bus, lanes, master, slaves, back)
    begun: dict[int, Begun] = {}  # per lane a line reaches
    late: list[End] = []  # the lines that reach no lane of their own
    inside = lanes.line(0)
    lines = [end for net in dict.fromkeys(lanes.nets) for end in _begins(board, [*slaves, *back], master, net)]
    # the lines of a block that is no tester's (the clock's): none comes to a lane of its own, wherever it stands
    apart = {e.net for r, exits in board.exits.items() if r not in {master, *slaves, *back} for e in exits}
    for end in (end for end in lines if end[0] in apart):
        own = [k for k, n in enumerate(lanes.nets) if n == end[0]]
        came = _onto(bus, lanes, drops, own[0], end) if len(own) == 1 and own[0] in lanes.back else None
        if came is None:
            late.append(end)
        else:
            begun[own[0]] = came
    lines = _past(bus, inside, [end for end in lines if end[0] not in apart])
    lines.sort(key=lambda end: -_way_in(inside, end[1], end[2], leaving=True)[0])
    for end in lines:
        net, at, _, layer = end
        # a line that begins outside its lane (the clock's, at the edge) would cross those that come in from inside
        mine = [k for k, n in enumerate(lanes.nets) if n == net and k not in begun and not _beyond(lanes.line(k), at)]
        for k in mine:
            came = _into(bus, lanes, drops, k, end)
            if came is not None:
                begun[k] = came
                break
        else:
            if layer == LANES:
                msg = f"{net}: its line begins on the bottom layer, and no lane of its own is free for it"
                raise BusError(msg)
            late.append(end)
    _columns(bus, lanes, drops, begun, _outside(lanes, late))


def _past(bus: Bus, lane: list[Point], ends: list[End]) -> list[End]:
    """The lines' ends, those at the master's pins past its capacitors where they meet the lanes in a corner's cut: a
    line that runs square to the lanes would run aslant into the capacitor beside its pin. They run straight out side
    by side, all as little aside as leaves them free. As they are, if there is no such way.
    """
    pins = [end for end in ends if end[3] == OVER]
    heads = [_heading(lane, _foot(lane, at)[0]) for _, at, _, _ in pins]
    if not pins or any(max(map(abs, head)) > 1 - EXACT for head in heads):
        return ends
    for aside in ASIDE:
        ways = {}
        for net, at, out, _ in pins:
            points = (0.0, 0.0), (LEAVE, 0.0), (LEAVE + abs(aside), aside), (PASSED, aside)
            ways[net] = [(at[0] + x * out[0] - y * out[1], at[1] + x * out[1] + y * out[0]) for x, y in points]
        if all(bus.clear(net, way, OVER) is None for net, way in ways.items()):
            for net, way in ways.items():
                bus.line(net, way, OVER)
            return [(net, ways[net][-1] if layer == OVER else at, out, layer) for net, at, out, layer in ends]
    return ends


def _into(bus: Bus, lanes: Lanes, drops: dict[int, tuple[float, list[Point]]], k: int, end: End) -> Begun | None:
    """A line into one of its net's lanes, if its way there is free: one on the bottom layer is laid at once as far
    as its slave, one on the top layer keeps its way. How it comes in, or None: not into this lane.
    """
    net, at, out, layer = end
    s, way = _way_in(lanes.line(k), at, out, leaving=True)
    ahead = [*way, *_part(lanes.line(k), s, s + AHEAD)[1:]]  # a line on the top layer, as far as its column
    if k in lanes.back:  # over a lane that runs back, only a line on the top layer comes to its column
        if layer != OVER or bus.clear(net, way, OVER) is not None or bus.clear(net, ahead, KEPT) is not None:
            return None
        bus.keep(net, ahead)
        return s, way, layer
    rest = _onward(lanes, k, s, drops[k])
    whole = [*way, *rest[1:]]
    if s >= drops[k][0] or bus.clear(net, whole if layer == LANES else ahead, layer) is not None:
        return None
    if layer == LANES:
        bus.line(net, whole, LANES)
    elif bus.clear(net, whole, KEPT) is None and bus.clear(net, rest, LANES) is None:
        bus.keep(net, whole)
    else:
        return None
    return s, way, layer


def _onto(bus: Bus, lanes: Lanes, drops: dict[int, tuple[float, list[Point]]], k: int, end: End) -> Begun | None:
    """A line of a block that is no tester's, whose one lane runs back: it comes down onto that lane where it meets
    it, and the lane carries it back to its slave from there; no column, and no way round to one. How it comes in,
    or None: its way there is not free.
    """
    net, at, out, layer = end
    s, way = _way_in(lanes.line(k), at, out, leaving=True)
    back = [*drops[k][1][::-1], *_part(lanes.line(k), drops[k][0], s)[1:]]
    if layer != OVER or s <= drops[k][0]:
        return None
    hole = (net, way[-1], way[-1], river.VIA_SIZE / 2)
    if bus.clear(net, way, OVER) is not None or bus.clear(net, back, LANES) is not None:
        return None
    if not all(bus.copper[layer].free(hole) for layer in bus.fields):
        return None
    bus.line(net, way, OVER)
    bus.via(net, way[-1])
    bus.line(net, back, LANES)
    return s, way, LANES


def _outside(lanes: Lanes, late: list[End]) -> dict[str, Outside]:
    """The lines that reach no lane of their own, each in a lane outside the slaves', as far as its column."""
    inside = lanes.line(0)

    def innermost_first(end: End) -> tuple[bool, float]:
        """From outside the bus the nearest to it; from inside it the one that meets it furthest on: it turns first."""
        if _beyond(inside, end[1]):
            return True, math.dist(end[1], _foot(inside, end[1])[1])
        return False, -_way_in(inside, end[1], end[2], leaving=True)[0]

    outside: dict[str, Outside] = {}
    for net, at, out, _ in sorted(late, key=innermost_first):
        k = _own_lane(lanes, at, out, [o[0] for o in outside.values()])
        outside[net] = (k, *_way_in(lanes.line(k), at, out, leaving=True))
    return outside


def _columns(
    bus: Bus,
    lanes: Lanes,
    drops: dict[int, tuple[float, list[Point]]],
    begun: dict[int, Begun],
    outside: dict[str, Outside],
) -> None:
    """The columns behind the master, past where the last line comes in, one per net that has copper on the top
    layer: there its line comes down onto its lane, and a bridge on the top layer takes it to its other lanes, each
    with a via down. In this order, so that no bridge crosses a line that is still on the top layer: the lines on the
    top layer that have their one lane; the nets with several lanes whose line comes on the top layer; the lines
    outside the lanes; a net with no line at all, which gets a lane outside too, open at its end for a line from
    elsewhere; the nets whose line lies on the bottom layer and that have more lanes.
    """
    inside, count = lanes.line(0), len(lanes.nets)
    came = [*(way[-1] for _, way, _ in begun.values()), *(way[-1] for _, _, way in outside.values())]
    first, last = (f(_foot(inside, at)[0] for at in came) for f in (min, max))
    of = {net: [k for k, n in enumerate(lanes.nets) if n == net] for net in dict.fromkeys(lanes.nets)}
    above = [net for net, ks in of.items() if any(k in begun and begun[k][2] == OVER for k in ks)]
    alone = [net for net in above if all(k in begun for k in of[net])]
    no_line = [net for net, ks in of.items() if net not in outside and not any(k in begun for k in ks)]
    below = [net for net, ks in of.items() if net not in above and any(k in begun for k in ks)]
    below = [net for net in below if not all(k in begun for k in of[net])]
    order = [*alone, *(net for net in above if net not in alone), *outside, *no_line, *below]
    lanes.past = _at(inside, last + (len(order) + 1) * BRIDGES)
    for column, net in enumerate(order):
        middle = _at(inside, last + (column + 1) * BRIDGES)
        beside = []  # the net's lane outside the slaves', if it has one
        if net in outside:
            beside = [outside[net][0]]
        elif net in no_line:
            beside = [max([count, *(math.floor(o[0]) + 1 for o in outside.values())]) + no_line.index(net)]
        feet = _column(lanes, middle, [*of[net], *beside])
        along = {k: _foot(lanes.line(k), at)[0] for k, at in feet.items()}
        for k in (k for k in of[net] if k in begun and begun[k][2] == OVER):  # as far as here on the top layer
            s, way, _ = begun[k]
            bus.line(net, [*way, *_part(lanes.line(k), s, along[k])[1:]], OVER)
        if net in outside:
            k, s, way = outside[net]
            bus.line(net, [*way, *_part(lanes.line(k), s, along[k])[1:]], OVER)
        elif net in no_line:
            k = beside[0]
            begin = _foot(lanes.line(k), _at(inside, first - (no_line.index(net) + 1) * BRIDGES))[0]
            bus.line(net, _part(lanes.line(k), begin, along[k]), OVER)
        if len(feet) > 1:
            bus.line(net, [feet[min(feet)], feet[max(feet)]], OVER)
        for k in of[net]:
            bus.via(net, feet[k])
            if k not in begun or begun[k][2] == OVER:
                _down(bus, lanes, k, along[k], drops[k])


def _down(bus: Bus, lanes: Lanes, k: int, column: float, drop: tuple[float, list[Point]]) -> None:
    """A lane's track from its column to its slave: on from there, or back."""
    if k in lanes.back:
        bus.line(lanes.nets[k], [*drop[1][::-1], *_part(lanes.line(k), drop[0], column)[1:]], LANES)
    else:
        bus.line(lanes.nets[k], _onward(lanes, k, column, drop), LANES)


def _onward(lanes: Lanes, k: int, s: float, drop: tuple[float, list[Point]]) -> list[Point]:
    """A lane's way on to its slave from a distance along it. A lane beyond those that run back steps in past the
    last column, at 45 degrees, into the room they leave empty from there on.
    """
    if k not in lanes.step:
        return [*_part(lanes.line(k), s, drop[0]), *drop[1][1:]]
    lane, inner = lanes.line(k), lanes.plain(lanes.step[k])
    # before the columns are known: past every way that is kept over the lanes as far as them
    after = _foot(lane, lanes.past)[0] if lanes.past else s + 2 * AHEAD
    at, ahead, far = _at(lane, after), _heading(lane, after), (k - lanes.step[k]) * PITCH
    begin = _foot(inner, (at[0] + far * ahead[0], at[1] + far * ahead[1]))[0]
    return [*_part(lane, s, after), *_part(inner, begin, drop[0]), *drop[1][1:]]


def _own_lane(lanes: Lanes, at: Point, out: Point, taken: list[float]) -> float:
    """The lane on the top layer of a line that reaches no lane of its own, counted like the slaves' lanes. One that
    begins outside the bus and sets out the way it runs goes straight on, in the lane it begins in. Any other lies
    outside all the others, the nearest to the bus innermost: they keep their order.
    """
    inside = lanes.line(0)
    s, foot = _foot(inside, at)
    ahead = _heading(inside, s)
    if _beyond(inside, at) and out[0] * ahead[0] + out[1] * ahead[1] > 1 - EXACT:
        return math.dist(at, foot) / PITCH
    return max([len(lanes.nets), *(math.floor(k) + 1 for k in taken)])


def _beyond(lane: list[Point], at: Point) -> bool:
    """Whether a place lies outside a lane: further from the board's middle than the lane is there."""
    return max(map(abs, at)) > max(map(abs, _foot(lane, at)[1]))


def _column(lanes: Lanes, middle: Point, which: list[float]) -> dict[float, Point]:
    """Where a bridge, square to the lanes at a place on the innermost, meets some lanes.

    Raises:
        BusError: the lanes bend there.

    """
    feet = {k: _foot(lanes.line(k), middle)[1] for k in sorted(which)}
    far = feet[max(feet)]
    if any(river.to_piece(at, middle, far) > EXACT for at in feet.values()):
        msg = f"the bridges of the bus lie on a corner, at ({middle[0]:.1f}, {middle[1]:.1f})"
        raise BusError(msg)
    return feet


class Lanes:
    """The lanes round the board: squares with cut corners, the innermost first, each as a line that begins on the
    far side from the master and runs the way the bus does. `nets` says what each of the slaves' lanes carries.
    """

    def __init__(self, count: int, begin: Point, inner: tuple[float, ...], *, clockwise: bool) -> None:
        """For `count` lanes of the slaves. `inner`: how far from the middle the innermost lane lies at the top, at
        the right, at the bottom, and at the left; and where it cuts the corner after each of them (x + y there).
        """
        self.count, self.begin, self.clockwise, self.inner = count, begin, clockwise, inner
        self.nets: list[str] = []
        self.back: set[int] = set()  # the lanes that run back from the columns, to a slave before the master
        self.step: dict[int, int] = {}  # per lane beyond them: the lane it steps into past the last column
        self.past: Point | None = None  # where on the innermost lane the columns end
        self.lines: dict[tuple[float, int], list[Point]] = {}

    def draw_in(self, side: int) -> None:
        """Moves the lanes at a side (`inner`'s first four) one lane's width nearer the board's middle."""
        self.inner = tuple(v - PITCH * (n == side) for n, v in enumerate(self.inner))
        self.lines.clear()

    def plain(self, k: int) -> list[Point]:
        """The k-th lane as it lies among all the others."""
        return self.line(k, self.count - 1)

    def line(self, k: float, last: int | None = None) -> list[Point]:
        """The k-th lane; those beyond the slaves' lie outside them. `last`: the outermost lane at its corners."""
        if last is None:  # a lane that runs back shares its corners with the others that do, and with no other lane
            last = max(self.back) if k in self.back else self.count - 1
        if (k, last) not in self.lines:
            closed = []
            for turn in range(4):  # clockwise from the top's middle, y downwards: a side, then its corner's cut
                a, b = self.inner[turn] + k * PITCH, self.inner[(turn + 1) % 4] + k * PITCH
                c = min(CUT + (k - last) * PITCH * math.sqrt(2), a + b, self.inner[4 + turn] + k * PITCH * math.sqrt(2))
                closed += [turned(q, -90 * turn) for q in ((0.0, -a), (c - a, -a), (b, b - c))]
            closed = [q for q, _ in itertools.groupby(closed)]
            self.lines[k, last] = _from([*closed, closed[0]], self.begin, clockwise=self.clockwise)
        return self.lines[k, last]


def _round(board: Board) -> tuple[str, list[str], list[str], Lanes]:
    """The master; the slaves that lie the way the bus runs, in the order it reaches them; those that lie nearer the
    other way, the nearest to the master first; and the lanes, which begin opposite the master. The bus runs the way
    round the board that is the shorter one to more of the slaves.
    """
    testers = {r: board.places[r] for r, i in board.items.items() if i.part is p.TESTER}
    master = next(r for r in testers if board.items[r].block == "master")
    count = sum(len(board.exits[r]) for r in testers if r != master)
    home = (testers[master].x, testers[master].y)
    inner = _inner(board)
    rings = {way: Lanes(count, home, inner, clockwise=way).line(0) for way in (True, False)}
    far = {r: {way: _foot(ring, (at.x, at.y))[0] for way, ring in rings.items()} for r, at in testers.items()}
    way, other = (
        False,
        True,
    )  # the bus runs counterclockwise as seen from above: the clock's block and the socket's are drawn for it
    # the other way only the slave nearest that way: its lanes pass between the socket's legs, which take one bundle
    back = sorted((r for r in testers if r != master), key=lambda r: far[r][other])[:1]
    slaves = sorted((r for r in testers if r != master and r not in back), key=lambda r: far[r][way])
    # the lanes begin where the bus is open: half way between the last slave of the one way and of the other
    whole = _lengths(rings[way])[-1]
    ends = [far[slaves[-1]][way] if slaves else 0.0, whole - far[back[-1]][other] if back else whole]
    lanes = Lanes(count, _at(rings[way], sum(ends) / 2), inner, clockwise=way)
    return master, slaves, back, lanes


def _inner(board: Board) -> tuple[float, ...]:
    """How far from the middle the innermost lane lies at the top, at the right, at the bottom, and at the left: just
    behind what stands furthest out there (parts, vias, and tracks; not what stands at the edge, outside the bus:
    the socket), and no further than `INNER`; and likewise where it cuts the corner after each of these sides
    (x + y there). The bus hugs the board's parts. It gives way to the slaves that stand further out (`board.beyond`).
    """
    points = [v.at for v in board.vias] + [q for t in board.tracks for q in (t.start, t.end)]
    for ref, at in board.places.items():
        if ref not in board.outside:
            x0, y0, x1, y1 = at.box(board.items[ref])
            points += [(x0, y0), (x1, y1)]
    reach = river.VIA_SIZE / 2 + BEHIND
    points = [q for q in points if max(map(abs, q)) <= INNER - reach]  # the copper of what stands at the edge too
    sides = ((0, -1), (1, 0), (0, 1), (-1, 0))
    corners = ((1, -1), (1, 1), (-1, 1), (-1, -1))
    clear = river.VIA_SIZE / 2 + bends.APART + river.WIDTH / 2 + EXACT
    at_sides = [
        max(
            min(INNER, max(x * u + y * v for x, y in points) + reach),
            max((x * u + y * v + clear for x, y in board.beyond), default=0.0),
        )
        for u, v in sides
    ]
    points += board.beyond
    at_corners = [max(x * u + y * v for x, y in points) + (reach + CORNER) * math.sqrt(2) for u, v in corners]
    return (*at_sides, *at_corners)


def _lanes(
    bus: Bus, lanes: Lanes, master: str, slaves: list[str], back: list[str]
) -> dict[int, tuple[float, list[Point]]]:
    """Gives every slave its lanes, which take their nets. Per lane: how far along it its slave's line meets it, and
    the way from there to the slave.

    Raises:
        BusError: a slave before the master finds no lanes that are free all the way to it.

    """
    board = bus.board
    count = sum(len(board.exits[r]) for r in (*slaves, *back))
    home = (board.places[master].x, board.places[master].y)
    taken: set[int] = set()
    nets: dict[int, str] = {}
    drops: dict[int, tuple[float, list[Point]]] = {}
    # the lines that begin under the master lie on the bottom layer: they reach only lanes inside those that run back,
    # so the first slave has all of its own there; and the SWD data of each other slave, which leaves the master
    # before that of a slave behind it, its innermost lane
    inside = sum(len(board.exits[r]) if n == 0 else 1 for n, r in enumerate(slaves))
    for ref in back:  # its lines set out toward the master: the one that meets its lane last lies innermost
        size = len(board.exits[ref])
        apart = _alone(board, master, ref)
        for closer, first in itertools.product(
            range(CLOSER if apart is not None else 1), range(inside, count - size + 1)
        ):
            if apart is not None and closer and first == inside:
                lanes.draw_in(apart)
            lanes.back = taken | set(range(first, first + size))
            ends = _met(lanes, board, ref, first, leaving=True)[::-1]
            ways = {
                first + n: _way_in(lanes.line(first + n), at, out, leaving=True)
                for n, (_, at, out, _) in enumerate(ends)
            }
            ends, ways = _nearer(lanes, first, home, ends, ways)
            if nets.keys().isdisjoint(ways) and all(
                bus.clear(
                    ends[k - first][0], [*way, *_part(lanes.line(k), s, _foot(lanes.line(k), home)[0])[1:]], LANES
                )
                is None
                for k, (s, way) in ways.items()
            ):
                break
        else:
            lanes.back = taken
            msg = f"{ref}: no lanes side by side are free all the way from the master to it"
            raise BusError(msg)
        for k, (s, way) in ways.items():
            nets[k], drops[k] = ends[k - first][0], (s, way[::-1])
        taken = lanes.back
    free = (k for k in range(count) if k not in nets)
    for ref in slaves:
        first = next(k for k in range(count) if k not in nets)
        ends = _met(lanes, board, ref, first, leaving=False)
        inner = lanes.plain(first - sum(b < first for b in lanes.back))
        # the lines keep the order the bus meets them in (the master's own, which begin on the bottom layer, lie
        # innermost): only a direction that leaves them in it serves
        aim = _aim(inner, ends, _foot(inner, home)[0], 1, kept=True)
        for net, at, out, _ in ends:
            k = next(free)
            on = k - sum(b < k for b in lanes.back)  # where it lies at its slave: no lane that runs back comes there
            if on != k:
                lanes.step[k] = on
            if aim is not None:
                s, way = _ray(lanes.plain(on), at, out, aim)
            else:
                s, way = _flat(lanes.plain(on), *_way_in(lanes.plain(on), at, out, leaving=False, bend=FLAT), -1)
            nets[k], drops[k] = net, (s, way[::-1])
    lanes.nets = [nets[k] for k in range(count)]
    return drops


def _alone(board: Board, master: str, ref: str) -> int | None:
    """The side at which the lanes of a slave before the master run alone, as `Lanes.inner` counts: the slave's, unless
    it is the master's. No lane of another slave comes there, so they may lie nearer the middle than their places
    among all lanes ask, if they are free there.
    """
    sides = ((0, -1), (1, 0), (0, 1), (-1, 0))
    mine, others = (
        max(range(4), key=lambda n, at=board.places[r]: at.x * sides[n][0] + at.y * sides[n][1]) for r in (ref, master)
    )
    return mine if mine != others else None


def _across(
    lanes: Lanes, first: int, home: Point, ends: list[End], on: int
) -> tuple[list[End], dict[int, tuple[float, list[Point]]]] | None:
    """A slave's ends, in an order of their own, and their ways straight across to its lanes along one of the
    board's eight directions: each line runs out of its pin a lane's width further than the one before, so that
    they lie apart, and then straight to its lane; the first to the innermost lane, and it meets its lane nearest
    the master. The shortest such ways. None: no direction serves.
    """
    best: tuple[float, list[End], dict[int, tuple[float, list[Point]]]] | None = None
    for turn, flip in itertools.product(range(0, 360, 45), (1, -1)):
        aim = turned((1.0, 0.0), turn)
        order = sorted(ends, key=lambda end: flip * (end[1][0] * aim[1] - end[1][1] * aim[0]))
        ways: dict[int, tuple[float, list[Point]]] = {}
        for n, (_, at, out, _) in enumerate(order):
            far = LEAVE + n * PITCH
            step = (at[0] + far * out[0], at[1] + far * out[1])
            hit = _hit(lanes.line(first + n), step, aim)
            if hit is None or out[0] * aim[0] + out[1] * aim[1] < -EXACT:
                break
            ahead = _heading(lanes.line(first + n), hit[0])
            if -(ahead[0] * aim[0] + ahead[1] * aim[1]) * on < -EXACT:
                break
            ways[first + n] = (hit[0], [at, step, hit[1]])
        else:
            # the lanes differ in length at the corners: each is measured from the master along itself
            met = [abs(s - _foot(lanes.line(k), home)[0]) for k, (s, _) in ways.items()]
            cost = sum(met) + sum(math.dist(way[1], way[2]) for _, way in ways.values())
            if met == sorted(met) and (best is None or cost < best[0]) and _apart([way for _, way in ways.values()]):
                best = cost, order, ways
    return None if best is None else (best[1], best[2])


def _apart(ways: list[list[Point]]) -> bool:
    """Whether lines side by side cross none of the others, and keep their distance."""
    copper = bends.Copper()
    for n, way in enumerate(ways):
        pieces = [(str(n), a, b, river.WIDTH / 2) for a, b in itertools.pairwise(way)]
        if not all(map(copper.free, pieces)):
            return False
        for piece in pieces:
            copper.add(piece)
    return True


def _aim(lane: list[Point], ends: list[End], home: float, on: int, *, kept: bool = False) -> Point | None:
    """The one of the board's eight directions along which a slave's lines, a little way out of their pins, run
    straight to their lanes: the one with which the way along the lane from the master (at `home` along it; `on`:
    1 if the line runs on along the lane toward rising distances, else -1) and then straight across to the slave
    is the shortest. The line leaves its lane early and runs straight to its slave, with one flat bend at each end:
    none sharper than a right angle. `kept`: the lines meet the lane in the order they come in, the first nearest
    the master. None: no direction serves every line.
    """
    best: tuple[float, Point] | None = None
    for turn in range(0, 360, 45):
        aim = turned((1.0, 0.0), turn)
        cost, met, across = 0.0, [], []
        for _, at, out, _ in ends:
            step = (at[0] + LEAVE * out[0], at[1] + LEAVE * out[1])
            hit = _hit(lane, step, aim)
            if hit is None or out[0] * aim[0] + out[1] * aim[1] < -EXACT:
                break
            ahead = _heading(lane, hit[0])
            if -(ahead[0] * aim[0] + ahead[1] * aim[1]) * on < -EXACT or (hit[0] - home) * on < 0:
                break
            cost += abs(hit[0] - home) + math.dist(step, hit[1])
            met.append(abs(hit[0] - home))
            across.append(step[0] * aim[1] - step[1] * aim[0])
        else:
            apart = min((b - a for a, b in itertools.pairwise(sorted(across))), default=math.inf)
            if (kept and met != sorted(met)) or apart < river.WIDTH + bends.APART + EXACT:
                continue  # or two of the lines would run too near each other
            if best is None or cost < best[0] - EXACT:
                best = cost, aim
    return None if best is None else best[1]


def _ray(lane: list[Point], at: Point, out: Point, aim: Point) -> tuple[float, list[Point]]:
    """A line's way from its pin a little way out and then straight along a direction to its lane (`_aim`), and how
    far along the lane it meets it.

    Raises:
        BusError: the lane doesn't lie that way.

    """
    step = (at[0] + LEAVE * out[0], at[1] + LEAVE * out[1])
    hit = _hit(lane, step, aim)
    if hit is None:
        msg = f"a lane lies off the way of the lines beside it at ({at[0]:.1f}, {at[1]:.1f})"
        raise BusError(msg)
    return hit[0], [at, step, hit[1]]


def _nearer(
    lanes: Lanes, first: int, home: Point, ends: list[End], ways: dict[int, tuple[float, list[Point]]]
) -> tuple[list[End], dict[int, tuple[float, list[Point]]]]:
    """A slave's ends and their ways to its lanes, each lane's the shorter of two: as they are (`_way_in`), or square
    to the lanes where the way on to the master is the shortest, when the first ways lead far along the board to
    meet them (a slave whose back looks another way than at its lanes). Square to them the lines turn one after
    the other, a lane's width apart, the nearest to the lanes first; that one takes the innermost lane where the
    lines turn back toward the master, the outermost where they go on toward it: no line crosses another's.
    """
    master = _foot(lanes.line(first), home)[0]
    near = sorted(ends, key=lambda end: math.dist(end[1], _foot(lanes.line(first), end[1], master)[1]))
    s, _ = _foot(lanes.line(first), near[0][1], master)
    ahead = _heading(lanes.line(first), s)
    to_master = 1 if master > s else -1
    back = (near[0][2][0] * ahead[0] + near[0][2][1] * ahead[1]) * to_master < 0  # they turn back toward the master
    order = near if back else near[::-1]
    square = {}
    for n, (_, at, out, _) in enumerate(order):
        turn = LEAVE + near.index(order[n]) * PITCH
        step = (at[0] + turn * out[0], at[1] + turn * out[1])
        s, foot = _foot(lanes.line(first + n), step, _foot(lanes.line(first + n), home)[0])
        square[first + n] = _flat(lanes.line(first + n), s, [at, step, foot], to_master)

    def length(found: dict[int, tuple[float, list[Point]]]) -> float:  # as far as the master
        ways = sum(math.dist(a, b) for _, way in found.values() for a, b in itertools.pairwise(way))
        return ways + sum(abs(s - _foot(lanes.line(k), home)[0]) for k, (s, _) in found.items())

    across = _across(lanes, first, home, ends, -to_master)
    if across is not None:
        return across
    sharp = any(  # a way straight on that bends back sharply where it meets its lane
        len(way) == len("pin, lane")
        and sum(
            a * b
            for a, b in zip(_heading(lanes.line(k), s), (way[1][0] - way[0][0], way[1][1] - way[0][1]), strict=True)
        )
        * to_master
        < FLAT * math.dist(*way)
        for k, (s, way) in ways.items()
    )
    return (order, square) if sharp or length(square) < length(ways) else (ends, ways)


def _flat(lane: list[Point], s: float, way: list[Point], on: int) -> tuple[float, list[Point]]:
    """A way from a pin that turns square onto its lane, with that turn made flat: it leaves the lane as far before
    as it runs across (at 45 degrees). `on`: which way along the lane the line runs on from there (1 or -1).
    """
    if len(way) != len("pin, turn, lane"):
        return s, way
    across = math.dist(way[1], way[2])
    before = min(max(s + on * across, 0.0), _lengths(lane)[-1])
    return before, [way[0], way[1], _at(lane, before)]


def _met(lanes: Lanes, board: Board, ref: str, first: int, *, leaving: bool) -> list[End]:
    """A slave's ends in the order the bus meets them, which is the order of its lanes.

    Raises:
        BusError: one of the ends is a line of the target, or lies on the top layer.

    """
    ends = [(e.net, e.at, e.out, e.layer) for e in board.exits[ref]]
    for net, _, _, layer in ends:
        if not all(board.items[r].block.startswith(BUS) for r, _ in board.nets[net]):
            msg = f"{ref}: {net} is no line of the bus, but its pin's way out is drawn to the tester's back"
            raise BusError(msg)
        if layer != LANES:
            msg = f"{ref}: {net} ends on the top layer at the tester's back; the bus lies on the bottom layer"
            raise BusError(msg)
    ends.sort(key=lambda end: _way_in(lanes.line(first), end[1], end[2], leaving=leaving)[0])
    return ends


def _begins(board: Board, slaves: list[str], master: str, net: str) -> list[End]:
    """Where a net's line begins: where a layout that is no slave's ends it in the open (the master's, the clock's), or
    else at the master's pin, on the top layer.
    """
    ends = [
        (e.net, e.at, e.out, e.layer)
        for r, exits in board.exits.items()
        if r not in slaves
        for e in exits
        if e.net == net
    ]
    item, at = board.items[master], board.places[master]
    pads = land(item.part.land).pads
    for q in (q for r, q in board.nets[net] if r == master and not ends):
        side = max(SIDES, key=lambda u, q=q: pads[q][0] * u[0] + pads[q][1] * u[1])
        ends.append((net, at.pad(item, q), turned(side, at.turn), OVER))
    return ends


def _way_in(lane: list[Point], at: Point, out: Point, *, leaving: bool, bend: float = 0.0) -> tuple[float, list[Point]]:
    """Where a line from a pin (one that sets out along the lane, or one that arrives) meets its lane, and its way
    there from the pin: straight on, if it meets the lane along an edge (a line that leaves: not in a corner's cut)
    and then bends no further than a right angle (`bend`: the cosine of another angle); else a little straight out,
    and then square to the lane. One that sets out the way the lane runs, beside it, goes over to it at 45 degrees.
    """
    step = (at[0] + LEAVE * out[0], at[1] + LEAVE * out[1])
    s, foot = _foot(lane, step)
    ahead = _heading(lane, s)
    if leaving and out[0] * ahead[0] + out[1] * ahead[1] > 1 - EXACT:  # beside the lane, the way it runs
        far = math.dist(step, foot)
        return s + far, [at, step, _at(lane, s + far)]
    hit = _hit(lane, at, out)
    if hit is not None:
        there = _heading(lane, hit[0])
        # on a stretch along an edge: not into a corner's cut, across the ways of the lines beside it
        edge = max(abs(there[0]), abs(there[1])) > 1 - EXACT
        if (edge or not leaving) and (out[0] * there[0] + out[1] * there[1]) * (1 if leaving else -1) >= bend:
            return hit[0], [at, hit[1]]
    return s, [at, step, foot]


def lower_copper(board: Board) -> Copper:
    """The bottom layer's copper: the pads and holes there, vias, and tracks."""
    found = bends.Copper()
    for ref, at in board.places.items():
        item = board.items[ref]
        for q, (x0, y0, x1, y1) in land(item.part.land).below:
            corners = [turned(c, at.turn) for c in ((x0, y0), (x1, y0), (x1, y1), (x0, y1))]
            for a, b in itertools.combinations([(at.x + x, at.y + y) for x, y in corners], 2):
                found.add((item.nets.get(q, f"{ref} {q}"), a, b, 0.0))
    for via in board.vias:
        found.add((via.net, via.at, via.at, via.size / 2))
    for t in board.tracks:
        if t.layer == "B.Cu":
            found.add((t.net, t.start, t.end, t.width / 2))
    return found


def _from(closed: list[Point], at: Point, *, clockwise: bool) -> list[Point]:
    """A closed line as one that begins and ends beside a place, the way round that is asked for."""
    s, first = _foot(closed, at)
    along = _lengths(closed)
    k = max(i for i, far in enumerate(along) if far <= s)
    line = [first, *closed[k + 1 :], *closed[1 : k + 1], first]
    line = [q for q, _ in itertools.groupby(line)]
    return line if clockwise else line[::-1]


def _lengths(line: list[Point]) -> list[float]:
    """How far along a line each of its points lies."""
    return list(itertools.accumulate((math.dist(a, b) for a, b in itertools.pairwise(line)), initial=0.0))


def _at(line: list[Point], s: float) -> Point:
    """The point of a line that lies a distance along it."""
    for (a, b), (sa, sb) in zip(itertools.pairwise(line), itertools.pairwise(_lengths(line)), strict=True):
        if sa <= s <= sb:
            t = (s - sa) / (sb - sa)
            return a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])
    return line[-1] if s > 0 else line[0]


def _part(line: list[Point], begin: float, end: float) -> list[Point]:
    """A line's piece between two distances along it."""
    inner = [q for q, s in zip(line, _lengths(line), strict=True) if begin + EXACT < s < end - EXACT]
    return [_at(line, begin), *inner, _at(line, end)]


def _heading(line: list[Point], s: float) -> Point:
    """Which way a line runs a distance along it."""
    for (a, b), (sa, sb) in zip(itertools.pairwise(line), itertools.pairwise(_lengths(line)), strict=True):
        if sa <= s <= sb:
            return (b[0] - a[0]) / (sb - sa), (b[1] - a[1]) / (sb - sa)
    return 0.0, 0.0


def _foot(line: list[Point], at: Point, toward: float | None = None) -> tuple[float, Point]:
    """The point of a line nearest to a place, and how far along the line it lies. `toward`: a distance along the
    line; then, among the line's stretches that pass about as near (`NEAR`), the point from where the way to the
    place and along the line as far as there is the shortest.
    """
    feet = []
    for (a, b), s in zip(itertools.pairwise(line), _lengths(line), strict=False):
        length = math.dist(a, b)
        t = max(0.0, min(1.0, ((at[0] - a[0]) * (b[0] - a[0]) + (at[1] - a[1]) * (b[1] - a[1])) / length**2))
        q = (a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1]))
        feet.append((math.dist(q, at), s + t * length, q))
    nearest = min(feet)
    if toward is not None:  # among the stretches about as near as the nearest
        near = [f for f in feet if f[0] <= NEAR * nearest[0]]
        nearest = min(near, key=lambda f: f[0] + abs(f[1] - toward))
    return nearest[1], nearest[2]


def _hit(line: list[Point], at: Point, out: Point) -> tuple[float, Point] | None:
    """Where a ray from a place first meets a line, and how far along the line that lies; None: nowhere."""
    best: tuple[float, float, Point] | None = None
    for (a, b), s in zip(itertools.pairwise(line), _lengths(line), strict=False):
        d = (b[0] - a[0], b[1] - a[1])
        cross = out[0] * d[1] - out[1] * d[0]
        if abs(cross) < EXACT:
            continue
        t = ((a[0] - at[0]) * d[1] - (a[1] - at[1]) * d[0]) / cross
        w = ((a[0] - at[0]) * out[1] - (a[1] - at[1]) * out[0]) / cross
        if t > EXACT and -EXACT <= w <= 1 + EXACT and (best is None or t < best[0]):
            best = t, s + w * math.hypot(*d), (at[0] + t * out[0], at[1] + t * out[1])
    return None if best is None else (best[1], best[2])
