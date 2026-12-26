"""Eases the bends of the tracks: a corner sharper than 45 degrees is cut into bends of 45 at most, wherever the copper
beside leaves the room. And, when all is laid, takes the side steps out of the tracks (`straighten`).
"""

import itertools
import math
from collections import defaultdict
from typing import TYPE_CHECKING

import river
from bus import ahead
from lands import land, turned
from layouts import Track

if TYPE_CHECKING:
    from collections.abc import Iterator

    from place import Board
    from river import Point

SHARP = 45.5  # degrees: a bend beyond is cut
CUTS = [2.0 * 0.8**k for k in range(16)]  # mm from a corner to where its cut begins, the longest first
SWEEPS = 12  # a line's cut frees the room for the line beside it
CELL = 1.0  # mm of the grid copper is looked up in
APART = river.CLEARANCE + 0.003  # mm between copper of two nets: KiCad rounds
SHORT = 0.45  # mm: a piece between two bends, up to this, is laid at a slant
ON = 0.005  # mm: a point this close to a track's middle lies on it
REACHED = 0.064  # mm: half a line's width; copper this close to a track's middle joins it
LEFT = 0.05  # mm of a track that stays before its corner is cut
ALIKE = 0.02  # the sine of the angle up to which two pieces run alike
GENTLE = 15.0  # degrees at most that a straight piece bends by where it takes the place of a step aside
KEPT = 0.2  # mm of the piece after such a step that keeps its line
LONGER = 0.05  # mm a way may get longer where one piece at 45 degrees takes the place of a side step
SNAP = 0.025  # mm: ends of a net's tracks this near each other are one place
WIDER = (0.4, 0.3, 0.25, 0.2)  # mm: the widths tried for a supply's track, the widest first
NECK = 0.2  # mm past a pad that a widened track stays as narrow as the pad
PROBE_REACH = 0.75 + river.PROBE_ROOM - APART  # mm from a probe pad's middle that a widened track keeps clear

type Way = tuple[Point, Point]
type Piece = tuple[str, Point, Point, float]  # net, from, to, half its width


def turn(a: Point, p: Point, b: Point) -> float:
    """How many degrees a way bends at p."""
    u, v = (p[0] - a[0], p[1] - a[1]), (b[0] - p[0], b[1] - p[1])
    return abs(math.degrees(math.atan2(u[0] * v[1] - u[1] * v[0], u[0] * v[0] + u[1] * v[1])))


def cut(a: Point, p: Point, b: Point, by: float) -> list[Point]:
    """The points that take a corner's place: along an arc that leaves its legs `by` before it."""
    bend = math.radians(turn(a, p, b))
    count = math.ceil(math.degrees(bend) / SHARP)
    step, radius = bend / count, by / math.tan(bend / 2)
    side = 1.0 if (p[0] - a[0]) * (b[1] - p[1]) - (p[1] - a[1]) * (b[0] - p[0]) > 0 else -1.0
    heading, at, half = math.atan2(p[1] - a[1], p[0] - a[0]), p, radius * math.tan(step / 2)
    at = ahead(p, (math.cos(heading), math.sin(heading)), half - by)
    out: list[Point] = []
    for _ in range(count):
        out.append((round(at[0], 4), round(at[1], 4)))
        heading += side * step
        at = ahead(at, (math.cos(heading), math.sin(heading)), 2 * half)
    return out


def apart(a: Point, b: Point, c: Point, d: Point) -> float:
    """The distance between two straight pieces."""
    e = river.crossing(a, b, c, d)
    if e is not None and river.to_piece(e, a, b) < river.GRID / 100 and river.to_piece(e, c, d) < river.GRID / 100:
        return 0.0
    ends = (river.to_piece(a, c, d), river.to_piece(b, c, d), river.to_piece(c, a, b), river.to_piece(d, a, b))
    return min(ends)


class Copper:
    """The top layer's copper, looked up by place."""

    def __init__(self) -> None:
        """None yet."""
        self.cells: dict[tuple[int, int], set[Piece]] = defaultdict(set)

    @staticmethod
    def near(piece: Piece, by: float) -> Iterator[tuple[int, int]]:
        """The cells within `by` of a piece."""
        (_, a, b, half) = piece
        xs, ys = sorted((a[0], b[0])), sorted((a[1], b[1]))
        by += half
        return itertools.product(
            range(math.floor((xs[0] - by) / CELL), math.floor((xs[1] + by) / CELL) + 1),
            range(math.floor((ys[0] - by) / CELL), math.floor((ys[1] + by) / CELL) + 1),
        )

    def add(self, piece: Piece) -> None:
        """A piece of copper."""
        for c in self.near(piece, 0.0):
            self.cells[c].add(piece)

    def remove(self, piece: Piece) -> None:
        """A piece gone."""
        for c in self.near(piece, 0.0):
            self.cells[c].discard(piece)

    def free(self, piece: Piece) -> bool:
        """Whether a piece keeps its distance from every other net's copper."""
        net, a, b, half = piece
        near = set().union(*(self.cells[c] for c in self.near(piece, APART) if c in self.cells))
        return all(o[0] == net or apart(a, b, o[1], o[2]) >= half + o[3] + APART for o in near)

    def joined(self, piece: Piece, but: set[Track]) -> bool:
        """Whether other copper of its net touches a piece."""
        net, a, b, half = piece
        own = {(t.net, t.start, t.end, t.width / 2) for t in but}
        near = set().union(*(self.cells[c] for c in self.near(piece, 0.0) if c in self.cells)) - own
        return any(o[0] == net and apart(a, b, o[1], o[2]) < half + o[3] for o in near)


def pad(board: Board, ref: str, number: str) -> Iterator[Piece]:
    """The copper of a part's pad: its four edges and its two diagonals."""
    at, item = board.places[ref], board.items[ref]
    net = item.nets.get(number, f"{ref} {number}")
    for q, (x0, y0, x1, y1) in land(item.part.land).copper:
        if q == number:
            corners = [turned(c, at.turn) for c in ((x0, y0), (x1, y0), (x1, y1), (x0, y1))]
            for a, b in itertools.combinations([(at.x + x, at.y + y) for x, y in corners], 2):
                yield net, a, b, 0.0


def copper(board: Board) -> Copper:
    """The top layer's copper: pads, vias, and tracks."""
    found = Copper()
    for ref in board.places:
        for q in dict.fromkeys(q for q, _ in land(board.items[ref].part.land).copper):
            for piece in pad(board, ref, q):
                found.add(piece)
    for via in board.vias:
        found.add((via.net, via.at, via.at, via.size / 2))
    for t in board.tracks:
        if t.layer == "F.Cu":
            found.add((t.net, t.start, t.end, t.width / 2))
    return found


def ease(board: Board, lower: Copper | None = None) -> int:
    """Cuts the board's sharp corners between two tracks: on the top layer, and on the bottom layer too if its
    copper is given (`lower`). How many are left.
    """
    pads = {
        (ref, q): (n, board.places[ref].pad(board.items[ref], q))
        for ref in board.places
        for q, n in board.items[ref].nets.items()
    }
    fixed = {(n, _key(at)) for n, at in pads.values()} | {(v.net, _key(v.at)) for v in board.vias}
    left = 0
    for layer, found in (("F.Cu", copper(board)), ("B.Cu", lower)):
        if found is None:
            continue
        rest = [t for t in board.tracks if t.layer != layer]
        tracks = {t for t in board.tracks if t.layer == layer and math.dist(t.start, t.end) > 0}
        for _ in range(SWEEPS):
            corners = _corners(tracks, fixed)
            if not sum(_cut(found, tracks, *c) or _slant(found, tracks, fixed, *c) for c in corners):
                break
        left += len(_corners(tracks, fixed))
        board.tracks = rest + sorted(tracks, key=lambda t: (t.net, t.start, t.end))
    return left


def _key(p: Point) -> tuple[float, float]:
    """A point as tracks share it."""
    return round(p[0], 3), round(p[1], 3)


def _corners(tracks: set[Track], fixed: set[tuple[str, Point]]) -> list[tuple[Track, Track]]:
    """Where two tracks alone meet, off a pad's middle or a via, at a sharp bend."""
    ends: dict[tuple[str, Point], list[Track]] = defaultdict(list)
    for t in sorted(tracks, key=lambda t: (t.net, t.start, t.end)):
        for p in (t.start, t.end):
            ends[t.net, _key(p)].append(t)
    return [
        (two[0], two[1])
        for at, two in ends.items()
        if len(two) == len({0, 1})
        and at not in fixed
        and _bend(two[0], two[1]) > SHARP
        and two[0].width == two[1].width
    ]


def _legs(s: Track, t: Track) -> tuple[Point, Point, Point]:
    """Two tracks that meet, as a corner: the far end of one, where they meet, the far end of the other."""
    for a, p in ((s.start, s.end), (s.end, s.start)):
        for q, b in ((t.start, t.end), (t.end, t.start)):
            if _key(p) == _key(q):
                return a, p, b
    msg = f"{s} and {t} do not meet"
    raise ValueError(msg)


def _bend(s: Track, t: Track) -> float:
    return turn(*_legs(s, t))


def _slant(copper: Copper, tracks: set[Track], fixed: set[tuple[str, Point]], s: Track, t: Track) -> bool:
    """Lays a short piece between two bends at a slant, from further back on the tracks before and after it; whether
    it could.
    """
    if s not in tracks or t not in tracks:
        return False
    for short, long in ((s, t), (t, s)):
        q, p, a = _legs(short, long)
        after = [o for o in tracks if o.net == s.net and o != short and _key(q) in (_key(o.start), _key(o.end))]
        if math.dist(p, q) > SHORT or len(after) != 1 or (s.net, _key(q)) in fixed or after[0] == long:
            continue
        b = _legs(short, after[0])[2]
        for by in CUTS:
            if by > min(math.dist(a, p), math.dist(q, b)) - LEFT:
                continue
            c, d = (
                ahead(o, ((e[0] - o[0]) / math.dist(o, e), (e[1] - o[1]) / math.dist(o, e)), by)
                for o, e in ((p, a), (q, b))
            )
            if max(turn(a, c, d), turn(c, d, b)) > SHARP:
                continue
            if _swap(copper, tracks, [long, short, after[0]], [a, c, d, b], [(c, p), (p, q), (q, d)]):
                return True
    return False


def _swap(copper: Copper, tracks: set[Track], old: list[Track], points: list[Point], gone: list[Way]) -> bool:
    """Lays a net's tracks through other points, unless other copper is too near or another track of the net joins
    where they are gone; whether it could.
    """
    net, layer, width = old[0].net, old[0].layer, old[0].width
    pieces = [(net, c, d, width / 2) for c, d in itertools.pairwise(points)]
    if any(copper.joined((net, *g, width / 2), set(old)) for g in gone) or not all(map(copper.free, pieces)):
        return False
    for t in old:
        tracks.discard(t)
        copper.remove((t.net, t.start, t.end, t.width / 2))
    for piece in pieces:
        copper.add(piece)
        tracks.add(Track(net, layer, piece[1], piece[2], width))
    return True


def _cut(copper: Copper, tracks: set[Track], s: Track, t: Track) -> bool:
    """Cuts a corner at the longest cut that is free; whether it could."""
    if s not in tracks or t not in tracks:
        return False  # its other end was cut in this sweep
    a, p, b = _legs(s, t)
    for by in CUTS:
        if by > min(math.dist(a, p), math.dist(p, b)) - LEFT:
            continue
        points = [a, *cut(a, p, b, by), b]
        if _swap(copper, tracks, [s, t], points, [(points[1], p), (p, points[-2])]):
            return True
    return False


def straighten(board: Board) -> None:
    """Takes the side steps out of the top layer's tracks, way by way (a way: the pieces of a net from one pad, via,
    or branch to the next). Where two pieces of a way, drawn on, meet at a bend of 45 degrees at most, the two take
    the place of what lies between them, if the way gets no longer, keeps clear of the other copper, and passes
    between no part's pads (`river.add_part`). Two pieces that run alike, side by side, are joined by one piece at 45
    degrees.
    """
    found, walls = copper(board), river.Field()
    for ref in board.places:
        river.add(walls, board, ref)
    # a track whose two ends lie at one place (a corner cut down to nothing) is none
    board.tracks = [t for t in board.tracks if _key(t.start) != _key(t.end)]
    tracks = {t for t in board.tracks if t.layer == "F.Cu"}
    rest = [t for t in board.tracks if t not in tracks]
    pads = [
        (n, board.places[ref].pad(board.items[ref], q))
        for ref in board.places
        for q, n in board.items[ref].nets.items()
    ]
    fixed = {(n, _key(at)) for n, at in pads} | {(v.net, _key(v.at)) for v in board.vias}
    fixed |= {(t.net, _key(p)) for t in rest if t.layer == "F.Cu" for p in (t.start, t.end)}
    while sum(_taut((found, walls), tracks, way) for way in _ways(tracks, fixed)):
        pass
    board.tracks = rest + sorted(tracks, key=lambda t: (t.net, t.start, t.end))


def _ways(tracks: set[Track], fixed: set[tuple[str, Point]]) -> list[list[Track]]:
    """The tracks as ways: each from where a track ends alone, at a pad's middle, a via, or a branch, on to the next
    such place, its tracks in their order.
    """
    ends: dict[tuple[str, Point], list[Track]] = defaultdict(list)
    for t in sorted(tracks, key=lambda t: (t.net, t.start, t.end)):
        for p in (t.start, t.end):
            ends[t.net, _key(p)].append(t)

    def on(t: Track, p: Point) -> Track | None:  # the one track that goes on from a track's end
        two = ends[t.net, _key(p)]
        through = len(two) == len({0, 1}) and (t.net, _key(p)) not in fixed and two[0].width == two[1].width
        return next(o for o in two if o != t) if through else None

    ways: list[list[Track]] = []
    seen: set[Track] = set()
    for t in sorted(tracks, key=lambda t: (t.net, t.start, t.end)):
        for p, q in ((t.start, t.end), (t.end, t.start)):
            if t in seen or on(t, p) is not None:
                continue
            way, at = [t], q
            while (after := on(way[-1], at)) is not None and after not in way:
                at = after.start if _key(after.end) == _key(at) else after.end
                way.append(after)
            seen.update(way)
            ways.append(way)
    return ways


def _taut(room: tuple[Copper, river.Field], tracks: set[Track], way: list[Track]) -> bool:
    """Draws two pieces of a way on to where they meet (`_met`), or joins two that run alike (`_alike`), in place of
    what lies between them: the two furthest apart that allow it, and so on until none does. `room`: the copper and
    the walls it keeps clear of. Whether it did.
    """
    if any(t not in tracks for t in way):
        return False  # a way that shares a branch with one that was drawn anew in this sweep
    done = False
    while len(way) > 1:
        points = [_legs(way[0], way[1])[0], *(_legs(s, t)[1] for s, t in itertools.pairwise(way))]
        points.append(_legs(way[-2], way[-1])[2])
        spans = ((a, a + span) for span in range(len(way) - 1, 0, -1) for a in range(len(way) - span))
        anew = next((w for w in (_anew(room, tracks, way, points, span) for span in spans) if w is not None), None)
        if anew is None:
            break
        way, done = anew, True
    return done


def _anew(
    room: tuple[Copper, river.Field], tracks: set[Track], way: list[Track], points: list[Point], span: tuple[int, int]
) -> list[Track] | None:
    """A way with the pieces from one to another drawn anew, if they can be (`_taut`); None: they can't."""
    (found, walls), (a, b) = room, span
    run, net = points[a : b + 2], way[0].net
    chord = _chord(run)
    if (
        chord is not None
        and walls.clear(chord[1:3], net)
        and _swap(found, tracks, way[a : b + 1], chord, [*_pairs(run[1:-1]), (run[-2], chord[2])])
    ):
        return [
            *way[:a],
            *(Track(net, way[0].layer, p, q, way[0].width) for p, q in itertools.pairwise(chord)),
            *way[b + 1 :],
        ]
    for new, slack in filter(None, (_met(run), _alike(run))):
        if _length(new) - _length(run) > slack:
            continue
        # what goes: the pieces between the two, and what of the two lies beyond their new ends; what comes: the
        # rest of the new pieces
        short = [
            math.dist(run[0], new[1]) < math.dist(run[0], run[1]) - ON,
            math.dist(run[-1], new[-2]) < math.dist(run[-1], run[-2]) - ON,
        ]
        gone = [
            *itertools.pairwise(run[1:-1]),
            *([(new[1], run[1])] if short[0] else []),
            *([(run[-2], new[-2])] if short[1] else []),
        ]
        come = [
            *itertools.pairwise(new[1:-1]),
            *([] if short[0] else [(run[1], new[1])]),
            *([] if short[1] else [(new[-2], run[-2])]),
        ]
        if all(walls.clear([p, q], net) for p, q in come) and _swap(found, tracks, way[a : b + 1], new, gone):
            return [
                *way[:a],
                *(Track(net, way[0].layer, p, q, way[0].width) for p, q in itertools.pairwise(new)),
                *way[b + 1 :],
            ]
    return None


def _length(points: list[Point]) -> float:
    return sum(math.dist(p, q) for p, q in itertools.pairwise(points))


def _met(run: list[Point]) -> tuple[list[Point], float] | None:
    """The first and the last piece of a run of three or more, drawn on to where they meet at a bend of 45 degrees at
    most, each keeping some of its length: the points of the two, and how much longer the way may get (not at all).
    """
    (a0, a1), (b0, b1) = run[:2], run[-2:]
    u, v = _unit(a0, a1), _unit(b0, b1)
    cross, along = u[0] * v[1] - u[1] * v[0], u[0] * v[0] + u[1] * v[1]
    x = river.crossing(a0, a1, b0, b1)
    if (
        len(run) <= len("abc")
        or abs(cross) <= ALIKE
        or x is None
        or math.degrees(math.atan2(abs(cross), along)) > SHARP
    ):
        return None
    before, after = (x[0] - a0[0]) * u[0] + (x[1] - a0[1]) * u[1], (b1[0] - x[0]) * v[0] + (b1[1] - x[1]) * v[1]
    return ([a0, x, b1], 0.0) if min(before, after) >= LEFT else None


def _pairs(points: list[Point]) -> list[Way]:
    return list(itertools.pairwise(points))


def _chord(run: list[Point]) -> list[Point] | None:
    """The first and the last piece of a run of three or more that run alike, a little aside from each other (a step
    aside behind a pad): one straight piece from the first one's end to just before the last one's, if it bends by
    no more than `GENTLE` there. The points; None: no such run, or it is joined so already.
    """
    (a0, a1), (b0, b1) = run[:2], run[-2:]
    u, v = _unit(a0, a1), _unit(b0, b1)
    alike = abs(u[0] * v[1] - u[1] * v[0]) <= ALIKE and u[0] * v[0] + u[1] * v[1] > 0
    if len(run) <= len("abc") or not alike or math.dist(b0, b1) <= KEPT + ON:
        return None  # the last piece, as short as that, is what such a piece has left of it
    d = ahead(b1, v, -KEPT)
    aside = abs((d[0] - a1[0]) * u[1] - (d[1] - a1[1]) * u[0])
    along = (d[0] - a1[0]) * u[0] + (d[1] - a1[1]) * u[1]
    if aside < ON or along < aside / math.tan(math.radians(GENTLE)):
        return None
    return [a0, a1, d, b1]


def _alike(run: list[Point]) -> tuple[list[Point], float] | None:
    """The first and the last piece of a run that run alike: as one piece, if they lie in one line; else, in a run of
    three or more, joined by one piece at 45 degrees about where the pieces between them lie. The points, and how
    much longer the way may get.
    """
    (a0, a1), (b0, b1) = run[:2], run[-2:]
    u, v = _unit(a0, a1), _unit(b0, b1)
    if abs(u[0] * v[1] - u[1] * v[0]) > ALIKE or u[0] * v[0] + u[1] * v[1] < 0:
        return None
    aside = (b0[0] - a0[0]) * u[1] - (b0[1] - a0[1]) * u[0]  # how far the last piece lies beside the first
    if abs(aside) < ON:
        return [a0, b1], ON
    middle = ((a1[0] + b0[0]) / 2, (a1[1] + b0[1]) / 2)
    start = (middle[0] - a0[0]) * u[0] + (middle[1] - a0[1]) * u[1] - abs(aside) / 2
    c = ahead(a0, u, start)
    d = ahead(ahead(c, u, abs(aside)), (u[1], -u[0]), aside)
    if len(run) <= len("abc") or start < LEFT or (b1[0] - d[0]) * v[0] + (b1[1] - d[1]) * v[1] < LEFT:
        return None
    if len(run) == len("abcd") and math.dist(a1, c) < ON and math.dist(b0, d) < ON:
        return None  # joined so already
    return [a0, c, d, b1], LONGER


def widen(board: Board, nets: set[str]) -> None:
    """Makes each top layer track of some nets (the supplies') as wide as it can be of `WIDER` and still keep its
    distance from the other nets' copper, and a probe's room from a bare pad to probe at (`river.PROBE_ROOM`). Where
    it ends in a pad it is no wider than the pad until it has left it by `NECK`: beside the pad lies the next pin.
    """
    found = copper(board)
    pads: dict[str, list[tuple[Point, float, float]]] = defaultdict(list)  # per net: middle, width, and reach
    for ref, at in board.places.items():
        item = board.items[ref]
        if not item.part.stock:
            for q, net in item.nets.items():
                found.add((net, at.pad(item, q), at.pad(item, q), PROBE_REACH))
        for q, (x0, y0, x1, y1) in land(item.part.land).copper:
            if q in item.nets:
                x, y = turned(((x0 + x1) / 2, (y0 + y1) / 2), at.turn)
                sides = sorted((x1 - x0, y1 - y0))
                pads[item.nets[q]].append(((at.x + x, at.y + y), sides[0], sides[1] / 2))
    tracks = []
    for t in board.tracks:
        if t.layer != "F.Cu" or t.net not in nets:
            tracks.append(t)
            continue
        found.remove((t.net, t.start, t.end, t.width / 2))
        for start, end, most in _necks(t, pads[t.net]):
            fits = (w for w in WIDER if t.width < w <= most and found.free((t.net, start, end, w / 2)))
            piece = Track(t.net, t.layer, start, end, next(fits, t.width))
            found.add((t.net, start, end, piece.width / 2))
            tracks.append(piece)
    board.tracks = tracks


def _necks(t: Track, pads: list[tuple[Point, float, float]]) -> list[tuple[Point, Point, float]]:
    """A track in pieces, each with the width it may have at most: the piece out of a pad of its net that an end
    lies in, as far as `NECK` past the pad, is no wider than the pad; the rest as wide as it fits.
    """
    length = math.dist(t.start, t.end)

    def neck(end: Point) -> tuple[float, float] | None:  # how far the neck reaches from an end, and its width
        inside = [(reach + NECK, width) for at, width, reach in pads if math.dist(end, at) <= reach]
        return min(inside, key=lambda n: n[1]) if inside else None

    first, last = neck(t.start), neck(t.end)
    cuts = [0.0, *([first[0]] if first else []), *([length - last[0]] if last else []), length]
    if cuts != sorted(cuts) or min(b - a for a, b in itertools.pairwise(cuts)) < LEFT:
        most = min(n[1] for n in (first, last) if n)  # too short for a neck and a wide piece: all of it a neck
        return [(t.start, t.end, most)]
    points = [ahead(t.start, _unit(t.start, t.end), s) for s in cuts[1:-1]]
    ends = [t.start, *points, t.end]
    widths = [*([first[1]] if first else []), math.inf, *([last[1]] if last else [])]
    return [(a, b, most) for (a, b), most in zip(itertools.pairwise(ends), widths, strict=True)]


def snap(board: Board) -> None:
    """Makes one place of the ends of a net's tracks that lie within `SNAP` of each other on a layer: a pad's middle
    or a via where one is among them, else the first. A track left with no length goes, and so does a second one
    between the same two places.
    """
    fixed = {
        (n, _key(board.places[r].pad(board.items[r], q))) for r in board.places for q, n in board.items[r].nets.items()
    }
    fixed |= {(v.net, _key(v.at)) for v in board.vias}
    ends: dict[tuple[str, str], list[Point]] = defaultdict(list)
    for t in board.tracks:
        ends[t.net, t.layer] += [t.start, t.end]
    to: dict[tuple[str, str, Point], Point] = {}
    for (net, layer), points in ends.items():
        heads: list[Point] = []
        for p in sorted(set(points), key=lambda p: ((net, _key(p)) not in fixed, p)):
            head = next((h for h in heads if math.dist(h, p) <= SNAP), None)
            if head is None:
                heads.append(p)
            to[net, layer, p] = head or p
    seen: set[tuple[str, str, Point, Point, float]] = set()
    tracks = []
    for t in board.tracks:
        a, b = to[t.net, t.layer, t.start], to[t.net, t.layer, t.end]
        key = (t.net, t.layer, min(a, b), max(a, b), t.width)
        if a != b and key not in seen:
            seen.add(key)
            tracks.append(t if (a, b) == (t.start, t.end) else Track(t.net, t.layer, a, b, t.width))
    board.tracks = tracks


def trim(board: Board) -> None:
    """Shortens each top layer track whose end joins nothing to where the last copper of its net joins it: a layout's
    lead that the line left earlier. A lead that nothing joins but the pad it sets out from goes altogether.
    """
    found = copper(board)
    todo = [t for t in board.tracks if t.layer == "F.Cu"]
    while todo:
        t = todo.pop()
        if t not in board.tracks:
            continue  # it was queued twice, and is gone
        whole = (t.net, t.start, t.end, t.width / 2)
        found.remove(whole)
        others = [o for o in set().union(*(found.cells[c] for c in Copper.near(whole, 0.0))) if o[0] == t.net]
        joined = [o for o in others if apart(t.start, t.end, o[1], o[2]) <= t.width / 2 + o[3]]
        new: Track | None = t
        if any(
            max(river.to_piece(t.start, o[1], o[2]), river.to_piece(t.end, o[1], o[2])) < ON and o[3] for o in joined
        ):
            board.tracks.remove(t)  # it lies on another whole
            continue
        for a, b in ((t.start, t.end), (t.end, t.start)):
            if not any(river.to_piece(b, o[1], o[2]) <= max(o[3], ON) for o in joined):
                # the pad it sets out from the middle of (its diagonals cross there) holds no piece of it
                own = {p for o in joined if not o[3] and river.to_piece(a, o[1], o[2]) < ON for p in o[1:3]}
                far = max((_along(a, b, o) for o in joined if o[3] or not {o[1], o[2]} <= own), default=0.0)
                length = math.dist(a, b)
                new = None if far <= 0 else Track(t.net, t.layer, a, ahead(a, _unit(a, b), min(far, length)), t.width)
                break
        if new is t:
            found.add(whole)
            continue
        board.tracks.remove(t)
        if new is not None:
            board.tracks.append(new)
            found.add((new.net, new.start, new.end, new.width / 2))
        # what it joined may end in nothing now
        todo += [o for o in board.tracks if o.layer == "F.Cu" and (o.net, o.start, o.end, o.width / 2) in joined]


def _unit(a: Point, b: Point) -> Point:
    """Which way b lies from a."""
    length = math.dist(a, b)
    return (b[0] - a[0]) / length, (b[1] - a[1]) / length


def _along(a: Point, b: Point, o: Piece) -> float:
    """How far from a, towards b, a piece of copper joins the way between them last."""
    u = _unit(a, b)
    places = [(p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1] for p in o[1:3] if river.to_piece(p, a, b) <= REACHED + o[3]]
    cross = river.crossing(a, b, o[1], o[2])
    if cross is not None and river.to_piece(cross, o[1], o[2]) <= REACHED:
        places.append((cross[0] - a[0]) * u[0] + (cross[1] - a[1]) * u[1])
    return max((p for p in places if p <= math.dist(a, b) + REACHED), default=0.0)
