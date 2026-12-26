"""The layouts of the classes, of the testers, and of the target's own pins: small KiCad boards in `src/layouts/` here
and, the target's own, in the board's `src/layouts/`, each drawn with its pin at (0, 0) and outwards up. A footprint's
reference names the part's role in the layout, a net's name the net's role; the build gives both the real ones and
turns the layout to its pin's side.
"""

import functools
import math
import pathlib
from dataclasses import dataclass

from lands import Node, all_of, numbers, tree, turned
from target import LAYOUTS

FOLDERS = (LAYOUTS, pathlib.Path(__file__).with_name("layouts"))  # the board's own first
TURNS = (0, 90, 180, 270)
EXACT = 1e-9
GAPS = ("thermal_gap", "thermal_bridge_width")
ON = 0.01  # mm: a track's end this close to other copper of its net is joined to it

type Point = tuple[float, float]


@dataclass(frozen=True)
class Track:
    """A straight piece of copper: its net, its layer, its ends, and its width (mm)."""

    net: str
    layer: str
    start: Point
    end: Point
    width: float


@dataclass(frozen=True)
class Via:
    """A plated hole between the layers: its net, its middle, its copper's and its hole's diameters (mm)."""

    net: str
    at: Point
    size: float
    drill: float


@dataclass(frozen=True)
class Zone:
    """A copper area: its net, its layer, its priority over others, its outline, and how it fills (mm): its gap to other
    copper, its thinnest copper, and its gap and spokes around a pad of its own.
    """

    net: str
    layer: str
    priority: int
    points: list[Point]
    fill: tuple[float, float, float, float]


@dataclass(frozen=True)
class Layout:
    """Where a layout's parts lie (reference: middle and turn) and its tracks, all as it is drawn."""

    parts: dict[str, tuple[Point, int]]
    tracks: list[Track]
    lands: dict[str, str]  # each part's footprint, by name
    zones: list[Zone]
    vias: list[Via]
    nets: dict[tuple[str, str], str]  # each part's pads: (reference, pad) to the net's role
    exits: list[Exit]  # where its tracks end in the open, for the board's lines to go on from


@dataclass(frozen=True)
class Exit:
    """The open end of a layout's track: its net, the place, the way it points (a unit), and its layer."""

    net: str
    at: Point
    out: Point
    layer: str


@functools.cache
def layout(name: str) -> Layout:
    """A layout as it is drawn."""
    files = [folder / f"{name}.kicad_pcb" for folder in FOLDERS]
    top = tree(next((f for f in files if f.exists()), files[-1]).read_text())
    parts, nets, lands = {}, {}, {}
    pads: list[tuple[Point, float, Point]] = []  # each pad's middle, its turn, and half its size
    for f in all_of(top, "footprint"):
        x, y, *turn = numbers(all_of(f, "at")[0])
        ref = next(str(p[2]) for p in all_of(f, "property") if p[1] == "Reference")
        parts[ref] = ((x, y), int(turn[0]) if turn else 0)
        lands[ref] = str(f[1]).split(":")[-1]
        nets |= {(ref, str(pad[1])): _word(pad, "net") for pad in all_of(f, "pad") if all_of(pad, "net")}
        for pad in all_of(f, "pad"):
            px, py, *own = numbers(all_of(pad, "at")[0])
            dx, dy = turned((px, py), parts[ref][1])
            w, h = numbers(all_of(pad, "size")[0])[:2]
            pads.append(((x + dx, y + dy), own[0] if own else 0.0, (w / 2, h / 2)))
    tracks = [
        Track(
            _word(s, "net"), _word(s, "layer"), _point(s, "start"), _point(s, "end"), numbers(all_of(s, "width")[0])[0]
        )
        for s in all_of(top, "segment")
    ]
    zones = [
        Zone(
            _word(z, "net"),
            _word(z, "layer"),
            int(numbers(all_of(z, "priority")[0])[0]) if all_of(z, "priority") else 0,
            [(numbers(xy)[0], numbers(xy)[1]) for xy in all_of(all_of(all_of(z, "polygon")[0], "pts")[0], "xy")],
            _fill(z),
        )
        for z in all_of(top, "zone")
    ]
    vias = [
        Via(_word(v, "net"), _point(v, "at"), numbers(all_of(v, "size")[0])[0], numbers(all_of(v, "drill")[0])[0])
        for v in all_of(top, "via")
    ]
    return Layout(parts, tracks, lands, zones, vias, nets, _exits(tracks, vias, pads))


def _exits(tracks: list[Track], vias: list[Via], pads: list[tuple[Point, float, Point]]) -> list[Exit]:
    """The ends of the tracks that lie on no pad (the pads are the top layer's), no via, and no other track of their
    net and layer.
    """
    found = []
    for t in tracks:
        for a, b in ((t.start, t.end), (t.end, t.start)):
            on_pad = t.layer == "F.Cu" and any(
                abs(x) <= w + ON and abs(y) <= h + ON
                for at, turn, (w, h) in pads
                for x, y in [turned((b[0] - at[0], b[1] - at[1]), -turn)]
            )
            joined = any(math.dist(b, v.at) <= v.size / 2 for v in vias if v.net == t.net) or any(
                _to_piece(b, o.start, o.end) <= ON
                for o in tracks
                if o is not t and o.net == t.net and o.layer == t.layer
            )
            if not on_pad and not joined:
                length = math.dist(a, b)
                found.append(Exit(t.net, b, ((b[0] - a[0]) / length, (b[1] - a[1]) / length), t.layer))
    return found


def _to_piece(p: Point, a: Point, b: Point) -> float:
    """A point's distance to a straight piece."""
    dx, dy = b[0] - a[0], b[1] - a[1]
    length = dx * dx + dy * dy
    t = 0.0 if not length else min(max(((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length, 0.0), 1.0)
    return math.hypot(p[0] - a[0] - t * dx, p[1] - a[1] - t * dy)


def _fill(zone: Node) -> tuple[float, float, float, float]:
    """How a copper area fills, as its file says."""
    pads, fill = all_of(zone, "connect_pads")[0], all_of(zone, "fill")[0]
    first = numbers(all_of(pads, "clearance")[0])[0]
    thermal, spoke = (numbers(all_of(fill, k)[0])[0] for k in GAPS)
    return first, numbers(all_of(zone, "min_thickness")[0])[0], thermal, spoke


def _word(node: Node, key: str) -> str:
    """The first word of a child."""
    return str(all_of(node, key)[0][1])


def _point(node: Node, key: str) -> Point:
    """A child's x and y."""
    x, y = numbers(all_of(node, key)[0])[:2]
    return x, y


def turn_to(outwards: Point) -> int:
    """The turn that puts a layout's up (outwards) along a direction on the board: one of the four sides."""
    return next(q for q in TURNS if all(abs(a - b) < EXACT for a, b in zip(turned((0, -1), q), outwards, strict=True)))


def placed(name: str, at: Point, q: int, refs: dict[str, str], nets: dict[str, str]) -> Layout:
    """A layout turned by `q` and moved to `at`, with the real references and nets (by role). In front of a target pin
    `turn_to` gives the turn; the target's pins count counterclockwise, so a layout keeps its hand there: its left is
    where the pins rise. A part the circuit hasn't stays away, and so does the copper of a pin it leaves open.
    """
    drawn = layout(name)
    left_open = set(drawn.nets.values()) - set(nets)

    def move(p: Point) -> Point:
        x, y = turned(p, q)
        return round(at[0] + x, 4), round(at[1] + y, 4)

    parts = {refs[r]: (move(p), (t + q) % 360) for r, (p, t) in drawn.parts.items() if r in refs}
    tracks = [
        Track(nets[t.net], t.layer, move(t.start), move(t.end), t.width) for t in drawn.tracks if t.net not in left_open
    ]
    zones = [Zone(nets[z.net], z.layer, z.priority, [move(p) for p in z.points], z.fill) for z in drawn.zones]
    lands = {refs[r]: n for r, n in drawn.lands.items() if r in refs}
    pads = {(refs[r], pad): nets[n] for (r, pad), n in drawn.nets.items() if r in refs and n in nets}
    vias = [Via(nets[v.net], move(v.at), v.size, v.drill) for v in drawn.vias if v.net not in left_open]
    exits = [Exit(nets[e.net], move(e.at), turned(e.out, q), e.layer) for e in drawn.exits if e.net not in left_open]
    return Layout(parts, tracks, lands, zones, vias, pads, exits)
