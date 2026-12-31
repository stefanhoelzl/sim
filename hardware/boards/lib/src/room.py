"""The room a line leaves for the lines still to come. A tester's lines are laid one by one, in the order of its
pins. Whatever stands beside a line's way has some of the lines after it still to pass between the two: the line next
to it none, the line after that one, a capacitor of the tester or a circuit in front of the target as many as end
before it. For each of them the line keeps a ring of the board's points round the thing, as wide as a line takes
beside another on the grid, so that no line shuts a later one in. How many they are follows from the order of the
pins: from where a thing lies round the target, or round the tester.

And a line passes in front of where the lines after it begin at the target, never between two of those beginnings:
behind them lies the copper those lines end on. In front of them it keeps the room for the lines between too.

The lines of the testers beside it that are not laid yet count too: they begin at the target next to this tester's
lines, and still have to pass.
"""

import itertools
import math
from dataclasses import dataclass
from typing import TYPE_CHECKING

import numpy as np

import river
from river import EDGE, FREE, GRID, OWN, SLANT, STEPS, STRAIGHT, Field, Point

if TYPE_CHECKING:
    from lands import Box

ROUND = 1000.0  # mm: more than any side is long; a place round a square is its side times this, and how far along
BLOCK = OWN + 2 * GRID  # mm past the furthest end of a line at its tester that the tester's own block reaches
ZONE = 1.0  # mm past the furthest beginning of a line that still lies in front of the target
REACH = 9.0  # mm from a tester's middle to where its lines end, at most: the part of the board looked at reaches there
ALWAYS = 30000  # more than any line's number: what is kept from every line
STEP, ALONG, OUT = 0.2, 10.0, 20.0  # mm between the places tried for a via; how far aside and further out at most
NEAR = 3.0  # mm nearer the target than the first place that a thing may count
ASTRAY = 10.0  # how much a mm of missing room counts where a line comes up, against one further off
RING = SLANT * GRID / math.sqrt(2)  # mm a line takes beside another, the wider way of the two
END = 2  # steps of the grid straight on from a line's end that are its own: there it comes out, or goes in


@dataclass(frozen=True)
class Line:
    """A line to lay: its net; where it ends past its tester's stubs, and the step of the grid (`river.STEPS`) it goes
    on along from there; where its copper at the target ends, and the step out there.
    """

    net: str
    tip: Point
    out: int
    begin: Point
    away: int


@dataclass(frozen=True)
class Beside:
    """The lines of other testers: those not laid yet that begin at the target before a tester's first line, and after
    its last, the nearest first; and for each line laid already how many lines still to come lie before it.
    """

    before: list[Line]
    after: list[Line]
    laid: dict[str, int]


class Marks:
    """Places round a square, those of the lines in their order: how many of them lie before another place."""

    def __init__(self, marks: np.ndarray) -> None:
        """The lines' places; they run one way round, counted from the middle between the last and the first."""
        ahead = np.diff(marks) % (4 * ROUND) < 2 * ROUND
        self.sense = 1.0 if ahead.sum() * 2 >= len(ahead) else -1.0
        first, last = self.sense * marks[0], self.sense * marks[-1]
        self.zero = last + ((first - last) % (4 * ROUND) or 4 * ROUND) / 2
        self.marks = np.sort(self.along(marks))

    def along(self, places: np.ndarray) -> np.ndarray:
        """Places as distances the lines' way round, from where the count begins."""
        return (self.sense * places - self.zero) % (4 * ROUND)

    def before(self, places: np.ndarray) -> np.ndarray:
        """How many lines lie before each place."""
        return np.searchsorted(self.marks, self.along(places), side="left")


def round_square(a: np.ndarray, b: np.ndarray) -> np.ndarray:
    """Where points lie round a square about the origin: on which side, and how far along it, the same way round."""
    wide = np.abs(a) >= np.abs(b)
    side = np.where(wide, np.where(a > 0, 0, 2), np.where(b > 0, 1, 3))
    along = np.where(wide, np.where(a > 0, b, -b), np.where(b > 0, -a, a))
    return side * ROUND + ROUND / 2 + along


def lacking(ways: list[tuple[int, list[Point]]], things: list[tuple[Box, int, int]]) -> float:
    """How many mm are missing, at the worst place, of the room that lines keep from all that stands for the lines that
    lie between, before any is laid; 0: none. Each line's number and points of its way; each thing's box and the
    numbers of the first and the last line it is part of (a thing between two lines: the later one, then the earlier
    one). A line's own copper asks nothing of it.
    """
    if not ways or not things:
        return 0.0
    points = np.array([p for _, way in ways for p in way])
    numbers = np.array([k for k, way in ways for _ in way])[:, None]
    boxes = np.array([box for box, _, _ in things])
    first, last = (np.array([thing[n] for thing in things])[None, :] for n in (1, 2))
    x, y = points[:, 0, None], points[:, 1, None]
    apart = np.hypot(
        np.maximum(np.maximum(boxes[None, :, 0] - x, x - boxes[None, :, 2]), 0.0),
        np.maximum(np.maximum(boxes[None, :, 1] - y, y - boxes[None, :, 3]), 0.0),
    )
    between = np.where(numbers < first, first - 1 - numbers, np.where(numbers > last, numbers - last - 1, -1))
    return max(0.0, float(np.max(np.where(between < 0, 0.0, OWN + between * RING - apart))))


def come_up(
    things: list[tuple[Box, int, int]],
    lines: list[tuple[Point, Point, int]],
    ends: tuple[Point, Point],
    more: float,
) -> tuple[Point, float]:
    """Where a line comes up in front of a side, all in places along the side and out from it: as near to `wish`, the
    first of its `ends`, as it finds room, which counts how far aside of it and how far out. It keeps from every thing
    the room for the lines that lie between, and it runs straight to where it leaves its tester (`toward`, the other
    end), or straight out past the row first. Each of the other `lines` runs straight too, from where it begins to
    where it leaves its tester. None runs over another: what is part of a line with a lower number lies on the one
    side, the others on the other. What of that room is missing counts too (`ASTRAY`), and comes back
    beside the place.

    Each thing's box and the numbers of the first and the last line it is part of, counted from this line (0 and 0: only
    clear of it); each line's two ends and its number. `more`: how much wider the line's via is than the line, to one
    side.
    """
    wish, toward = ends
    x, y = (axis.ravel() for axis in np.meshgrid(wish[0] + np.arange(-ALONG, ALONG, STEP), np.arange(0, OUT, STEP)))
    y += wish[1]
    boxes = np.array([box for box, _, _ in things if box[3] > wish[1] - NEAR])
    numbers = [(a, b) for box, a, b in things if box[3] > wish[1] - NEAR]
    first, last = np.array(numbers).T
    need = _between(first, last) + more - river.CLEARANCE
    cost = np.abs(x - wish[0]) + y
    for (x0, y0, x1, y1), asks in zip(boxes, need, strict=True):
        aside, off = np.maximum(np.maximum(x0 - x, x - x1), 0.0), np.maximum(np.maximum(y0 - y, y - y1), 0.0)
        cost[aside**2 + off**2 < asks**2] = np.inf
    keep = np.isfinite(cost)
    x, y, cost = x[keep], y[keep], cost[keep]
    beside = [(first <= 0) & (last < 0), (first > 0) & (last >= 0)]  # the things on its one side, and on its other
    far = np.hypot(toward[0] - x, toward[1] - y)
    ways = ((toward[0] - x) / far, (toward[1] - y) / far), (np.zeros_like(x), np.ones_like(x))
    missing = np.full_like(cost, np.inf)
    for dx, dy in ways:  # straight to its tester, or straight out past the row first
        lacks = np.zeros_like(cost)
        for mine, sense in zip(beside, (1.0, -1.0), strict=True):
            for (x0, y0, x1, y1), asks in zip(boxes[mine], need[mine] - more, strict=True):
                for u, v in ((x0, y0), (x0, y1), (x1, y0), (x1, y1)):  # ahead of it: beside its way, with that room
                    ahead = dx * (u - x) + dy * (v - y) > 0
                    left = dx * (v - y) - dy * (u - x)
                    lacks = np.where(ahead, np.maximum(lacks, asks - sense * left), lacks)
        missing = np.minimum(missing, lacks)
    for begin, end, k in lines:
        asks = float(_between(np.array(k), np.array(k))) + more
        lacks = _aside((x, y), [begin, end], k, asks)
        # or straight out first, past what begins on its way
        top = max(q[1] for q, _, _ in lines if min(begin[0], end[0]) <= q[0] <= max(begin[0], end[0]))
        lacks = np.minimum(lacks, _aside((x, y), [begin, (begin[0], top + OWN), end], k, asks))
        missing = np.maximum(missing, lacks)
    best = int(np.argmin(cost + ASTRAY * missing))
    return (float(x[best]), float(y[best])), float(missing[best])


def _aside(at: tuple[np.ndarray, np.ndarray], way: list[Point], k: int, asks: float) -> np.ndarray:
    """What each place lacks of the room `asks` to a line with the number `k` on its way, on the side where it has to
    lie; beside each piece of the way.
    """
    (x, y), lacks = at, np.zeros_like(at[0])
    for n, ((u, v), (tu, tv)) in enumerate(itertools.pairwise(way), 1):
        length = math.dist((u, v), (tu, tv))
        ex, ey = (tu - u) / length, (tv - v) / length
        left, along = ex * (y - v) - ey * (x - u), ex * (x - u) + ey * (y - v)
        beside = (along > 0) & ((along < length) | (n == len(way) - 1))
        lacks = np.where(beside, np.maximum(lacks, asks + (left if k < 0 else -left)), lacks)
    return lacks


def _between(first: np.ndarray, last: np.ndarray) -> np.ndarray:
    """The room a line keeps from what is part of other lines, for those that lie between."""
    return OWN + np.where(first > 0, first - 1, np.where(last < 0, -last - 1, 0)) * RING


def round_one(at: Point) -> float:
    """Where one point lies round a square about the origin (`round_square`)."""
    return float(round_square(np.array([at[0]]), np.array([at[1]]))[0])


class Room:
    """What every point of the board has to leave free for the lines after a line of one tester."""

    def __init__(
        self,
        field: Field,
        lines: list[Line],
        tester: tuple[float, float, float],
        beside: Beside | None = None,
    ) -> None:
        """For a tester (its middle and its turn) and its lines in the order of its pins. `beside`: the lines of
        other testers not laid yet that begin at the target before its first line, and after its last, the nearest
        first.
        """
        n, count = field.n, len(lines)
        before, after, laid = (beside.before, beside.after, beside.laid) if beside else ([], [], {})
        # every line with the number its copper has: its own, or for another tester's how many lie between, and one
        every = [
            *((line, i + 1) for i, line in enumerate(before)),
            *((line, k) for k, line in enumerate(lines)),
            *((line, count + i) for i, line in enumerate(after)),
        ]
        # the part of the board the lines may pass: round their ends, as far as a search goes
        reach = river.ROOM + REACH
        ends = [p for line in lines for p in (line.tip, line.begin)]
        i0, j0, i1, j1 = (
            min(max(round((v + EDGE) / GRID), 0), n - 1)
            for v in (
                min(p[0] for p in ends) - reach,
                min(p[1] for p in ends) - reach,
                max(p[0] for p in ends) + reach,
                max(p[1] for p in ends) + reach,
            )
        )
        self.box, self.n = (i0, j0, i1, j1), n
        own = np.frombuffer(field.owner, dtype=np.intc).reshape(n, n)[j0 : j1 + 1, i0 : i1 + 1]
        x, y = np.meshgrid(np.arange(i0, i1 + 1) * GRID - EDGE, np.arange(j0, j1 + 1) * GRID - EDGE)
        number = np.full(len(field.nets) + len(every) + 2, -1, dtype=np.int16)
        for line, k in every:
            number[field.nets.setdefault(line.net, len(field.nets) + 1)] = k
        for net, k in laid.items():  # wherever it lies: a line out of order comes up beside its place
            if net in field.nets:
                number[field.nets[net]] = k
        mine = np.where(own > 0, number[np.clip(own, 0, len(number) - 1)], -1)
        chain = [*reversed(before), *lines, *after]  # round the target
        lies, seam = self._lies((x, y), lines, tester, ([line.begin for line in chain], len(before)))
        # how many lines lie before what stands at each point: a line's copper has its own number; -1: nothing
        self.stands = np.where(own == FREE, -1, np.where(mine >= 0, mine, lies)).astype(np.int16)
        self.front = self._front([line.begin for line in chain], len(before), (chain[0].away, chain[-1].away))
        for line, k in every:
            for end, way in ((line.tip, line.out), (line.begin, line.away)):
                self._end((x, y), end, way, k)
        # the lines that pass in front of the beginnings pass side by side: each keeps the room for those after it
        # from the front too, as from what stands there
        ahead = np.where((self.stands < 0) & (self.front < ALWAYS), self.front, self.stands)
        self.need = self._spread(ahead, (own == FREE) & ~seam, max(k for _, k in every) + 1)

    def _lies(
        self,
        at: tuple[np.ndarray, np.ndarray],
        lines: list[Line],
        tester: tuple[float, float, float],
        chain: tuple[list[Point], int],
    ) -> tuple[np.ndarray, np.ndarray]:
        """How many lines lie before each point, as it lies: round the tester within its block, where the lines'
        ends past its stubs say it; round the target in front of it, where the beginnings of all the lines round it
        do (`chain`: theirs, and how many of them come before this tester's first: beyond one of those as many as lie
        between, and one); before all or after all of them elsewhere. And the points behind the tester where the
        count starts anew, which no room is kept across.
        """
        x, y = at
        u, v = self._frame(x, y, tester)
        begins, first = chain
        at_tester = round_square(u, v)
        tips = self._frame(np.array([line.tip[0] for line in lines]), np.array([line.tip[1] for line in lines]), tester)
        tester_marks = Marks(round_square(*tips))
        block = float(np.maximum(np.abs(tips[0]), np.abs(tips[1])).max()) + BLOCK
        target_marks = Marks(round_square(np.array([p[0] for p in begins]), np.array([p[1] for p in begins])))
        zone = max(max(abs(a), abs(b)) for a, b in begins) + ZONE
        turn = tester_marks.along(at_tester)
        middle = self._frame(np.array([0.0]), np.array([0.0]), tester)
        low = turn < tester_marks.along(round_square(*middle))[0]  # the side of the tester where its first lines end
        in_zone = np.maximum(np.abs(x), np.abs(y)) <= zone
        in_block = np.maximum(np.abs(u), np.abs(v)) <= block
        lies = np.where(in_block, tester_marks.before(at_tester), np.where(low, 0, len(lines)))
        gap = target_marks.before(round_square(x, y)) - first
        lies = np.where(in_zone & ~in_block, np.where(gap >= 1, gap, 1 - gap), lies)
        seam = np.zeros(x.shape, dtype=bool)
        for axis in (0, 1):
            jump = np.abs(np.diff(turn, axis=axis)) > 2 * ROUND
            first = (slice(None, -1), slice(None)) if axis == 0 else (slice(None), slice(None, -1))
            second = (slice(1, None), slice(None)) if axis == 0 else (slice(None), slice(1, None))
            seam[first] |= jump
            seam[second] |= jump
        return lies, seam

    def _front(self, begins: list[Point], first: int, away: tuple[int, int]) -> np.ndarray:
        """The front of the beginnings of all the lines round the target (`first` of them before this tester's own):
        from each straight to the next, and from the outermost two straight in to the target (`away`: the steps out
        there). At each of its points the number of the line it starts from, or `ALWAYS` where it starts from a line
        of the tester before; -1 beside the front, and between that tester's last line and this one's first, where
        the first comes in. The lines before that number stay in front of it.
        """
        i0, j0, i1, j1 = self.box
        front = np.full((j1 - j0 + 1, i1 - i0 + 1), -1, dtype=np.int16)
        inwards = [
            (at[0] - STEPS[step][0] * abs(at[0]), at[1] - STEPS[step][1] * abs(at[1]))  # as far in as the middle
            for at, step in zip((begins[0], begins[-1]), away, strict=True)
        ]
        ends = [inwards[0], *begins, inwards[1]] if first else [begins[0], *begins, inwards[1]]
        for e, (a, b) in enumerate(itertools.pairwise(ends), start=-first - 1):
            if e == -1:
                continue
            steps = max(1, math.ceil(math.dist(a, b) / (GRID / 2)))
            for s in range(steps + 1):
                x, y = a[0] + (b[0] - a[0]) * s / steps, a[1] + (b[1] - a[1]) * s / steps
                i, j = round((x + EDGE) / GRID) - i0, round((y + EDGE) / GRID) - j0
                if 0 <= i <= i1 - i0 and 0 <= j <= j1 - j0:
                    front[j, i] = max(front[j, i], e if e >= 0 else ALWAYS)
        return front

    def _end(self, at: tuple[np.ndarray, np.ndarray], end: Point, step: int, k: int) -> None:
        """Straight on from a line's end a short piece is the line's own, as its copper is: there it comes out, or
        goes in, along the grid's points.
        """
        i0, j0, i1, j1 = self.box
        end = river.on_grid(end, step)
        length = END * GRID * math.hypot(*STEPS[step])
        way = (STEPS[step][0] / math.hypot(*STEPS[step]), STEPS[step][1] / math.hypot(*STEPS[step]))
        reach = math.ceil((OWN + length) / GRID) + 1
        j, i = round((end[1] + EDGE) / GRID) - j0, round((end[0] + EDGE) / GRID) - i0
        rows = slice(max(j - reach, 0), min(j + reach, j1 - j0) + 1)
        cols = slice(max(i - reach, 0), min(i + reach, i1 - i0) + 1)
        dx, dy = at[0][rows, cols] - end[0], at[1][rows, cols] - end[1]
        on = np.clip(dx * way[0] + dy * way[1], 0.0, length)
        near = np.hypot(dx - on * way[0], dy - on * way[1]) < OWN
        here = self.stands[rows, cols]
        here[near & (here < 0)] = k

    @staticmethod
    def _spread(stands: np.ndarray, ground: np.ndarray, count: int) -> np.ndarray:
        """What each point asks: the most that something standing within some rings of it has before it, less a line
        for each ring between. A ring is as wide as a line takes beside another: `STRAIGHT` points along the grid,
        `SLANT` steps slantwise. It spreads over the free ground only, round what stands in its way.
        """
        steps = (False,) * (SLANT - STRAIGHT) + (True,) * (2 * STRAIGHT - SLANT)
        need = stands
        for _ in range(count):
            grown = need
            for beside in steps:
                grown = np.where(ground, _grown(grown, beside=beside), grown)
            wider = np.maximum(need, grown - 1)
            if np.array_equal(wider, need):
                break
            need = wider
        return need

    @staticmethod
    def _frame(x: np.ndarray, y: np.ndarray, tester: tuple[float, float, float]) -> tuple[np.ndarray, np.ndarray]:
        """Points in a tester's own frame."""
        tx, ty, turn = tester
        angle = math.radians(-turn)
        return (
            (x - tx) * math.cos(angle) + (y - ty) * math.sin(angle),
            -(x - tx) * math.sin(angle) + (y - ty) * math.cos(angle),
        )

    def kept(self, k: int) -> bytearray:
        """The points line `k` (from 0) leaves to the lines after it, as a field keeps them (`Field.shut`)."""
        i0, j0, i1, j1 = self.box
        shut = np.zeros((self.n, self.n), dtype=np.uint8)
        shut[j0 : j1 + 1, i0 : i1 + 1] = (self.need > k) | (self.front > k)
        return bytearray(shut.tobytes())


def _grown(values: np.ndarray, *, beside: bool) -> np.ndarray:
    """At each point the most that it or a neighbour holds: the four beside it, or all eight."""
    rows = values.copy()
    np.maximum(rows[1:], values[:-1], out=rows[1:])
    np.maximum(rows[:-1], values[1:], out=rows[:-1])
    across = values if beside else rows
    grown = rows.copy()
    np.maximum(grown[:, 1:], across[:, :-1], out=grown[:, 1:])
    np.maximum(grown[:, :-1], across[:, 1:], out=grown[:, :-1])
    return grown
