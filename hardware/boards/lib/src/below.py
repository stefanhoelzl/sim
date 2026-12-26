"""What the top layer's lines leave open at the target: every pad of a plane's net gets a way down to its plane, and
what is left of any other net is joined on the bottom layer.
"""

import copy
import itertools
import math
from collections import defaultdict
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
LEVEL = 0.25  # mm between the places tried for the via of a line out of order in its gap
INWARD = (1.6, 5.0)  # mm from a pad's middle inwards to the via of its line out of order: at least, at most
GAP_TRIES = 12  # places tried for the via of a line out of order in its gap
GAP_OFF = 0.5  # mm from the line beside it to such a via's middle, and from via to via across the gap
GAP_MORE = (0.0, 0.125, 0.25)  # mm more than that, tried in turn
SHORT = 0.05  # mm: a track no longer than this is none
TRIES = 8  # pairs of ends tried between two pieces of a net
ALONG = 1.0  # mm between the points of a block's track that a line may come to
SIZE, DRILL = river.TRACKS["via_diameter"], river.TRACKS["via_drill"]
HOP = 10.0  # mm a line runs on the bottom layer at most, under others (the human's rule)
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
    nets = board.circuit.nets()
    open_: list[str] = [fault for net in NETS for fault in _to_plane(board, top, bottom, net)]
    _inwards(board)
    top = bends.copper(board)  # with what is laid by now
    lying = {n for n, pads in nets.items() if n not in NETS and all(r in board.places for r, _ in pads)}
    left = {n: g for n in sorted(lying) if len(g := _side_by_side(board, top, n)) > 1}
    below = _out_of_order(board) | {n for n in left if n.startswith("+")}  # the lines out of order, and the supplies
    free = {n for n in left if n in below or _across(board, n)}  # they have to get under the target
    testers = {r for r, i in board.items.items() if i.block.startswith(("master", "slave")) and r in board.exits}
    upper, bottom = _upper(board), lower(board)
    # of the lines out of order the one that ends nearest the target first: it runs innermost beside its tester's
    # lines, and the next lies outside it
    order = _out_of_order(board)

    def inner(net: str) -> float:
        return max(max(map(abs, q)) for g in left[net] for q in _ends(g)) if net in order else _length(left[net])

    for net in sorted(free, key=lambda n: (n.startswith("+"), n not in order, inner(n), n)):
        open_ += _join(board, (upper, bottom), net, left[net], None if net in below else math.inf)
    # the lines to the tracks a block draws for them first, the longest first: of two side by side that one runs
    # inside the other, and laid after it would be shut in; then the rest, the shortest first
    drawn = {e.net for ref, found in board.exits.items() if ref not in testers for e in found}
    for net in sorted(
        left.keys() - free, key=lambda n: (n not in drawn, _length(left[n]) * (1 if n not in drawn else -1), n)
    ):
        open_ += _join(board, (upper, bottom), net, left[net], HOP)
    # a via that no track on the bottom layer comes to or passes through, of a net that has no plane: its line went
    # down elsewhere
    low = [t for t in board.tracks if t.layer == "B.Cu"]
    board.vias = [
        v
        for v in board.vias
        if v.net in NETS or any(t.net == v.net and river.to_piece(v.at, t.start, t.end) < river.GRID for t in low)
    ]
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
        upper, bottom = _upper(board), lower(board)
        near = [v for v in board.vias if v.net == net and in_reach(board, net, v.at)]
        for points, vias in far:
            open_ += _join(board, (upper, bottom), net, [(points, vias), ([], near)], HOP)
    board.planes = planes(board)
    return open_


def _inwards(board: Board) -> None:
    """A via under the target for each line out of order whose pin its tester's line joins itself (no part between
    them): from the pin's pad straight inwards on the top layer, as near the pad as the via finds room. From there
    the line runs on the bottom layer, and no further round than from the target's middle.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    upper, bottom = _upper(board), lower(board)
    for q, net in target.nets.items():
        testers = [r for r, _ in board.circuit.nets()[net] if board.items[r].part is parts.TESTER]
        if net not in assignment().out_of_order or not testers:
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


def lower(board: Board) -> river.Field:
    """The bottom layer's field, as the board lies: the parts' pads and holes there, tracks, and vias."""
    bottom = river.Field("B.Cu")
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


def _upper(board: Board) -> river.Field:
    """The top layer's field, as the board lies, with its pads marked: no new via lies on one. Under the target the
    top layer is open here: a rail joins its pins there without a via.
    """
    upper = river.Field()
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
    for ref, q in board.circuit.nets().get(net, []):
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
        way = next((w for w in ways if w[0] < AWAY and top.free((net, w[1], w[2], river.WIDTH / 2))), None)
        if way is None:
            return groups
        board.tracks.append(Track(net, "F.Cu", way[1], way[2], river.WIDTH))
        top.add((net, way[1], way[2], river.WIDTH / 2))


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
        if math.dist(p, via.at) <= AWAY and top.free((net, p, via.at, river.WIDTH / 2)):
            board.tracks.append(Track(net, "F.Cu", p, via.at, river.WIDTH))
            top.add((net, p, via.at, river.WIDTH / 2))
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
            if top.free((net, at, at, SIZE / 2)) and top.free((net, p, at, river.WIDTH / 2)):
                via, track = Via(net, at, SIZE, DRILL), Track(net, "F.Cu", p, at, river.WIDTH)
                board.vias.append(via)
                board.tracks.append(track)
                top.add((net, at, at, SIZE / 2))
                top.add((net, p, at, river.WIDTH / 2))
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
    middles = {board.places[r].pad(board.items[r], q) for r, q in board.circuit.nets()[net] if r in board.places}
    leads = [[q for q in _ends(g) if q not in middles] if under else [] for g in groups]
    pieces = [
        ({v.at for v in g[1]} if under and g[1] else set(lead or to or _ends(g)), {v.at for v in g[1]})
        for g, to, lead in zip(groups, drawn, leads, strict=True)
    ]
    down, low = {0} if under else {0, 1}, _low(board, net)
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
            if under:
                found = _through_gap(board, (top, bottom), net, ((start, first), (end, last)), holes)
                found = found or _either((top, bottom), net, ((start, first), (end, last)), holes, hop)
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


def _through_gap(
    board: Board,
    fields: tuple[river.Field, river.Field],
    net: str,
    ends: tuple[tuple[Point, set[int]], ...],
    holes: list[Via],
) -> tuple[list[Track], list[Via]] | None:
    """A line out of order's way as one of its tester's own lines: it comes up at a via in the gap where the tester's
    stretch of target pins ends beside its neighbour's (`gap`), as near the target as a via finds room there, and
    runs from there on the top layer beside the tester's last line to its pin, crossing none. The bottom layer
    carries it only from its via at the pin to that one. None: no place in the gap, or no such ways.
    """
    (near, first), (far, last) = sorted(ends, key=lambda e: max(map(abs, e[0])))
    where = gap(board, net)
    if first != {0} or 0 in last or where is None:
        return None  # from a via at the target to a track's end on the top layer at the tester
    tried = 0
    for spot in _beside_last(board, net, where[2]):
        near_hole = any(math.dist(spot, h.at) < SIZE + river.CLEARANCE for h in holes)
        if near_hole or not all(river.room(field, spot, SIZE / 2, net) for field in fields):
            continue
        tried += 1
        if tried > GAP_TRIES:
            return None
        top, bottom = copy.deepcopy(fields[0]), copy.deepcopy(fields[1])
        hole = Via(net, spot, SIZE, DRILL)
        there = [*holes, hole]
        for field in (top, bottom):
            river.add_copper(field, [], [hole])
        over = river.lay_both((top, bottom), net, ((far, {1}), (spot, {1})), there, river.Hops(0.0))
        under = over and river.lay_both((top, bottom), net, ((near, {0}), (spot, {0})), there, river.Hops(stay=True))
        if not over or not under or over[1] or under[1]:
            continue  # each on its one layer all the way
        for field, new in zip(fields, (top, bottom), strict=True):
            field.__dict__.update(new.__dict__)
        holes[:] = there
        return [*under[0], *over[0]], [hole]
    return None


def _beside_last(board: Board, net: str, toward: Point) -> Iterator[Point]:
    """The places for a line out of order's via in its gap: beside the top layer's track of its tester's last line
    in order, on the gap's side (`toward`), as far off it as the lines out of order between the two need (each
    `GAP_OFF`, and a little more), from the target outwards.
    """
    chip = board.items[tester(board, net)]
    mine = int(next(q for q, n in chip.nets.items() if n == net))
    out = set(assignment().out_of_order)
    crossing = {int(q) for q, n in chip.nets.items() if n.removesuffix("_R").removesuffix("_T") in out}
    lines = sorted(
        (abs(int(q) - mine), int(q), n) for q, n in chip.nets.items() if int(q) not in crossing and n not in NETS
    )
    for _, q, other in lines:
        tracks = [t for t in board.tracks if t.net == other and t.layer == "F.Cu" and math.dist(t.start, t.end) > SHORT]
        between = sum(min(q, mine) < k < max(q, mine) for k in crossing)
        spots = []
        for t in tracks:
            length = math.dist(t.start, t.end)
            ahead = ((t.end[0] - t.start[0]) / length, (t.end[1] - t.start[1]) / length)
            side = math.copysign(1.0, -ahead[1] * toward[0] + ahead[0] * toward[1]) or 1.0
            for k, more in itertools.product(range(math.ceil(length / LEVEL) + 1), GAP_MORE):
                off = (between + 1) * GAP_OFF + more
                on = (t.start[0] + ahead[0] * min(k * LEVEL, length), t.start[1] + ahead[1] * min(k * LEVEL, length))
                spots.append((round(on[0] - side * ahead[1] * off, 4), round(on[1] + side * ahead[0] * off, 4)))
        if spots:
            yield from sorted(spots, key=lambda q: max(map(abs, q)))
            return


def gap(board: Board, net: str) -> tuple[Point, Point, Point] | None:
    """Where the stretch of target pins of a net's tester ends next to the line's own tester pin: the middle between
    the stretch's last pad there and the pad beside it, which way is out of the target there, and which way the
    pad beside it lies. None: the net has
    no tester, or its tester no line in order.
    """
    target, at = board.items["U_TARGET"], board.places["U_TARGET"]
    chip = board.items.get(tester(board, net))
    if chip is None:
        return None
    mine = int(next(q for q, n in chip.nets.items() if n == net))
    pad_of = {n: q for q, n in target.nets.items()}
    out = set(assignment().out_of_order)
    lines = {}  # the tester's lines in order: its pad's number, and the target's pad
    for q, n in chip.nets.items():
        pin = n.removesuffix("_R").removesuffix("_T")
        if pin in pad_of and pin not in out and n not in NETS:
            lines[int(q)] = int(pad_of[pin])
    if not lines:
        return None
    last = lines[min(lines, key=lambda q: abs(q - mine))]
    count = len(land(target.part.land).pads)
    beside = next(
        (
            q
            for q in ((last - 1) % count or count, last % count + 1)
            if q not in lines.values() and str(q) in target.nets
        ),
        None,
    )
    if beside is None:
        return None
    a, b = at.pad(target, str(last)), at.pad(target, str(beside))
    middle = ((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)
    side = max(((1, 0), (-1, 0), (0, 1), (0, -1)), key=lambda w: middle[0] * w[0] + middle[1] * w[1])
    far = math.dist(a, b)
    return middle, (float(side[0]), float(side[1])), ((b[0] - a[0]) / far, (b[1] - a[1]) / far)


def tester(board: Board, net: str) -> str:
    """The tester a net has a pad on, or nothing."""
    return next((r for r, _ in board.circuit.nets()[net] if board.items[r].part is parts.TESTER), "")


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
        for t in tracks
        if t.start != t.end
        and not any(
            o.layer == t.layer and max(river.to_piece(p, o.start, o.end) for p in (t.start, t.end)) < bends.ON
            for o in lying
        )
    ]


def _at(p: Point) -> str:
    """A place, for a message."""
    return f"({p[0]:.1f}, {p[1]:.1f})"
