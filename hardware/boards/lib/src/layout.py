"""The board's layout (guideline S-5): the placement written as KiCad's board, and what can be said before routing."""

import functools
import itertools
import json
import math
import os
import pathlib
import shutil
import subprocess
from dataclasses import asdict
from typing import TYPE_CHECKING

import lands
import parts as p
import place as place_
from lands import Box
from place import EDGE, HOLES, Board, distance, overlap, place
from schematic import CLI, KICAD, NAME, TRACKS
from target import BUILD, TARGET

if TYPE_CHECKING:
    from circuit import Circuit
    from simulate import Hint

APP = CLI.parents[1]  # KiCad's tree (`cache.KICAD`)
HOLE = "MountingHole:MountingHole_3.2mm_M3"
PLANE_CLEARANCE = 0.2  # mm
INNER = 24.0  # mm from the middle: what is no line of the target runs around this square (layer User.1)
DETOUR = 1.5  # how much longer a track may get than the straight way
ORPHANS = ("track_dangling", "via_dangling")  # copper that joins nothing: a layout's leftover
TITLE = (0.0, -45.6)  # mm: the middle of the silkscreen's first line, at the top edge, over the bus
LETTERS, LINES = 1.2, 2.0  # mm: how tall the silkscreen's letters are, and from one line to the next
SMALL, WIDE = 1.0, 0.95  # mm: the letters of a probe pad's name; and how wide a letter is, as a part of its height
NAMED = 1.0  # mm that a probe pad's name lies nearer its own pad than any other probe pad
CLEAR, HOLE_ROOM = 0.25, 4.0  # mm a word keeps from a part, a pad, or a via; and from a mounting hole's middle
WORD_STEP, WORD_FAR = 0.25, 15.0  # mm between the places tried for a word, and from its part at most
GIT_TIMEOUT = 10  # s
OURS = (pathlib.Path(__file__).parents[1], BUILD.parent)  # the folders of the board's files: the library's, its own


def version(*form: str) -> str:
    """The commit the board is built from, as git names it (`--short`: as the silkscreen has it), with a + where the
    board's files differ from it.
    """

    def git(*words: str) -> str:
        done = subprocess.run(  # noqa: S603 (fixed arguments of our own)
            [shutil.which("git") or "git", "-C", str(OURS[0]), *words],
            capture_output=True,
            text=True,
            timeout=GIT_TIMEOUT,
            check=False,
        )
        return done.stdout.strip() if done.returncode == 0 else ""

    commit = git("rev-parse", *form, "HEAD")
    return f"{commit}{'+' if git('status', '--porcelain', '--', *map(str, OURS)) else ''}" if commit else "no commit"


Word = tuple[str, float, float, float]  # its text, its middle, and its letters' height


def words(board: Board) -> list[dict[str, str | float]]:
    """The silkscreen's words: the target's type and the commit at the top edge; each tester's name, the socket's,
    and each probe pad's net beside them. The fab prints no order number (the order's "remove mark"). Each
    but the first two lies at the nearest place to its part that is clear of every part, pad, via, and hole, and of
    the words before it; a probe pad's as `_probe_names` says.
    """
    out: list[Word] = [
        (line, TITLE[0], TITLE[1] + n * LINES, LETTERS) for n, line in enumerate((TARGET.mpn, version("--short")))
    ]
    taken = [_room(word) for word in out]
    for ref, at in board.places.items():
        item, reach = board.items[ref], place_.PROBE_SIZE / 2 + CLEAR
        own = (at.x - reach, at.y - reach, at.x + reach, at.y + reach)
        taken.append(own if item.part is p.PROBE else at.box(item, CLEAR))
    taken += [_around(v.at, v.size / 2 + CLEAR) for v in board.vias]
    taken += [_around(hole, HOLE_ROOM) for hole in HOLES]
    names = [
        (f"T{ref[-1]}{' master' if board.items[ref].block == 'master' else ''}", ref, LETTERS)
        for ref in sorted(board.places)
        if board.items[ref].part is p.TESTER
    ]
    names += [("USB", ref, LETTERS) for ref in board.places if board.items[ref].part is p.USB_SOCKET]
    for text, ref, size in names:
        spot = (text, (board.places[ref].x, board.places[ref].y), size)
        found = next((w for i, j in _rings() if _clear(w := _word(spot, i, j), taken)), None)
        if found is not None:
            out.append(found)
            taken.append(_room(found))
    out += _probe_names(board, taken)
    return [{"text": text, "x": x, "y": y, "size": size} for text, x, y, size in out]


def _probe_names(board: Board, taken: list[Box]) -> list[Word]:
    """The probe pads' names: each at the nearest place to its pad that is clear (`taken`: of what) and `NAMED`
    further from every other probe pad than from its own; those of the pads in one column all the same way from
    their pads, where one way is clear for all.
    """
    probes = [
        (ref.removeprefix("TP_"), (at.x, at.y), SMALL)
        for ref, at in sorted(board.places.items())
        if board.items[ref].part is p.PROBE
    ]

    def own(found: Word, n: int) -> bool:  # the word is plainly its own pad's
        gaps = [_gap(_room(found), _around(at, place_.PROBE_SIZE / 2)) for _, at, _ in probes]
        return _clear(found, taken) and gaps[n] + NAMED <= min(gaps[:n] + gaps[n + 1 :], default=math.inf)

    def apart(found: list[Word]) -> bool:
        return not any(overlap(_room(a), _room(b)) for a, b in itertools.combinations(found, 2))

    out: list[Word] = []
    columns: dict[float, list[int]] = {}
    for n, (_, (x, _), _) in enumerate(probes):
        columns.setdefault(x, []).append(n)
    for column in columns.values():
        ways = ([_word(probes[n], i, j) for n in column] for i, j in _rings())
        alike = next((w for w in ways if all(own(x, n) for x, n in zip(w, column, strict=True)) and apart(w)), None)
        for k, n in enumerate(column):
            each = (w for i, j in _rings() if own(w := _word(probes[n], i, j), n))
            found = alike[k] if alike is not None else next(each, None)
            if found is not None:
                out.append(found)
                taken.append(_room(found))
    return out


@functools.cache
def _rings() -> list[tuple[int, int]]:
    """The steps from a part's middle to its word's, the nearest first."""
    steps = range(-round(WORD_FAR / WORD_STEP), round(WORD_FAR / WORD_STEP) + 1)
    return sorted(itertools.product(steps, steps), key=lambda ij: math.hypot(*ij))


def _word(spot: tuple[str, tuple[float, float], float], i: int, j: int) -> Word:
    text, (x0, y0), size = spot
    return text, round(x0 + i * WORD_STEP, 2), round(y0 + j * WORD_STEP, 2), size


def _clear(word: Word, taken: list[Box]) -> bool:
    box = _room(word)
    return max(map(abs, box)) < EDGE - 1 and not any(overlap(box, other) for other in taken)


def _room(word: tuple[str, float, float, float]) -> Box:
    """The room a word takes, about its middle."""
    text, x, y, size = word
    wide, tall = WIDE * size * len(text) / 2, size * 0.75
    return x - wide, y - tall, x + wide, y + tall


def _gap(a: Box, b: Box) -> float:
    """How far two boxes lie apart (0 where they touch or overlap)."""
    return math.hypot(max(a[0] - b[2], b[0] - a[2], 0.0), max(a[1] - b[3], b[1] - a[3], 0.0))


def _around(at: tuple[float, float], reach: float) -> Box:
    return at[0] - reach, at[1] - reach, at[0] + reach, at[1] + reach


def write(board: Board, target: pathlib.Path = KICAD / f"{NAME}.kicad_pcb") -> pathlib.Path:
    """Writes the board's file with the parts on it (elsewhere, for a trial)."""
    plan = {
        "edge": EDGE,
        "inner": [(-INNER, -INNER), (INNER, -INNER), (INNER, INNER), (-INNER, INNER)],
        "planes": [{**plane, "clearance": PLANE_CLEARANCE} for plane in board.planes],
        "tracks": [asdict(t) for t in board.tracks],
        # every via with the board's hole, a layout's too: the fab's plain order takes no smaller one
        "vias": [asdict(v) | {"drill": max(v.drill, TRACKS["via_drill"])} for v in board.vias],
        "zones": [asdict(z) for z in board.zones],
        "texts": words(board),
        "parts": [
            {
                "ref": ref,
                "value": board.items[ref].part.value or board.items[ref].part.mpn,
                "file": str(lands.file(board.items[ref].part.land)),
                "model": lands.model(board.items[ref].part.land),
                "x": at.x,
                "y": at.y,
                "turn": at.turn,
                "nets": board.items[ref].nets,
            }
            for ref, at in board.places.items()
        ]
        + [
            {
                "ref": f"H{n}",
                "value": "M3",
                "file": str(lands.file(HOLE)),
                "model": None,
                "x": x,
                "y": y,
                "turn": 0,
                "nets": {},
            }
            for n, (x, y) in enumerate(HOLES, 1)
        ],
    }
    source = target.with_suffix(".json")
    source.write_text(json.dumps(plan, indent=1))
    script = pathlib.Path(__file__).with_name("pcb.py")
    environment = {
        k: v for k, v in os.environ.items() if not k.startswith(("PYTHON", "VIRTUAL_ENV", "DISPLAY", "WAYLAND"))
    }
    subprocess.run(  # noqa: S603 (fixed arguments of our own)
        [APP / "bin/python3.11", script, source, target], check=True, timeout=120, env=environment
    )
    return target


def too_long(board: Board, hints: dict[str, Hint]) -> list[str]:
    """The lines whose straight way already leaves too little room for the track the simulation allows."""
    out = []
    for pin, hint in hints.items():
        pads = [x for n in (pin, f"{pin}_T", f"{pin}_R") for x in board.circuit.nets().get(n, [])]
        ends = [
            board.places[ref].pad(board.items[ref], pad)
            for ref, pad in pads
            if ref == "U_TARGET" or (ref.startswith("U_T") and ref[3:].isdigit())
        ]
        if distance(ends[0], ends[-1]) * DETOUR > hint.longest:
            out.append(pin)
    return out


def build(circuit: Circuit, hints: dict[str, Hint]) -> Board:
    """Places the parts and writes the board.

    Raises:
        ValueError: the first thing that doesn't fit, or a line that can't be short enough.

    """
    board = place(circuit)
    if board.open:
        raise ValueError(board.open)
    long = too_long(board, hints)
    if long:
        msg = f"too far apart: {', '.join(long)}"
        raise ValueError(msg)
    check(write(board))
    return board


def check(path: pathlib.Path) -> None:
    """KiCad's check of the board, its copper areas filled: no error, no copper that joins nothing, and no net left
    open.

    Raises:
        ValueError: what it found.

    """
    report = path.with_suffix(".drc.json")
    subprocess.run(  # noqa: S603 (fixed arguments of our own)
        [CLI, "pcb", "drc", "--severity-all", "--refill-zones", "--format", "json", "-o", report, path],
        check=True,
        timeout=120,
        capture_output=True,
    )
    result = json.loads(report.read_text())
    found = result["violations"]
    bad = [v for v in found if v["severity"] == "error" or v["type"] in ORPHANS]
    bad += [
        {"type": "unconnected", "items": v["items"]} for v in result.get("unconnected_items", [])
    ]  # a net left open
    if bad:
        where = "; ".join(f"{v['type']}: {v['items'][0]['description']} at {v['items'][0]['pos']}" for v in bad[:5])
        msg = f"{len(bad)} found by KiCad's check: {where}"
        raise ValueError(msg)
