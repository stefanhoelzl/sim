"""The parts' footprints: KiCad's own, and the few of `src/lands/` that it doesn't have as the maker draws them."""

import functools
import math
import pathlib
import re
from dataclasses import dataclass

import cache

KICAD = cache.KICAD / "share/kicad/footprints"
OWN = pathlib.Path(__file__).with_name("lands")
# The shapes KiCad has no 3D model of, or whose model Raspberry Pi embeds in its board, not in its footprints: a file
# (in the cache, or one of KiCad's), how it is turned, and how far it is moved down, for the pictures only
CACHE = pathlib.Path("~/.cache/sim-dev/boards/models").expanduser()
SHAPES = [pathlib.Path("~/.cache/sim-dev/tools/kicad-3dmodels").expanduser()]
MODELS = {
    "TI_RSV0016A": ("TI_RSV0016A.step.gz", 90, 0),
    "USB_C_Receptacle_HRO_TYPE-C-31-M-12": ("USB_C_Receptacle_HRO_TYPE-C-31-M-12.step", 180, 1.05),
    "rpi_rp2350b_vias": ("RPI_RP2350B_QFN-80.step", 0, 0),
    "generic_capc1005x50": ("Capacitor_SMD.3dshapes/C_0402_1005Metric.step", 0, 0),
    "generic_capc1005x50_wide": ("Capacitor_SMD.3dshapes/C_0402_1005Metric.step", 0, 0),
    "generic_resc1005x35": ("Resistor_SMD.3dshapes/R_0402_1005Metric.step", 0, 0),
    # KiCad has no model of the X2SON: the UDFN of the same size and pitch stands in for it
    "Texas_X2SON-4_1x1mm_P0.65mm": ("Package_DFN_QFN.3dshapes/UDFN-4-1EP_1x1mm_P0.65mm_EP0.48x0.48mm.step", 0, 0),
}

ROWS = 2.0  # mm at most between the two rows of pads of a chip whose leads end alternately further out and further in

type Node = list[Node | str]
type Box = tuple[float, float, float, float]  # x0, y0, x1, y1 (mm)


@dataclass(frozen=True)
class Land:
    """A footprint: its pads' centers and sizes, and the box its courtyard needs."""

    pads: dict[str, tuple[float, float]]
    court: Box
    copper: tuple[tuple[str, Box], ...] = ()  # each top-layer pad: its number and its box, turned as the pad is
    below: tuple[tuple[str, Box], ...] = ()  # likewise each bottom-layer pad and hole (a hole without a number)

    @property
    def second(self) -> float:
        """How far in from its outer row of pads a chip's second row lies; 0 where it has one row."""
        out = [max(abs(x), abs(y)) for x, y in self.pads.values()]
        return max(max(out) - v for v in out if v > max(out) - ROWS)


def file(land: str) -> pathlib.Path:
    """The file of a footprint `library:name`."""
    library, name = land.split(":")
    return (OWN if library == "lands" else KICAD / f"{library}.pretty") / f"{name}.kicad_mod"


def model(land: str) -> tuple[str, int, float] | None:
    """The 3D model of a footprint KiCad has none for: its file, its turn, and its shift."""
    found = MODELS.get(land.split(":")[1])
    if found is None:
        return None
    path = next((d / found[0] for d in (CACHE, *SHAPES) if (d / found[0]).exists()), CACHE / found[0])
    return str(path), *found[1:]


def tree(text: str) -> Node:
    """KiCad's nested file format."""
    stack: list[Node] = [[]]
    for word in re.findall(r'"(?:[^"\\]|\\.)*"|[()]|[^\s()]+', text):
        if word == "(":
            stack.append([])
        elif word == ")":
            done = stack.pop()
            stack[-1].append(done)
        else:
            stack[-1].append(word.strip('"'))
    first = stack[0][0]
    return first if isinstance(first, list) else [first]


def all_of(node: Node, *names: str) -> list[Node]:
    """A node's children of these kinds."""
    return [x for x in node if isinstance(x, list) and x and x[0] in names]


def numbers(node: Node) -> list[float]:
    """The numbers of a node."""
    return [float(x) for x in node[1:] if isinstance(x, str) and re.fullmatch(r"-?[\d.]+", x)]


@functools.cache
def land(name: str) -> Land:
    """A footprint's pads and courtyard."""
    top = tree(file(name).read_text())
    pads: dict[str, tuple[float, float]] = {}
    copper: list[tuple[str, Box]] = []
    below: list[tuple[str, Box]] = []
    for pad in all_of(top, "pad"):
        x, y, *turn = numbers(all_of(pad, "at")[0])
        number = pad[1] if isinstance(pad[1], str) else ""
        if number:
            pads.setdefault(number, (x, y))
        layers = all_of(pad, "layers")[0][1:]
        w, h = numbers(all_of(pad, "size")[0])[:2]
        if turn and round(turn[0]) % 180:
            w, h = (h, w) if round(turn[0]) % 90 == 0 else (max(w, h),) * 2
        box = (x - w / 2, y - h / 2, x + w / 2, y + h / 2)
        if "F.Cu" in layers or "*.Cu" in layers:
            copper.append((number, box))
        if "B.Cu" in layers or "*.Cu" in layers or pad[2] == "np_thru_hole":
            below.append((number if pad[2] != "np_thru_hole" else "", box))
    xs, ys = [], []
    for shape in all_of(top, "fp_line", "fp_rect", "fp_poly", "fp_circle"):
        if all_of(shape, "layer")[0][1] != "F.CrtYd":
            continue
        points = [numbers(p) for p in all_of(shape, "start", "end")]
        points += [numbers(p) for group in all_of(shape, "pts") for p in all_of(group, "xy")]
        xs += [p[0] for p in points]
        ys += [p[1] for p in points]
    return Land(pads, (min(xs), min(ys), max(xs), max(ys)), tuple(copper), tuple(below))


@functools.cache
def turned(point: tuple[float, float], degrees: float) -> tuple[float, float]:
    """A point of a footprint turned as KiCad turns it: counterclockwise, with y downwards."""
    a = math.radians(degrees)
    x, y = point
    return x * math.cos(a) + y * math.sin(a), -x * math.sin(a) + y * math.cos(a)
