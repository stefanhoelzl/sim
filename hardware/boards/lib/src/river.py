"""The field the lines between the target and the testers are laid in, on the top layer, and the search for a line's
way, the shortest (`place.py` lays each tester's lines in it one by one, with the room `room.py` keeps for the lines
still to come).
"""

import heapq
import itertools
import math
from array import array
from dataclasses import dataclass
from typing import TYPE_CHECKING

from lands import Box, land, turned
from layouts import Track, Via
from schematic import TRACKS

if TYPE_CHECKING:
    from collections.abc import Callable, Iterator

    from circuit import Item
    from place import Board

GRID = 0.05  # mm between the points a line may pass
WIDTH = TRACKS["track_width"]
CLEARANCE = TRACKS["clearance"]
REACH = CLEARANCE + WIDTH / 2 + 0.01  # from other copper to a line's middle; the grid steps, KiCad's check verifies
PROBE_ROOM = 0.5  # mm round a bare pad to probe at that other nets' copper keeps free, for the probe's tip
EDGE = 50.0  # mm from the middle to the board's edge
BORDER = 0.2  # mm from the board's edge to copper (schematic.FAB)
ROOM = 15.0  # mm round a line's two ends that its search may use
GREEDY = 2.0  # how much the search trusts the straight way: more than exact, so it looks at far fewer points
STEPS = ((1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1))
LOOKS = 60_000  # points a search looks at before it gives up: a way that exists is found in far fewer
GUIDED = 20  # times as many for a guided search, which knows the way round and only has to follow it
PATIENT = 10  # times as many for a line among the room kept for others (`join`): its way round them is long
PULL = 400  # points ahead a way is pulled straight over
PITCH = WIDTH + CLEARANCE + GRID  # mm between the middles of two lines side by side (a grid step of room)
OWN = REACH + WIDTH / 2  # mm from a line's middle that no other line's middle comes
STRAIGHT = math.ceil(OWN / GRID)  # points from a line's middle to the next line's, along the grid
SLANT = math.ceil(OWN * math.sqrt(2) / GRID) + 1  # and slantwise, where a line needs the points beside its steps too
VIA_SIZE, VIA_DRILL = TRACKS["via_diameter"], TRACKS["via_drill"]
STRIDE = 4  # points a step on both layers goes: a quarter of the points to look at
BELOW = 4.0  # times what a millimetre of track costs on the bottom layer, against one on the top
VIA_COST = 15.0  # mm of track a change of layer is worth: a way comes up between two crossings over 10 mm apart
ROOM_BOTH = 30.0  # mm round its ends that a search on both layers may use
BEND = 1.0  # what a 45 degree bend costs, in steps
SHARPEST = 2  # eighths of a turn: no bend sharper than a right angle
LARGE = 40  # a part with more pins is a chip with vias under it, near its pads
INSIDE = 0.5  # mm: such a chip's middle is closed up to this short of its pads' middles
FREE, WALL = 0, -1

type Point = tuple[float, float]


class Field:
    """The board's points a line may pass: each free, owned by one net (its copper and the room round it), or a wall."""

    def __init__(self, layer: str = "F.Cu") -> None:
        """An empty board."""
        self.layer = layer
        self.n = round(2 * EDGE / GRID) + 1
        self.owner = array("i", [FREE]) * (self.n * self.n)
        self.copper = bytearray(self.n * self.n)  # a net's copper itself: its own, whatever comes near
        self.shut = bytearray(self.n * self.n)  # points kept, for a while, for lines still to come
        self.pads = bytearray(self.n * self.n)  # points where a via would lie on a pad, whose solder would run into it
        self.nets: dict[str, int] = {}
        band = math.ceil((BORDER + WIDTH / 2) / GRID)
        for k in range(self.n):  # the board's edge, and the copper's room from it
            for w in range(band + 1):
                for c in (w * self.n + k, (self.n - 1 - w) * self.n + k, k * self.n + w, k * self.n + self.n - 1 - w):
                    self.owner[c] = WALL

    def cell(self, at: Point) -> int:
        """The point nearest a place."""
        i, j = (min(max(round((v + EDGE) / GRID), 1), self.n - 2) for v in at)
        return j * self.n + i

    def at(self, cell: int) -> Point:
        """A point's place."""
        return round(cell % self.n * GRID - EDGE, 4), round(cell // self.n * GRID - EDGE, 4)

    def mark(self, box: Box, reach: float, distance: Callable[[Point], float], net: str, core: float = 0.0) -> None:
        """Gives the points within `reach` of a shape (`distance` measures to it, less than 0 inside) to a net; a point
        two nets claim is a wall, unless it is one's copper (at most `core` from the shape: so deep inside a pad that a
        line's own width stays on it). No net: a wall.
        """
        me = self.nets.setdefault(net, len(self.nets) + 1) if net else WALL
        i0, j0 = (max(1, math.floor((v - reach + EDGE) / GRID)) for v in box[:2])
        i1, j1 = (min(self.n - 2, math.ceil((v + reach + EDGE) / GRID)) for v in box[2:])
        for j in range(j0, j1 + 1):
            for i in range(i0, i1 + 1):
                c = j * self.n + i
                if self.copper[c]:
                    continue
                d = distance(self.at(c))
                if d <= core and net:
                    self.owner[c], self.copper[c] = me, 1
                elif d < reach and self.owner[c] not in (me, WALL):
                    self.owner[c] = me if self.owner[c] == FREE else WALL

    def box(self, box: Box, reach: float, net: str) -> None:
        """A rectangle of copper."""

        def distance(p: Point) -> float:
            return _to_box(p, box)

        self.mark(box, reach, distance, net, -WIDTH / 2)

    def turned_box(self, at: tuple[float, float, float], box: Box, reach: float, net: str) -> None:
        """A rectangle of copper in a part's own frame, the part at `at` (x, y, turn)."""
        corners = [turned(c, at[2]) for c in ((box[0], box[1]), (box[2], box[1]), (box[0], box[3]), (box[2], box[3]))]
        xs, ys = [at[0] + c[0] for c in corners], [at[1] + c[1] for c in corners]

        def distance(p: Point) -> float:
            return _to_box(turned((p[0] - at[0], p[1] - at[1]), -at[2]), box)

        self.mark((min(xs), min(ys), max(xs), max(ys)), reach, distance, net, -WIDTH / 2)

    def pad(self, at: tuple[float, float, float], box: Box) -> None:
        """A pad, as a rectangle in its part's own frame, the part at `at` (x, y, turn): no new via lies on it."""
        corners = [turned(c, at[2]) for c in ((box[0], box[1]), (box[2], box[1]), (box[0], box[3]), (box[2], box[3]))]
        reach = VIA_SIZE / 2
        low = [at[k] + min(c[k] for c in corners) - reach for k in (0, 1)]
        high = [at[k] + max(c[k] for c in corners) + reach for k in (0, 1)]
        i0, j0 = (max(1, math.floor((v + EDGE) / GRID)) for v in low)
        i1, j1 = (min(self.n - 2, math.ceil((v + EDGE) / GRID)) for v in high)
        for j in range(j0, j1 + 1):
            for i in range(i0, i1 + 1):
                x, y = self.at(j * self.n + i)
                if _to_box(turned((x - at[0], y - at[1]), -at[2]), box) < reach:
                    self.pads[j * self.n + i] = 1

    def piece(self, a: Point, b: Point, reach: float, net: str) -> None:
        """A straight piece of copper, marked in short pieces so that a long diagonal costs no more than its length."""
        steps = math.ceil(math.dist(a, b) / reach) or 1
        for k in range(steps):
            s = (a[0] + (b[0] - a[0]) * k / steps, a[1] + (b[1] - a[1]) * k / steps)
            e = (a[0] + (b[0] - a[0]) * (k + 1) / steps, a[1] + (b[1] - a[1]) * (k + 1) / steps)
            box = (min(s[0], e[0]), min(s[1], e[1]), max(s[0], e[0]), max(s[1], e[1]))
            self.mark(
                box, reach, lambda p, s=s, e=e: to_piece(p, s, e), net, GRID / math.sqrt(2)
            )  # a line off the grid

    def way(  # noqa: PLR0913
        self, net: str, start: Point, end: Point, *, guided: bool = False, heading: int = -1, on_grid: bool = False
    ) -> list[Point] | None:
        """The shortest way between two points of a net, in steps of 45 degrees with few bends; None: there is none.
        `heading` is the step (`STEPS`) the way sets out along, turning from it as from any other step. Its steps are
        pulled straight at any angle; or (`on_grid`, for a line among the room kept for others) it keeps to the
        grid's points in pieces of 45 degrees, so that the next line lies beside it at the grid's own spacing, and
        its search looks at `PATIENT` times as many points.
        """
        me = self.nets.setdefault(net, len(self.nets) + 1)
        first, last = self.cell(start), self.cell(end)
        low = [(min(a, b) - ROOM + EDGE) / GRID for a, b in zip(start, end, strict=True)]
        high = [(max(a, b) + ROOM + EDGE) / GRID for a, b in zip(start, end, strict=True)]
        # a way round: the steps left to the end, counted backwards from it, show the search the way
        steps = self._steps(me, last, low, high) if guided else None
        if steps is not None and first not in steps:
            return None

        def guess(c: int) -> float:
            return self._left(c, last, steps)

        # one state per point: the way it came in from decides a bend's cost, which keeps the search small
        costs = {first: 0.0}
        came: dict[int, tuple[int, int]] = {first: (first, heading)}
        queue = [(guess(first), 0.0, first)]
        for _ in range(LOOKS * (GUIDED if guided else 1) * (PATIENT if on_grid else 1)):
            if not queue:
                break
            _, cost, c = heapq.heappop(queue)
            if c == last:
                return self._back(came, me, (start, end), heading if on_grid else None)
            if costs[c] < cost:
                continue
            for n, e, far, bend in self._ahead(me, c, came[c][1], (low, high)):
                step = cost + far + bend
                if step < costs.get(n, math.inf):
                    costs[n] = step
                    came[n] = (c, e)
                    heapq.heappush(queue, (step + guess(n), step, n))
        return None

    def _left(self, c: int, last: int, steps: dict[int, int] | None) -> float:
        """About how far a point lies from a search's end: straight, or by the steps counted back from the end."""
        if steps is not None:
            return GREEDY * steps.get(c, math.inf)
        dx, dy = abs(c % self.n - last % self.n), abs(c // self.n - last // self.n)
        return GREEDY * (max(dx, dy) + (math.sqrt(2) - 1) * min(dx, dy))

    def _back(
        self, came: dict[int, tuple[int, int]], me: int, ends: tuple[Point, Point], heading: int | None
    ) -> list[Point]:
        """The way a search found, from its end back to its start: pulled straight at any angle, or (a `heading`
        given: the way it set out along) kept to the grid's points.
        """
        cells = [self.cell(ends[1])]
        while came[cells[-1]][0] != cells[-1]:
            cells.append(came[cells[-1]][0])
        cells = self.straightened(cells[::-1], me) if heading is None else self._tighten(cells[::-1], me, heading)
        return corners([ends[0], *map(self.at, cells[1:-1]), ends[1]])

    def _ahead(
        self, me: int, c: int, d: int, box: tuple[list[float], list[float]]
    ) -> Iterator[tuple[int, int, float, float]]:
        """The points next to a point that a net's way may go on to after step `d`, within a box: each with its
        step, how far it is, and what its bend costs.
        """
        (x0, y0), (x1, y1) = box
        x, y = c % self.n, c // self.n
        for e, (sx, sy) in enumerate(STEPS):
            turn = 0 if d < 0 else min((e - d) % 8, (d - e) % 8)
            inside = x0 <= x + sx <= x1 and y0 <= y + sy <= y1
            n = (y + sy) * self.n + x + sx
            if turn > SHARPEST or not inside or not self.is_open(n, me):
                continue
            if sx and sy and not (self.is_open(c + sx, me) and self.is_open(c + sy * self.n, me)):
                continue
            yield n, e, math.sqrt(2) if sx and sy else 1.0, BEND * turn * turn

    def straightened(self, cells: list[int], me: int) -> list[int]:
        """A way with its steps pulled straight: from each corner, as far along as one straight piece, at any angle,
        still keeps to free points.
        """
        out = [cells[0]]
        k = 0
        while k < len(cells) - 1:
            best = k + 1
            for j in range(min(len(cells) - 1, k + PULL), k + 1, -1):
                if self._direct(cells[k], cells[j], me):
                    out.append(cells[j])
                    best = j
                    break
            else:
                out.append(cells[best])
            k = best
        return out

    def _tighten(self, cells: list[int], me: int, heading: int) -> list[int]:
        """A way with its steps pulled tight, on the grid's points still: from each corner, as far along as one
        straight piece and one slanted one, either first, keep to free points and bend no sharper than a right angle.
        """
        out: list[int] = [cells[0]]
        k, d = 0, heading
        while k < len(cells) - 1:
            for j in range(min(len(cells) - 1, k + PULL), k, -1):
                after = self._step(cells[j], cells[j + 1]) if j + 1 < len(cells) else -1
                link = self._link((cells[k], cells[j]), me, (d, after))
                if link is not None:
                    out += [link[0], cells[j]]
                    k, d = j, link[1]
                    break
            else:  # not even the next point: the search's own step stays
                d = self._step(cells[k], cells[k + 1])
                out.append(cells[k + 1])
                k += 1
        return out

    def _step(self, a: int, b: int) -> int:
        """The step (`STEPS`) that leads from a point towards another."""
        dx, dy = b % self.n - a % self.n, b // self.n - a // self.n
        return STEPS.index(((dx > 0) - (dx < 0), (dy > 0) - (dy < 0)))

    def _link(self, ends: tuple[int, int], me: int, steps: tuple[int, int]) -> tuple[int, int] | None:
        """The way between two points in one slanted piece and one straight one, whichever first bends less: its
        corner and its last step, if it keeps to free points and bends no sharper than a right angle where it joins
        the steps before and after it (`steps`; -1: none). None: neither does.
        """
        a, b = ends
        dx, dy = b % self.n - a % self.n, b // self.n - a // self.n
        sx, sy = (dx > 0) - (dx < 0), (dy > 0) - (dy < 0)
        slant = (min(abs(dx), abs(dy)), (sx, sy))
        straight = (abs(abs(dx) - abs(dy)), (sx, 0) if abs(dx) > abs(dy) else (0, sy))
        found = []
        for pieces in ((slant, straight), (straight, slant)):
            walk = [(STEPS.index(step), step) for count, step in pieces for _ in range(count)]
            bends = [steps[0], *(e for e, _ in walk), steps[1]]
            turns = [min((p - q) % 8, (q - p) % 8) for p, q in itertools.pairwise(bends) if p >= 0 and q >= 0]
            if max(turns, default=0) > SHARPEST:
                continue
            c, corner = a, a
            for k, (_, (tx, ty)) in enumerate(walk):
                n = c + ty * self.n + tx
                if not self.is_open(n, me) or (
                    tx and ty and not (self.is_open(c + tx, me) and self.is_open(c + ty * self.n, me))
                ):
                    break
                c = n
                if k + 1 == pieces[0][0]:
                    corner = c
            else:
                found.append((sum(t * t for t in turns), corner, walk[-1][0]))
        return min(found)[1:] if found else None

    def _direct(self, a: int, b: int, me: int) -> bool:
        """Whether the straight way from a to b, at any angle, is free, and the room beside it."""
        (ax, ay), (bx, by) = self.at(a), self.at(b)
        steps = max(1, math.ceil(math.dist((ax, ay), (bx, by)) / (GRID / 2)))
        for k in range(steps + 1):
            c = self.cell((ax + (bx - ax) * k / steps, ay + (by - ay) * k / steps))
            if c not in (a, b) and not all(self.is_open(c + o, me) for o in (0, 1, -1, self.n, -self.n)):
                return False
        return True

    def clear(self, way: list[Point], net: str) -> bool:
        """Whether a way at any angle keeps to points a net may pass."""
        me = self.nets.setdefault(net, len(self.nets) + 1)
        for a, b in itertools.pairwise(way):
            steps = max(1, math.ceil(math.dist(a, b) / (GRID / 2)))
            for k in range(steps + 1):
                p = (a[0] + (b[0] - a[0]) * k / steps, a[1] + (b[1] - a[1]) * k / steps)
                if not self.is_open(self.cell(p), me):
                    return False
        return True

    def _steps(self, me: int, last: int, low: list[float], high: list[float]) -> dict[int, int]:
        """The steps from each point a net may pass to the end, within the search's box, as the search takes them: a
        slanted one only where the two points beside it are free too.
        """
        steps: dict[int, int] = {last: 0}
        ring = [last]
        while ring:
            nxt = []
            for c in ring:
                x, y = c % self.n, c // self.n
                for sx, sy in STEPS:
                    n = (y + sy) * self.n + x + sx
                    if (
                        n not in steps
                        and low[0] <= x + sx <= high[0]
                        and low[1] <= y + sy <= high[1]
                        and self.is_open(n, me)
                        and not (sx and sy and not (self.is_open(c + sx, me) and self.is_open(c + sy * self.n, me)))
                    ):
                        steps[n] = steps[c] + 1
                        nxt.append(n)
            ring = nxt
        return steps

    def is_open(self, cell: int, me: int) -> bool:
        """Whether a net may pass a point."""
        owner = self.owner[cell]
        return owner == me or (owner == FREE and not self.shut[cell])

    def keep(self, boxes: list[Box]) -> None:
        """Keeps some boxes, and only them, for lines still to come: no search passes them."""
        self.shut = bytearray(self.n * self.n)
        for box in boxes:
            i0, j0, i1, j1 = (min(max(round((v + EDGE) / GRID), 0), self.n - 1) for v in box)
            for j in range(j0, j1 + 1):
                self.shut[j * self.n + i0 : j * self.n + i1 + 1] = b"\1" * (i1 + 1 - i0)


def step_along(way: Point) -> int:
    """The step (`STEPS`) nearest a direction."""
    return max(range(len(STEPS)), key=lambda e: (STEPS[e][0] * way[0] + STEPS[e][1] * way[1]) / math.hypot(*STEPS[e]))


def on_grid(at: Point, step: int) -> Point:
    """The point of the grid nearest a place, as a line that goes on from there along a step takes it: for a slanted
    step the nearest slanted row first, then the nearest point on that.
    """
    sx, sy = STEPS[step]
    if not (sx and sy):
        return round(round(at[0] / GRID) * GRID, 4), round(round(at[1] / GRID) * GRID, 4)
    across, along = (at[0] * sy - at[1] * sx) / GRID, (at[0] * sx + at[1] * sy) / GRID
    row = round(across)
    spot = 2 * round((along - row % 2) / 2) + row % 2  # the grid's points on a slanted row lie two steps apart
    x, y = (spot * sx + row * sy) / 2, (spot * sy - row * sx) / 2
    return round(x * GRID, 4), round(y * GRID, 4)


def crossing(a: Point, b: Point, c: Point, d: Point) -> Point | None:
    """Where the straight lines through a, b and c, d meet; None: they run alike."""
    r, s = (b[0] - a[0], b[1] - a[1]), (d[0] - c[0], d[1] - c[1])
    cross = r[0] * s[1] - r[1] * s[0]
    if abs(cross) < 1e-9:  # noqa: PLR2004
        return None
    u = ((c[0] - a[0]) * s[1] - (c[1] - a[1]) * s[0]) / cross
    return a[0] + u * r[0], a[1] + u * r[1]


def offset(line: list[Point], by: float) -> list[Point]:
    """A line moved sideways by a distance (to its left, as y runs downwards, for a positive one), its corners
    where the moved pieces meet.
    """
    pieces = []
    for a, b in itertools.pairwise(line):
        length = math.dist(a, b) or 1.0
        nx, ny = (b[1] - a[1]) / length * by, -(b[0] - a[0]) / length * by
        pieces.append(((a[0] + nx, a[1] + ny), (b[0] + nx, b[1] + ny)))
    out = [pieces[0][0]]
    for (a, b), (c, d) in itertools.pairwise(pieces):
        out.append(crossing(a, b, c, d) or b)
    out.append(pieces[-1][1])
    return out


def _to_box(p: Point, box: Box) -> float:
    """A point's distance to a rectangle; inside, less than 0 by how deep."""
    dx, dy = max(box[0] - p[0], 0, p[0] - box[2]), max(box[1] - p[1], 0, p[1] - box[3])
    if dx or dy:
        return math.hypot(dx, dy)
    return -min(p[0] - box[0], box[2] - p[0], p[1] - box[1], box[3] - p[1])


def to_piece(p: Point, a: Point, b: Point) -> float:
    """A point's distance to a straight piece."""
    dx, dy = b[0] - a[0], b[1] - a[1]
    length = dx * dx + dy * dy
    t = 0.0 if not length else min(max(((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length, 0.0), 1.0)
    return math.hypot(p[0] - a[0] - t * dx, p[1] - a[1] - t * dy)


def corners(points: list[Point]) -> list[Point]:
    """A way's corners: the points where it bends."""
    out = [points[0]]
    for a, b in itertools.pairwise(points[1:]):
        o = out[-1]
        if abs((a[0] - o[0]) * (b[1] - a[1]) - (a[1] - o[1]) * (b[0] - a[0])) > 1e-9:  # noqa: PLR2004
            out.append(a)
    out.append(points[-1])
    return out


def add(field: Field, board: Board, ref: str, *, open_middle: bool = False) -> None:
    """A placed part's copper into the field (`add_part`)."""
    place = board.places[ref]
    add_part(field, board.items[ref], (place.x, place.y, place.turn), open_middle=open_middle)


def add_part(field: Field, item: Item, at: tuple[float, float, float], *, open_middle: bool = False) -> None:
    """A part's copper into the field, the part at a place (x, y, turn), and as walls what no line passes: the
    ground between the middles of a part's pads (a large chip's middle only so far as it leaves the vias under it
    their room; not at all with `open_middle`, for a rail that joins its pins under the chip), and what lies under
    a part that is pegged to the board (a socket).
    """
    shape = land(item.part.land)
    # a pad the fab places nothing on is one to probe at: a line keeps the room of a probe's tip from it
    reach = REACH if item.part.stock else PROBE_ROOM + WIDTH / 2
    for number, box in shape.copper if field.layer == "F.Cu" else shape.below:
        field.turned_box(at, box, reach, item.nets.get(number, "") if number else "hole")
    if field.layer == "F.Cu" and len(shape.pads) > 1 and not open_middle:
        xs, ys = sorted(x for x, _ in shape.pads.values()), sorted(y for _, y in shape.pads.values())
        inset, reach = (2 * INSIDE, INSIDE) if len(item.part.pins) > LARGE else (0.0, GRID)
        field.turned_box(at, (xs[0] + inset, ys[0] + inset, xs[-1] - inset, ys[-1] - inset), reach, "")
    if field.layer == "F.Cu" and any(not number for number, _ in shape.below):
        field.turned_box(at, shape.court, 0.0, "")


def add_pads(field: Field, board: Board, ref: str) -> None:
    """A placed part's pads into the field as the places where no new via may lie (`Field.pad`)."""
    place = board.places[ref]
    for _, box in land(board.items[ref].part.land).copper:
        field.pad((place.x, place.y, place.turn), box)


def add_copper(field: Field, tracks: list[Track], vias: list[Via]) -> None:
    """Tracks and vias into the field (a via reaches every layer)."""
    for t in tracks:
        if t.layer == field.layer:
            field.piece(t.start, t.end, REACH + t.width / 2, t.net)
    for v in vias:
        field.box((*v.at, *v.at), REACH + v.size / 2, v.net)


def room(field: Field, at: Point, radius: float, net: str) -> bool:
    """Whether a net's copper reaching `radius` round a place keeps its distance from the others'."""
    reach = math.ceil((radius - WIDTH / 2) / GRID)
    me, c = field.nets.setdefault(net, len(field.nets) + 1), field.cell(at)
    steps = range(-reach, reach + 1)
    return all(
        field.is_open(c + dy * field.n + dx, me) for dx in steps for dy in steps if dx * dx + dy * dy <= reach * reach
    )


def lay(field: Field, net: str, start: Point, end: Point) -> list[Track] | None:
    """A line's track between two points, the shortest way, into the field; None: no way."""
    corners_ = field.way(net, start, end) or field.way(net, start, end, guided=True)
    return None if corners_ is None else draw(field, net, corners_)


def join(field: Field, net: str, leaves: tuple[Point, Point], end: Point, lying: list[Track]) -> list[Track] | None:
    """A line's track from where it leaves its tester (`leaves`: the place, and which way is out there) the shortest
    way to its pin at the target (`end`), into the field: only as far as where it meets the copper of its net that
    lies there already (its circuit's line, or its own way out of the pin), which it follows from there. None: no way.
    """
    start, out = leaves
    heading = step_along(out)
    corners_ = field.way(net, start, end, heading=heading, on_grid=True) or field.way(
        net, start, end, guided=True, heading=heading, on_grid=True
    )
    return None if corners_ is None else draw(field, net, until(corners_, lying))


def until(way: list[Point], lying: list[Track]) -> list[Point]:
    """A way as far as where it first comes onto one of some tracks, and from there straight onto that track's
    middle.
    """
    for k, (a, b) in enumerate(itertools.pairwise(way)):
        steps = max(1, math.ceil(math.dist(a, b) / (GRID / 2)))
        for s in range(steps + 1):
            p = (a[0] + (b[0] - a[0]) * s / steps, a[1] + (b[1] - a[1]) * s / steps)
            near = min(lying, key=lambda t, p=p: to_piece(p, t.start, t.end), default=None)
            if near is not None and to_piece(p, near.start, near.end) <= REACH + WIDTH / 2:
                dx, dy = near.end[0] - near.start[0], near.end[1] - near.start[1]
                length = dx * dx + dy * dy
                t = ((p[0] - near.start[0]) * dx + (p[1] - near.start[1]) * dy) / length if length else 0.0
                t = min(max(t, 0.0), 1.0)
                return corners([*way[: k + 1], p, (near.start[0] + t * dx, near.start[1] + t * dy)])
    return way


def draw(field: Field, net: str, way: list[Point]) -> list[Track]:
    """A way as tracks, into the field."""
    tracks = [Track(net, field.layer, a, b, WIDTH) for a, b in itertools.pairwise(way)]
    add_copper(field, tracks, [])
    return tracks


@dataclass(frozen=True)
class Hops:
    """How a way on both layers uses the bottom layer: how many mm it runs there at a stretch at most, under other
    copper; and whether it stays there (a line that runs on the bottom layer: the top layer costs it as much more
    as the bottom layer costs another).
    """

    most: float = math.inf
    stay: bool = False


def lay_both(
    fields: tuple[Field, Field],
    net: str,
    ends: tuple[tuple[Point, set[int]], tuple[Point, set[int]]],
    holes: list[Via],
    hops: Hops | None = None,
) -> tuple[list[Track], list[Via]] | None:
    """A line between two points on the top layer (`fields`: the top, the bottom), with hops under other copper on
    the bottom layer (`hops`), the cheapest way: a millimetre there costs `BELOW` times as much, a change of layer
    `VIA_COST` mm. Each of the two `ends` with the layers it may lie on (0: the bottom, 1: the top). `holes` are the
    vias that are there: a new one keeps away from them and joins them, and at one the net has already the way
    changes layers with no new one, at no cost. Its tracks and its new vias, into both fields; None: no way.
    """
    return _Both(fields, net, ends, holes, hops or Hops()).lay()


class _Both:
    """The search for a way on both layers (`lay_both`)."""

    def __init__(
        self,
        fields: tuple[Field, Field],
        net: str,
        ends: tuple[tuple[Point, set[int]], tuple[Point, set[int]]],
        holes: list[Via],
        hops: Hops,
    ) -> None:
        """The search's ground: the fields, the net's number in each, the ends, and the box it stays in."""
        top, bottom = fields
        self.top, self.bottom, self.fields = top, bottom, (bottom, top)
        self.net, self.holes, self.hops = net, holes, hops
        (self.start, self.from_layers), (self.end, self.to_layers) = ends
        self.price = (1.0, BELOW) if hops.stay else (BELOW, 1.0)
        self.me = [f.nets.setdefault(net, len(f.nets) + 1) for f in self.fields]
        self.first, self.last = bottom.cell(self.start), bottom.cell(self.end)
        low = [(min(a, b) - ROOM_BOTH + EDGE) / GRID for a, b in zip(self.start, self.end, strict=True)]
        high = [(max(a, b) + ROOM_BOTH + EDGE) / GRID for a, b in zip(self.start, self.end, strict=True)]
        self.box = (low, high)
        reach = math.ceil((VIA_SIZE / 2 + CLEARANCE - REACH + WIDTH / 2) / GRID)
        self.ring = [
            (dx, dy)
            for dx in range(-reach, reach + 1)
            for dy in range(-reach, reach + 1)
            if dx * dx + dy * dy <= reach * reach
        ]
        self.had = {bottom.cell(h.at): h.at for h in holes if h.net == net}
        self.below = {(self.first, 0): 0.0}  # how far each way has run on the bottom layer since its last via, in steps

    def _guess(self, c: int) -> float:
        n = self.bottom.n
        dx, dy = abs(c % n - self.last % n), abs(c // n - self.last // n)
        return GREEDY * (max(dx, dy) + (math.sqrt(2) - 1) * min(dx, dy))

    def _hole(self, c: int) -> bool:
        """Whether a via has room on both layers at a point, apart from the other vias."""
        at, n = self.bottom.at(c), self.bottom.n
        if self.top.pads[c] or any(math.dist(at, h.at) < VIA_SIZE + CLEARANCE + VIA_DRILL for h in self.holes):
            return False
        return all(
            f.is_open(c + dy * n + dx, m) for f, m in zip(self.fields, self.me, strict=True) for dx, dy in self.ring
        )

    def _moves(self, c: int, layer: int, step: int) -> list[tuple[tuple[int, int], int, float, float]]:
        """Where a way goes on from a point on a layer it came to by a step: each state, its step, its cost, and how
        far it has then run on the bottom layer.
        """
        ahead = _strides(self.fields[layer], self.me[layer], c, step, self.box)
        ahead += _to_own(self.fields[layer], self.net, c, self.had)
        moves = []
        for m, e, far, bend in ahead:
            run = 0.0 if layer else self.below[c, 0] + far
            if run * GRID <= self.hops.most:
                moves.append(((m, layer), e, far * self.price[layer] + bend, run))
        # through a via the net has, at no cost, or through a new one; but not where the way sets out: there its
        # layers are given
        if c != self.first and (c in self.had or self._hole(c)):
            moves.append(((c, 1 - layer), -1, 0.0 if c in self.had else VIA_COST / GRID, 0.0))
        return moves

    def lay(self) -> tuple[list[Track], list[Via]] | None:
        """The way, into both fields; None: none."""
        n, first, last = self.bottom.n, self.first, self.last
        costs = {(first, k): 0.0 for k in self.from_layers}
        came: dict[tuple[int, int], tuple[tuple[int, int], int]] = {
            (first, k): ((first, k), -1) for k in self.from_layers
        }
        queue = [(self._guess(first), 0.0, first, k) for k in self.from_layers]
        heapq.heapify(queue)
        for _ in range(LOOKS * GUIDED):
            if not queue:
                break
            _, cost, c, layer = heapq.heappop(queue)
            near = abs(c % n - last % n) <= STRIDE and abs(c // n - last // n) <= STRIDE
            field = self.fields[layer]
            if layer in self.to_layers and near and field.clear([field.at(c), self.end], self.net):
                if c != last:
                    came[last, layer] = ((c, layer), -1)
                tracks, vias = _both_out(self.fields, self.net, (came, (last, layer)), (self.start, self.end), self.had)
                self.holes += vias
                return tracks, vias
            if costs[c, layer] < cost:
                continue
            for state, e, step, run in self._moves(c, layer, came[c, layer][1]):
                new = cost + step
                if new < costs.get(state, math.inf):
                    costs[state], came[state] = new, ((c, layer), e)
                    if not state[1]:
                        self.below[state] = run
                    heapq.heappush(queue, (new + self._guess(state[0]), new, *state))
        return None


def _strides(
    field: Field, me: int, c: int, d: int, box: tuple[list[float], list[float]]
) -> list[tuple[int, int, float, float]]:
    """The strides of several points from a point, each of them open and within a box, after step `d`: where each
    ends, its step, how far it goes in points, and what its bend costs.
    """
    n, x, y = field.n, c % field.n, c // field.n
    (x0, y0), (x1, y1) = box
    found = []
    for e, (sx, sy) in enumerate(STEPS):
        turn = 0 if d < 0 else min((e - d) % 8, (d - e) % 8)
        inside = x0 <= x + sx * STRIDE <= x1 and y0 <= y + sy * STRIDE <= y1
        path = [(y + sy * k) * n + x + sx * k for k in range(1, STRIDE + 1)]
        if turn <= SHARPEST and inside and all(field.is_open(q, me) for q in path):
            found.append((path[-1], e, STRIDE * (math.sqrt(2) if sx and sy else 1.0), BEND * turn * turn))
    return found


def _to_own(field: Field, net: str, c: int, had: dict[int, Point]) -> list[tuple[int, int, float, float]]:
    """The vias a net has that lie within a stride of a point, each with an open way straight to it: as strides."""
    n, x, y = field.n, c % field.n, c // field.n
    near = [cell for cell in had if cell != c and abs(cell % n - x) <= STRIDE and abs(cell // n - y) <= STRIDE]
    near = [cell for cell in near if field.clear([field.at(c), had[cell]], net)]
    return [(cell, -1, math.hypot(cell % n - x, cell // n - y), 0.0) for cell in near]


def _both_out(
    fields: tuple[Field, Field],
    net: str,
    found: tuple[dict[tuple[int, int], tuple[tuple[int, int], int]], tuple[int, int]],
    ends: tuple[Point, Point],
    had: dict[int, Point],
) -> tuple[list[Track], list[Via]]:
    """The tracks and new vias of a way found on both layers (`found`: each state's one before it and its step, and
    the last state), each layer's pieces pulled straight, into the fields: the way between its two `ends`, and
    through the vias the net `had` where it changes layers at one of them.
    """
    came, end_state = found
    states = [end_state]
    while came[states[-1]][0] != states[-1]:
        states.append(came[states[-1]][0])
    states.reverse()
    runs: list[tuple[int, list[int]]] = []
    for c, layer in states:
        if runs and runs[-1][0] == layer:
            runs[-1][1].append(c)
        else:
            runs.append((layer, [c]))
    tracks: list[Track] = []
    vias: list[Via] = []
    for k, (layer, cells) in enumerate(runs):
        field = fields[layer]
        me = field.nets[net]
        points = [field.at(c) for c in field.straightened(cells, me)]
        points[0] = ends[0] if k == 0 else had.get(cells[0], points[0])
        points[-1] = ends[1] if k == len(runs) - 1 else had.get(cells[-1], points[-1])
        tracks += draw(field, net, corners(points))
        if k and cells[0] not in had:
            via = Via(net, field.at(cells[0]), VIA_SIZE, VIA_DRILL)
            vias.append(via)
            for f in fields:
                add_copper(f, [], [via])
    return tracks, vias
