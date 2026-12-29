"""What stands in front of a side of the target, worked out for the whole side at once: each circuit and each plain
line as near as it can be to straight in front of its pin, in the order of the pins, none over another; and how the
ways from the pins get there. All along one line: a place is how far along the side it is, a depth how far out.
"""

import itertools
import math
from dataclasses import dataclass

EXACT = 1e-9  # mm


@dataclass(frozen=True)
class Thing:
    """A circuit or a plain line: its pin's place, how far it reaches to both sides of it, and how much it counts.
    And between where its place stays, where the others leave it the room: a plain line between the capacitors that
    stand beside its pin.
    """

    pin: float
    low: float
    high: float
    weight: float
    least: float = -math.inf
    most: float = math.inf


def spread(things: list[Thing], low: float, high: float) -> list[float]:
    """The place of each thing, in the order of their pins: all together as little off their pins as they can be (the
    least squares, weighted) with none over the next and all between `low` and `high`. What pushes each other
    shares its push. Each stays between its own two bounds (`Thing.least`, `Thing.most`) where the others leave it
    the room; where they don't, the bound that is passed furthest is given up, and so on.

    Raises:
        ValueError: they are wider than that.

    """
    if not things:
        return []
    # how far each lies from the first when they touch; without that, "none over the next" is "none falls"
    touch = list(itertools.accumulate((a.high - b.low for a, b in itertools.pairwise(things)), initial=0.0))
    blocks: list[tuple[float, float, int]] = []  # of touching things: where they'd like to be, their weight, how many
    for thing, off in zip(things, touch, strict=True):
        blocks.append((thing.pin - off, thing.weight, 1))
        while len(blocks) > 1 and blocks[-2][0] > blocks[-1][0]:
            (a, v, m), (b, w, n) = blocks[-2:]
            blocks[-2:] = [((a * v + b * w) / (v + w), v + w, m + n)]
    first, last = low - things[0].low, high - things[-1].high - touch[-1]
    if first > last:
        msg = f"{first - last:.1f} mm too much stands in front of a side"
        raise ValueError(msg)
    wishes = [wish for wish, _, count in blocks for _ in range(count)]
    least = [thing.least - off for thing, off in zip(things, touch, strict=True)]
    most = [thing.most - off for thing, off in zip(things, touch, strict=True)]
    while True:
        lower = list(itertools.accumulate(least, max, initial=first))[1:]
        upper = list(itertools.accumulate(most[::-1], min, initial=last))[:0:-1]
        over = [(lo - up, k) for k, (lo, up) in enumerate(zip(lower, upper, strict=True)) if lo > up + EXACT]
        if not over:
            return [min(max(w, lo), up) + off for w, lo, up, off in zip(wishes, lower, upper, touch, strict=True)]
        _, k = max(over)  # where two bounds leave the least room: one of the two that meet there is given up
        j = max(range(k + 1), key=least.__getitem__)
        m = min(range(k, len(things)), key=most.__getitem__)
        if least[j] > first and (least[j] - first >= last - most[m] or most[m] >= last):
            least[j] = -math.inf
        else:
            most[m] = math.inf


def climb(runs: list[tuple[float, float]], floors: list[float], pitch: float) -> tuple[list[float], list[float]]:
    """How each way gets from its pin's place to its own, the ways in the order of their pins: how far it goes straight
    out first, and how far it then climbs, at 45 degrees, before it runs along the side. It goes out past what stands on
    its own way (its floor), and no less far than the ways of the pins it passes, which go the same way. It climbs just
    past those ways; or all the way, side by side with them, where that is less.
    """
    out, up = list(floors), [0.0] * len(runs)
    for order, sign in ((range(len(runs) - 1, -1, -1), 1.0), (range(len(runs)), -1.0)):
        done: list[int] = []
        for j in order:
            pin, place = (sign * v for v in runs[j])
            if place > pin + pitch / 100:
                passed = [k for k in done if sign * runs[k][0] < place + pitch]
                # slanted ways of pins that lie near each other come nearer still: the next one turns that much later
                later = max([0.0, *(pitch * math.sqrt(2) - abs(runs[k][0] - runs[j][0]) for k in passed)])
                out[j] = max([floors[j], *(out[k] + later for k in passed)])
                up[j] = min(place - pin, max(up[k] for k in passed) + pitch - later if passed else 0.0)
            done.append(j)
    return out, up


def deepest(way: tuple[float, float], climbed: float, low: float, high: float) -> float:
    """How far out a way comes, at most, between two places along the side; less than 0 where it doesn't pass."""
    pin, place = way
    start, end = max(min(pin, place), low), min(max(pin, place), high)
    return min(climbed, max(abs(start - pin), abs(end - pin))) if start < end else -1.0
