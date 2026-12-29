"""What the top layer's lines leave open at the target: every pad of a plane's net gets a way down to its plane, and
what is left of any other net is joined on the bottom layer.
"""

import copy
import itertools
import math
from collections import defaultdict
from dataclasses import replace
from typing import TYPE_CHECKING, Any

import bends
import parts
import river
from bends import Copper
from lands import land, turned
from layouts import Track, Via
from pins import assignment

if TYPE_CHECKING:
    from collections.abc import Iterator

    from bends import Piece
    from place import Board
    from river import Point

_IN = river.EDGE - 0.5
_WHOLE = [(-_IN, -_IN), (_IN, -_IN), (_IN, _IN), (-_IN, _IN)]
NETS = ("GND", "VDD", "+3V3")  # the planes' nets; VDD before 3.3 V, whose plane VDD's island is cut out of
ISLAND = (-15.0, -14.0, 15.0, 14.0)  # VDD's, under the target (mm)
TONGUE = 1.0  # mm round a via of VDD outside the island that the island reaches out to
INWARD = (1.6, 5.0)  # mm from a pad's middle inwards to the via of its line out of order: at least, at most
TRIES = 8  # pairs of ends tried between two pieces of a net
LEAD = 1.0  # mm straight on from where a net begins, kept for it
LANES = 0.4  # mm between two lanes of the ring round the target
ALONG = 1.0  # mm between the points of a block's track that a line may come to
SIZE, DRILL = river.TRACKS["via_diameter"], river.TRACKS["via_drill"]
HOP = 10.0  # mm a line runs on the bottom layer at most, under others (the human's rule)
EXACT = 1e-6  # mm
WITHIN = 0.5  # mm inside its plane's edge a via has to be
AWAY = 4.0  # mm from its pad a via may lie
STEP = 0.1  # mm between the places tried for a via
HOLES = 0.5  # mm at least between the middles of two vias of one net
OFF_PAD = 0.1  # mm from a pad to a new via's copper: nearer, the pad's solder may run into the hole

type Group = tuple[list[Point], list[Via]]  # copper of a net that is joined: its points on the top layer, its vias


def finish(board: Board) -> list[str]:
    """Joins what the lines leave open: every pad of a plane's net down to its plane; every other net on the top layer,
    with short hops under other lines. On the bottom layer all the way: a line out of order, a rail with pins on
    several sides of the target, and, after these, a supply that has no plane (the 5 V), from a via of the block
    that gives it out straight to the via of the circuit that takes it. What couldn't be joined.
    """
    board.planes = planes(board)
    top, bottom = bends.copper(board), lower(board)
    nets = board.nets
    open_: list[str] = [fault for net in NETS for fault in _to_plane(board, top, bottom, net)]
    lying = {n for n, pads in nets.items() if n not in NETS and all(r in board.places for r, _ in pads)}
    left = {n: g for n in sorted(lying) if len(g := _side_by_side(board, top, n)) > 1}
    below = {n for n in left if n.startswith("+")}  # the supplies
    free = {n for n in left if n in below or _across(board, n)}  # they have to get under the target
    testers = {r for r, i in board.items.items() if i.block.startswith(("master", "slave")) and r in board.exits}
    upper, bottom = upper_layer(board), lower(board)
    for net in sorted(free, key=lambda n: (n in below, _length(left[n]), n)):
        open_ += _join(board, (upper, bottom), net, left[net], None if net in below else math.inf)
    # the lines to the tracks a block draws for them first, the longest first: of two side by side that one runs
    # inside the other, and laid after it would be shut in; then the rest, the shortest first
    drawn = {e.net for ref, found in board.exits.items() if ref not in testers for e in found}
    _lead(board, upper, left.keys() - free)
    order = sorted(
        left.keys() - free, key=lambda n: (n not in drawn, _length(left[n]) * (1 if n not in drawn else -1), n)
    )
    open_ += _in_turn(board, (upper, bottom), {net: left[net] for net in order})
    # a via that no track on the bottom layer comes to or passes through, of a net that has no plane: its line went
    # down elsewhere
    low = [t for t in board.tracks if t.layer == "B.Cu"]
    board.vias = [
        v
        for v in board.vias
        if v.net in NETS or any(t.net == v.net and river.to_piece(v.at, t.start, t.end) < river.GRID for t in low)
    ]
    return open_


def _lead(board: Board, upper: river.Field, nets: set[str]) -> None:
    """Keeps the first `LEAD` mm straight on from where each of these nets begins for that net, at a pin of a tester
    and at the end of a track that a block draws for it, so that no other net laid before it shuts it in.
    """
    top = bends.copper(board)
    ways = []
    for ref, i in board.items.items():
        if i.part is parts.TESTER:
            at = board.places[ref]
            for q, net in i.nets.items():
                if net in nets and not any(net == t.net and at.pad(i, q) in (t.start, t.end) for t in board.tracks):
                    x, y = turned((at.pad(i, q)[0] - at.x, at.pad(i, q)[1] - at.y), -at.turn)
                    out = (math.copysign(1, x), 0.0) if abs(x) > abs(y) else (0.0, math.copysign(1, y))
                    ways.append((net, at.pad(i, q), turned(out, at.turn)))
    ways += [(e.net, e.at, e.out) for found in board.exits.values() for e in found if e.net in nets]
    for net, p, (dx, dy) in ways:
        end = (p[0] + dx * LEAD, p[1] + dy * LEAD)
        if top.free((net, p, end, board.width(net) / 2)):
            upper.piece(p, end, river.REACH + board.width(net) / 2, net)


def _in_turn(board: Board, fields: tuple[river.Field, river.Field], left: dict[str, list[Group]]) -> list[str]:
    """Joins the pieces of these nets, one after the other. A net that finds no way was shut in by one before it: all
    are laid again with that one first, in every order that this leads to. What couldn't be joined.
    """
    tracks, vias = list(board.tracks), list(board.vias)
    order, tried = tuple(left), set[tuple[str, ...]]()
    while True:
        there, open_ = copy.deepcopy(fields), list[str]()
        board.tracks[:], board.vias[:] = tracks, vias
        for net in order:
            fault = _join(board, there, net, left[net], HOP)
            if fault and (again := (net, *(n for n in order if n != net))) not in tried:
                tried.add(again)
                order = again
                break
            open_ += fault
        else:
            return open_


def _to_plane(board: Board, top: Copper, bottom: river.Field, net: str) -> list[str]:
    """A way down to its plane for each piece of a net's copper, or a join to a piece that has one. The planes lie
    as the new vias ask: VDD's island reaches out to those beside it.
    """
    open_: list[str] = []
    far = []
    probes = {
        board.places[r].pad(i, "1") for r, i in board.items.items() if i.part is parts.PROBE and r in board.places
    }
    for points, vias in _groups(board, net):
        alone = len(points) == 1 and points[0] in probes
        if alone and on_plane(board, net, points[0]) and _through(board, bottom, net, points[0]):
            continue  # a probe pad alone: straight down, in the pad
        if alone and not on_plane(board, net, points[0]):
            far.append((points, vias))  # where its plane doesn't lie it is joined to copper that has a via: no tongue
        elif not any(in_reach(board, net, v.at) for v in vias) and _down(board, top, bottom, net, points) is None:
            far.append((points, vias))
    if far:
        upper, bottom = upper_layer(board), lower(board)
        near = [v for v in board.vias if v.net == net and in_reach(board, net, v.at)]
        for points, vias in far:
            open_ += _join(board, (upper, bottom), net, [(points, vias), ([], near)], HOP)
    board.planes = planes(board)
    return open_


def cross(board: Board, ups: dict[str, Point]) -> str:
    """Lays the lines out of order from their pins to where they come up (`ups`), straight across on the bottom layer
    (routing R-36), the shortest first: from the via behind its circuit, or from one under the target for a plain line.
    The first that finds no way, or nothing.
    """
    fault = _inwards(board, set(ups))
    if fault:
        return fault
    downs: dict[str, Point] = {}
    for net, at in ups.items():
        own = [v.at for v in board.vias if v.net == net]
        if not own:
            return f"{net}: no via at its pin"
        downs[net] = min(own, key=lambda q, at=at: math.dist(q, at))
    board.vias += [Via(net, at, SIZE, DRILL) for net, at in ups.items()]
    fields = upper_layer(board), lower(board)
    half = _under(board)  # the top layer is open to them under the target only
    fields[0].keep(
        [
            (-river.EDGE, -river.EDGE, river.EDGE, -half),
            (-river.EDGE, half, river.EDGE, river.EDGE),
            (-river.EDGE, -half, -half, half),
            (half, -half, river.EDGE, half),
        ]
    )
    board.lanes = _lanes(half, {net: (downs[net], ups[net]) for net in ups})
    order = sorted(ups, key=lambda net: board.lanes[net])
    tracks, vias, first = list(board.tracks), list(board.vias), set[str]()
    while True:  # a line that finds no way was shut in by one before it: all are laid again with that one first
        there, holes, shut_in = copy.deepcopy(fields), list(vias), ""
        board.tracks[:], board.vias[:] = tracks, vias
        for net in order:
            on = river.Hops(stay=True, lane=board.lanes[net])
            found = river.lay_both(there, net, ((downs[net], {0}), (ups[net], {0})), holes, on)
            if found is None:
                shut_in = net
                break
            board.tracks += _new(board, found[0])
            board.vias += found[1]
        if not shut_in:
            return ""
        if shut_in in first:
            return f"{shut_in}: no way under the other lines from {_at(downs[shut_in])} to {_at(ups[shut_in])}"
        first.add(shut_in)
        order = [shut_in, *(n for n in order if n != shut_in)]


def _lanes(inner: float, ways: dict[str, tuple[Point, Point]]) -> dict[str, float]:
    """The lanes of some lines in the ring round the target (`river.ring`), each from one place to another the shorter
    way round: how far out each lies. The lanes begin at the inner ends of the target's pads (`inner`), where nothing
    of the bottom layer is, with the order in which the fewest lines cross: a line crosses the lanes that lie between
    its own and its end, where they pass there.
    """

    def turn(at: Point) -> float:
        return math.atan2(at[1], at[0])

    def passes(net: str, at: Point) -> bool:
        a, b = (turn(p) for p in ways[net])
        span = (b - a + math.pi) % (2 * math.pi) - math.pi
        off = (turn(at) - a + math.pi) % (2 * math.pi) - math.pi
        return 0 < off * math.copysign(1.0, span) < abs(span)

    def crossed(inside: str, outside: str) -> int:
        """How often two lines cross if the one's lane lies inside the other's."""
        return sum(river.ring(p)[0] > inner and passes(outside, p) for p in ways[inside]) + sum(
            river.ring(p)[0] <= inner and passes(inside, p) for p in ways[outside]
        )

    pairs = {(a, b): crossed(a, b) for a, b in itertools.permutations(ways, 2)}
    # the best order of each set of lines, from the inside out: the best of one line fewer, and that one outside them
    best: dict[frozenset[str], tuple[int, tuple[str, ...]]] = {frozenset(): (0, ())}
    for count in range(1, len(ways) + 1):
        for chosen in map(frozenset, itertools.combinations(sorted(ways), count)):
            best[chosen] = min(
                (cost + sum(pairs[a, last] for a in order), (*order, last))
                for last in chosen
                for cost, order in [best[chosen - {last}]]
            )
    return {net: inner + (n + 1) * LANES for n, net in enumerate(best[frozenset(ways)][1])}


def _under(board: Board) -> float:
    """How far from its middle the room between the target's pads reaches."""
    boxes = [box for _, box in land(board.items["U_TARGET"].part.land).copper]
    return min(max(min(abs(x0), abs(x1)), min(abs(y0), abs(y1))) for x0, y0, x1, y1 in boxes)


def _inwards(board: Board, nets: set[str]) -> str:
    """A via under the target for each of these lines whose pin its tester's line joins itself (no part between them):
    from the pin's pad straight inwards on the top layer, as near the pad as the via finds room. The first that finds
    none, or nothing.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    upper, bottom = upper_layer(board), lower(board)
    for q, net in target.nets.items():
        if net not in nets or any(v.net == net for v in board.vias):
            continue
        pad = at.pad(target, q)
        side = max(((1, 0), (-1, 0), (0, 1), (0, -1)), key=lambda u: pad[0] * u[0] + pad[1] * u[1])
        for k in range(round((INWARD[1] - INWARD[0]) / STEP) + 1):
            far = INWARD[0] + k * STEP
            spot = (round(pad[0] - side[0] * far, 4), round(pad[1] - side[1] * far, 4))
            near = any(math.dist(spot, v.at) < SIZE + river.CLEARANCE for v in board.vias)
            if (
                not near
                and all(river.room(f, spot, SIZE / 2, net) for f in (upper, bottom))
                and upper.clear([pad, spot], net)
            ):
                board.vias.append(Via(net, spot, SIZE, DRILL))
                board.tracks.append(Track(net, "F.Cu", pad, spot, river.WIDTH))
                river.add_copper(upper, [board.tracks[-1]], [board.vias[-1]])
                river.add_copper(bottom, [], [board.vias[-1]])
                break
        else:
            return f"{net}: no room for its via under the target"
    return ""


def _out_of_order(board: Board) -> set[str]:
    """The nets of the lines out of order: each such pin's own, and those behind the parts on its line."""
    pins = set(assignment().out_of_order)
    parts = [i for i in board.circuit.items if i.at.removeprefix("U_TARGET.") in pins]
    return pins | {net for i in parts for net in i.nets.values()}


def _across(board: Board, net: str) -> bool:
    """Whether a net joins pins on several sides of the target."""
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    places = [at.pad(target, q) for q, n in target.nets.items() if n == net]
    return len({(abs(x) > abs(y), x + y > 0) for x, y in places}) > 1


def widened(board: Board, tracks: list[Track]) -> list[Track]:
    """Tracks as wide as their nets ask (`Board.width`): a supply's all `river.POWER` wide at least, but where one runs
    between the target's pads, which leave a line's width.
    """
    done = []
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    copper = [
        (target.nets.get(q), (at.x + x0, at.y + y0, at.x + x1, at.y + y1))
        for q, (x0, y0, x1, y1) in land(target.part.land).copper
    ]
    near = river.POWER / 2 + river.CLEARANCE
    for t in tracks:
        width = max(t.width, board.width(t.net))
        if width == t.width:
            done.append(t)
            continue
        (ax, bx), (ay, by) = (sorted(ends) for ends in zip(t.start, t.end, strict=True))
        pads = [
            box
            for net, box in copper
            if net != t.net
            and t.layer == "F.Cu"
            and box[0] - near < bx
            and ax < box[2] + near
            and box[1] - near < by
            and ay < box[3] + near
        ]
        if not pads:
            done.append(replace(t, width=width))
            continue
        length = math.dist(t.start, t.end)
        count = max(1, math.ceil(length / river.GRID))
        ends = [
            (t.start[0] + (t.end[0] - t.start[0]) * k / count, t.start[1] + (t.end[1] - t.start[1]) * k / count)
            for k in range(count + 1)
        ]
        tight = [
            any(math.hypot(max(x0 - x, 0, x - x1), max(y0 - y, 0, y - y1)) < near for x0, y0, x1, y1 in pads)
            for x, y in ends
        ]
        steps = [a or b for a, b in itertools.pairwise(tight)]
        k = 0
        for narrow, run in itertools.groupby(steps):
            n = k + len(list(run))
            done.append(Track(t.net, t.layer, ends[k], ends[n], t.width if narrow else width))
            k = n
    return done


def lower(board: Board, width: float = river.WIDTH) -> river.Field:
    """The bottom layer's field, as the board lies: the parts' pads and holes there, tracks, and vias. For tracks of a
    width.
    """
    bottom = river.Field("B.Cu", width)
    for ref in board.places:
        river.add(bottom, board, ref)
    river.add_copper(bottom, board.tracks, board.vias)
    _holes(bottom)
    return bottom


def _holes(field: river.Field) -> None:
    """The mounting holes as walls."""
    from place import HOLE, HOLES  # noqa: PLC0415 (place lays the board with this module)

    for x, y in HOLES:
        field.box((x, y, x, y), HOLE, "hole")


def upper_layer(board: Board, width: float = river.WIDTH) -> river.Field:
    """The top layer's field, as the board lies, with its pads marked: no new via lies on one. Under the target the
    top layer is open here: a rail joins its pins there without a via. For tracks of a width.
    """
    upper = river.Field(width=width)
    for ref in board.places:
        river.add(upper, board, ref, open_middle=ref == "U_TARGET")
        river.add_pads(upper, board, ref)
    river.add_copper(upper, board.tracks, board.vias)
    _holes(upper)
    return upper


def _length(groups: list[Group]) -> float:
    """About how long the longest join between the pieces of a net is."""
    ends = [_ends(g) for g in groups]
    return max(min(math.dist(p, q) for p in a for b in ends if b is not a for q in b) for a in ends)


def _ends(group: Group) -> list[Point]:
    """Where a piece can be joined."""
    return [*group[0], *(v.at for v in group[1])]


def planes(board: Board) -> list[dict[str, Any]]:
    """The planes, a later one cut out of an earlier one: ground and 3.3 V over the whole board, and VDD's island
    under the target, which reaches out, as a tongue, to each via of VDD that lies outside it (its switch's).
    """
    x0, y0, x1, y1 = ISLAND
    tongues: dict[str, list[tuple[float, float, float]]] = {side: [] for side in ("top", "right", "bottom", "left")}
    for x, y in (v.at for v in board.vias if v.net == "VDD"):
        over = {"left": x0 - x, "right": x - x1, "top": y0 - y, "bottom": y - y1}
        side = max(over, key=over.__getitem__)
        low, high = (y0, y1) if side in ("left", "right") else (x0, x1)
        along = y if side in ("left", "right") else x
        a, b = max(low, along - TONGUE), min(high, along + TONGUE)
        if over[side] > -WITHIN and a < b:
            tongues[side].append((a, b, over[side] + TONGUE))
    top, right, bottom, left = (_merged(tongues[side]) for side in ("top", "right", "bottom", "left"))
    outline = [(x0, y0)]
    outline += [q for a, b, r in top for q in ((a, y0), (a, y0 - r), (b, y0 - r), (b, y0))]
    outline.append((x1, y0))
    outline += [q for a, b, r in right for q in ((x1, a), (x1 + r, a), (x1 + r, b), (x1, b))]
    outline.append((x1, y1))
    outline += [q for a, b, r in bottom[::-1] for q in ((b, y1), (b, y1 + r), (a, y1 + r), (a, y1))]
    outline.append((x0, y1))
    outline += [q for a, b, r in left[::-1] for q in ((x0, b), (x0 - r, b), (x0 - r, a), (x0, a))]
    outline = [q for q, _ in itertools.groupby(outline)]
    return [
        {"net": "GND", "layer": "In1.Cu", "outline": _WHOLE},
        {"net": "+3V3", "layer": "In2.Cu", "outline": _WHOLE},
        {"net": "VDD", "layer": "In2.Cu", "outline": outline[:-1] if outline[0] == outline[-1] else outline},
    ]


def _merged(tongues: list[tuple[float, float, float]]) -> list[tuple[float, float, float]]:
    """Tongues along one side (from, to, how far out), those that touch as one."""
    out: list[tuple[float, float, float]] = []
    for a, b, r in sorted(tongues):
        if out and a <= out[-1][1]:
            out[-1] = out[-1][0], max(b, out[-1][1]), max(r, out[-1][2])
        else:
            out.append((a, b, r))
    return out


def on_plane(board: Board, net: str, at: Point) -> bool:
    """Whether a net's plane lies at a place, and no other's that is cut out of it."""
    owner = None
    layer = next(p["layer"] for p in board.planes if p["net"] == net)
    for plane in (p for p in board.planes if p["layer"] == layer):
        margin = WITHIN if plane["net"] == net else -WITHIN
        if _inside(at, plane["outline"], margin):
            owner = plane["net"]
    return bool(owner == net)


def in_reach(board: Board, net: str, at: Point) -> bool:
    """Whether a via of a net reaches its plane at a place: the plane lies there, or it is VDD's island and the place
    lies straight out from one of its sides, where the island reaches out to a via (`planes`).
    """
    x0, y0, x1, y1 = ISLAND
    straight = x0 + WITHIN <= at[0] <= x1 - WITHIN or y0 + WITHIN <= at[1] <= y1 - WITHIN
    return on_plane(board, net, at) or (net == "VDD" and straight)


def _inside(at: Point, outline: list[Point], margin: float) -> bool:
    """Whether a point lies in an outline, at least `margin` from its edge (outside by less than that, if negative)."""
    x, y = at
    sides = [*itertools.pairwise(outline), (outline[-1], outline[0])]
    crossed = sum((a[1] > y) != (b[1] > y) and x < a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]) for a, b in sides)
    far = min(river.to_piece(at, a, b) for a, b in sides)
    return (far if crossed % 2 else -far) >= margin


def _groups(board: Board, net: str) -> Iterator[Group]:
    """The pieces of a net's copper as they are joined, on either layer or through a via."""
    pieces, layers = _copper(board, net)
    cells, joined = _joined(pieces, layers)
    for own in joined:
        # where it can be joined: at its pads, and where a track ends in the open on its layer (a layout's end)
        points = [p for k in own for p in pieces[k][1]]
        tracks = [k for k in own if len(layers[k]) == 1 and not pieces[k][1]]
        for k in tracks:
            for end in pieces[k][0][0][1:3]:
                near = set().union(*(cells[c] for c in Copper.near(("", end, end, 0.0), 0.0))) & set(own) - {k}
                if not any(layers[k] & layers[o] and _meet([("", end, end, 0.0)], pieces[o][0]) for o in near):
                    points.append(end)
        ends = points or [p for k in tracks for p in pieces[k][0][0][1:3]]
        yield ends, [v for k in own for v in pieces[k][2]]


def _copper(board: Board, net: str) -> tuple[list[tuple[list[Piece], list[Point], list[Via]]], list[set[str]]]:
    """A net's copper, piece by piece (a pad with its middle, a track, a via with itself), and each piece's layers."""
    pieces: list[tuple[list[Piece], list[Point], list[Via]]] = []
    layers: list[set[str]] = []  # of each piece
    for ref, q in board.nets.get(net, []):
        if ref in board.places:
            at = board.places[ref].pad(board.items[ref], q)
            # a pad with a hole is a way down of its own
            through = any(number == q for number, _ in land(board.items[ref].part.land).below)
            pieces.append((list(bends.pad(board, ref, q)), [at], [Via(net, at, SIZE, DRILL)] if through else []))
            layers.append({"F.Cu", "B.Cu"} if through else {"F.Cu"})
    for t in (t for t in board.tracks if t.net == net and t.layer in {"F.Cu", "B.Cu"}):
        pieces.append(([(net, t.start, t.end, t.width / 2)], [], []))
        layers.append({t.layer})
    for v in (v for v in board.vias if v.net == net):
        pieces.append(([(net, v.at, v.at, v.size / 2)], [], [v]))
        layers.append({"F.Cu", "B.Cu"})
    return pieces, layers


def _joined(
    pieces: list[tuple[list[Piece], list[Point], list[Via]]], layers: list[set[str]]
) -> tuple[dict[tuple[int, int], set[int]], list[list[int]]]:
    """Which pieces of copper are joined, by layer and by touch: the cells each lies in, and each whole's pieces."""
    whole: list[int] = list(range(len(pieces)))  # per piece, one of those it is joined with; itself, for the last

    def last(k: int) -> int:
        while whole[k] != k:
            k = int(whole[k])
        return k

    cells: dict[tuple[int, int], set[int]] = defaultdict(set)
    for k, (copper, _, _) in enumerate(pieces):
        own = {c for piece in copper for c in Copper.near(piece, 0.0)}
        for other in sorted(set[int]().union(*(cells[c] for c in own if c in cells))):
            if last(other) != last(k) and layers[k] & layers[other] and _meet(copper, pieces[other][0]):
                whole[last(other)] = last(k)
        for c in own:
            cells[c].add(k)
    done: dict[int, list[int]] = defaultdict(list)
    for k in range(len(pieces)):
        done[last(k)].append(k)
    return cells, list(done.values())


def _side_by_side(board: Board, top: Copper, net: str) -> list[Group]:
    """The pieces of a net's copper after those that lie close are joined on the top layer, where
    a straight track can.
    """
    while True:
        groups, low = list(_groups(board, net)), _low(board, net)
        ends = [[p for p in g[0] if p not in low] for g in groups]
        ways = sorted((math.dist(p, q), p, q) for a, b in itertools.combinations(ends, 2) for p in a for q in b)
        way = next((w for w in ways if w[0] < AWAY and top.free((net, w[1], w[2], board.width(net) / 2))), None)
        if way is None:
            return groups
        board.tracks.append(Track(net, "F.Cu", way[1], way[2], board.width(net)))
        top.add((net, way[1], way[2], board.width(net) / 2))


def _low(board: Board, net: str) -> set[Point]:
    """The ends of a net's tracks on the bottom layer where no via lies: there its copper is on that layer alone."""
    vias = [v.at for v in board.vias if v.net == net]
    ends = {p for t in board.tracks if t.net == net and t.layer == "B.Cu" for p in (t.start, t.end)}
    return {p for p in ends if all(math.dist(p, at) > SIZE / 2 for at in vias)}


def _meet(a: list[Piece], b: list[Piece]) -> bool:
    """Whether two sets of copper touch."""
    return any(bends.apart(p, q, r, s) <= h + k for _, p, q, h in a for _, r, s, k in b)


def _through(board: Board, bottom: river.Field, net: str, at: Point) -> bool:
    """A via right at a place (a probe pad's middle, which no part is soldered to), down to its net's plane; False:
    the plane doesn't reach it there, or the via has no room.
    """
    near = any(math.dist(at, v.at) < (HOLES if v.net == net else SIZE + river.CLEARANCE) for v in board.vias)
    if near or not in_reach(board, net, at) or not river.room(bottom, at, SIZE / 2, net):
        return False
    board.vias.append(Via(net, at, SIZE, DRILL))
    return True


def _down(board: Board, top: Copper, bottom: river.Field, net: str, points: list[Point]) -> Via | None:
    """A via for a piece of copper, joined to it by a straight track: one of its net, or a new one at the nearest free
    place.
    """
    for via in (v for v in board.vias if v.net == net and in_reach(board, net, v.at)):
        p = min(points, key=lambda q: math.dist(q, via.at))
        if math.dist(p, via.at) <= AWAY and top.free((net, p, via.at, board.width(net) / 2)):
            board.tracks.append(Track(net, "F.Cu", p, via.at, board.width(net)))
            top.add((net, p, via.at, board.width(net) / 2))
            return via
    steps = range(-round(AWAY / STEP), round(AWAY / STEP) + 1)
    spots = sorted((math.hypot(i, j) * STEP, i, j) for i in steps for j in steps)
    for far, i, j in spots:
        if far > AWAY:
            break
        for p in points:
            at = (round(p[0] + i * STEP, 4), round(p[1] + j * STEP, 4))
            if max(map(abs, at)) > _IN or not in_reach(board, net, at):
                continue
            if any(math.dist(at, v.at) < (HOLES if v.net == net else SIZE + river.CLEARANCE) for v in board.vias):
                continue
            if _in_pad(board, at) or not river.room(bottom, at, SIZE / 2, net):
                continue
            if top.free((net, at, at, SIZE / 2)) and top.free((net, p, at, board.width(net) / 2)):
                via, track = Via(net, at, SIZE, DRILL), Track(net, "F.Cu", p, at, board.width(net))
                board.vias.append(via)
                board.tracks.append(track)
                top.add((net, at, at, SIZE / 2))
                top.add((net, p, at, board.width(net) / 2))
                river.add_copper(bottom, [], [via])
                return via
    return None


def _in_pad(board: Board, at: Point) -> bool:
    """Whether a via would lie on a pad or within `OFF_PAD` of it: the pad's solder would run into it."""
    for ref, place in board.places.items():
        item = board.items[ref]
        if math.dist(at, (place.x, place.y)) >= 3 * AWAY or len(item.part.pins) >= river.LARGE:
            continue
        x, y = turned((at[0] - place.x, at[1] - place.y), -place.turn)
        for q, (x0, y0, x1, y1) in land(item.part.land).copper:
            if q in item.nets and math.hypot(max(x0 - x, 0, x - x1), max(y0 - y, 0, y - y1)) < SIZE / 2 + OFF_PAD:
                return True
    return False


def _join(
    board: Board, fields: tuple[river.Field, river.Field], net: str, groups: list[Group], hop: float | None
) -> list[str]:
    """Joins the pieces of a net (`_joins`); a supply's in fields of its own, with the room its wider tracks ask, and
    what it lays into the `fields` too. What finds no way.
    """
    if board.width(net) == river.WIDTH:
        return _joins(board, fields, net, groups, hop)
    tracks, vias = len(board.tracks), len(board.vias)
    wide = upper_layer(board, river.POWER), lower(board, river.POWER)
    open_ = _joins(board, wide, net, groups, hop)
    board.tracks[tracks:] = widened(board, board.tracks[tracks:])
    for field in fields:
        river.add_copper(field, board.tracks[tracks:], board.vias[vias:])
    return open_


def _joins(
    board: Board, fields: tuple[river.Field, river.Field], net: str, groups: list[Group], hop: float | None
) -> list[str]:
    """Joins the pieces of a net (`fields`: the top and the bottom), the nearest first, with hops of at most `hop` mm
    on the bottom layer; what finds no way. No `hop` given, for a line out of order: a piece that has a via is
    joined at it, on the bottom layer, since there the line goes down, and its way stays on the bottom layer as far
    as it can.
    """
    (top, bottom), under = fields, hop is None
    hop = math.inf if hop is None else hop
    # a piece that a block's track for the line ends in the open: the line comes to that track, at its end or from
    # its side, not to the pad behind it
    exits = [e.at for found in board.exits.values() for e in found if e.net == net]
    drawn = [
        [q for end in _ends(g) if any(math.dist(end, e) < river.GRID for e in exits) for q in _along(board, net, end)]
        for g in groups
    ]
    # a probe pad comes to the nearest point of its line, not to the line's end
    pads = {board.places[r].pad(i, "1") for r, i in board.items.items() if i.part is parts.PROBE and r in board.places}
    if any(set(_ends(g)) <= pads for g in groups):
        lines = [t for t in board.tracks if t.net == net and t.layer == "F.Cu"]
        on = [q for t in lines for q in _along(board, net, t.end)]
        drawn = [to if set(_ends(g)) <= pads else [*_ends(g), *on] for g, to in zip(groups, drawn, strict=True)]
    # a line out of order goes on from where its tester's first piece ends in the open, not from the pad behind it
    middles = {board.places[r].pad(board.items[r], q) for r, q in board.nets[net] if r in board.places}
    leads = [[q for q in _ends(g) if q not in middles] if under else [] for g in groups]
    pieces = [
        ({v.at for v in g[1]} if under and g[1] else set(lead or to or _ends(g)), {v.at for v in g[1]})
        for g, to, lead in zip(groups, drawn, leads, strict=True)
    ]
    down, low = {0} if under else {0, 1}, _low(board, net)
    # and the points along a track there that a block draws for the line
    bottom_ = [t for t in board.tracks if t.net == net and t.layer == "B.Cu"]
    low |= {q for ends, _ in pieces for q in ends if any(river.to_piece(q, t.start, t.end) < EXACT for t in bottom_)}
    holes = list(board.vias)
    while len(pieces) > 1:
        _, p, q, i, j = min(
            (math.dist(p, q), p, q, i, j)
            for i, j in itertools.combinations(range(len(pieces)), 2)
            for p in pieces[i][0]
            for q in pieces[j][0]
        )
        # between those two pieces the nearest ends first, then the next: one may be shut in where another is free
        pairs = sorted(itertools.product(pieces[i][0], pieces[j][0]), key=lambda pq: math.dist(*pq))
        found = None
        for start_, end_ in pairs[:TRIES]:
            # the search sets out from a via or from a track's end on the bottom layer, if one of the two ends is
            # one: from a pad it first needs room for a new via
            below = [point in pieces[k][1] or point in low for point, k in ((start_, i), (end_, j))]
            (start, a), (end, b) = ((end_, j), (start_, i)) if below[1] and not below[0] else ((start_, i), (end_, j))
            first, last = (down if x in pieces[k][1] else {0} if x in low else {1} for x, k in ((start, a), (end, b)))
            if hop == math.inf and math.dist(start, end) > HOP:  # a long way: round the target, in a lane of its own
                lane = board.lanes.setdefault(net, _under(board) + (len(board.lanes) + 1) * LANES)
                hops = river.Hops(hop, stay=under, lane=lane)
                found = river.lay_both((top, bottom), net, ((start, first), (end, last)), holes, hops)
            elif under:
                found = _either((top, bottom), net, ((start, first), (end, last)), holes, hop)
            else:
                found = river.lay_both((top, bottom), net, ((start, first), (end, last)), holes, river.Hops(hop))
            if found is not None:
                break
        if found is None:
            return [f"{net}: no way from {_at(p)} to {_at(q)}"]
        board.tracks += _new(board, found[0])
        board.vias += found[1]
        joined, vias = pieces.pop(j)
        at = {v.at for v in found[1]}
        pieces[i] = pieces[i][0] | joined | at, pieces[i][1] | vias | at
    return []


def tester(board: Board, net: str) -> str:
    """The tester a net has a pad on, or nothing."""
    return next((r for r, _ in board.nets[net] if board.items[r].part is parts.TESTER), "")


def _along(board: Board, net: str, end: Point) -> list[Point]:
    """The points of the track of a net that ends at a place, `ALONG` mm apart, from that end."""
    track = next((t for t in board.tracks if t.net == net and end in (t.start, t.end)), None)
    if track is None:
        return [end]
    other = track.start if end == track.end else track.end
    count = max(1, round(math.dist(end, other) / ALONG))
    return [(end[0] + (other[0] - end[0]) * k / count, end[1] + (other[1] - end[1]) * k / count) for k in range(count)]


def _either(
    fields: tuple[river.Field, river.Field],
    net: str,
    ends: tuple[tuple[Point, set[int]], ...],
    holes: list[Via],
    hop: float,
) -> tuple[list[Track], list[Via]] | None:
    """A way that stays on the bottom layer (`river.lay_both`), searched from either end, since the search follows
    the straight way and so finds another way from each: the shorter of the two, a new via counted as
    `river.VIA_COST` mm. Each end with the layers it may lie on; `fields`: the top and the bottom.
    """
    best: tuple[float, tuple[river.Field, river.Field], list[Via], tuple[list[Track], list[Via]]] | None = None
    for (start, first), (end, last) in (ends, ends[::-1]):
        tried, there = (copy.deepcopy(fields[0]), copy.deepcopy(fields[1])), list(holes)
        found = river.lay_both(tried, net, ((start, first), (end, last)), there, river.Hops(hop, stay=True))
        if found is None:
            continue
        cost = sum(math.dist(t.start, t.end) for t in found[0]) + river.VIA_COST * len(found[1])
        if best is None or cost < best[0]:
            best = cost, tried, there, found
    if best is None:
        return None
    for field, tried in zip(fields, best[1], strict=True):
        field.__dict__.update(tried.__dict__)
    holes[:] = best[2]
    return best[3]


def _new(board: Board, tracks: list[Track]) -> list[Track]:
    """Those of a way's tracks that have a length and lie on no track of their net that is there already: a way may
    follow its net's own copper, to a via it has.
    """
    lying = [t for t in board.tracks if tracks and t.net == tracks[0].net]
    return [
        t
        for t in river.onto(tracks, lying)
        if not any(
            o.layer == t.layer and max(river.to_piece(p, o.start, o.end) for p in (t.start, t.end)) < bends.ON
            for o in lying
        )
    ]


def _at(p: Point) -> str:
    """A place, for a message."""
    return f"({p[0]:.1f}, {p[1]:.1f})"
