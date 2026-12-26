"""The circuit as a KiCad project: one sheet per block, each part a box with its pins, each pin's net a global label.
KiCad's electrical check runs on it, and its PDF is what the human looks at.
"""

import itertools
import json
import subprocess
import uuid
from typing import TYPE_CHECKING

from cache import KICAD as APP
from target import BUILD

if TYPE_CHECKING:
    import pathlib
    from collections.abc import Iterable

    from circuit import Circuit, Item
    from parts import Part

KICAD = BUILD / "kicad"
CLI = APP / "bin/kicad-cli"
NAME = BUILD.parent.name  # the board's, its folder's: the files of its build bear it
GRID = 2.54
PAPER = (420.0, 297.0)  # A3
MARGIN = 15.0
VERSION = 20250114

# mm: JLCPCB's limits for 4 layers with 1 oz copper at no extra cost (its capability page of 2026-12-17)
FAB = {
    "min_clearance": 0.1,
    "min_track_width": 0.09,
    "min_via_diameter": 0.45,
    "min_via_annular_width": 0.125,
    "min_through_hole_diameter": 0.2,
    "min_hole_clearance": 0.2,
    "min_hole_to_hole": 0.2,
    "min_copper_edge_clearance": 0.2,
    # a pad in a copper area with one spoke is joined: Raspberry Pi's regulator areas give some of theirs one, where its
    # board's top-layer ground fill (not ours) adds the second
    "min_resolved_spokes": 1,
}
TRACKS = {"clearance": 0.1, "track_width": 0.127, "via_diameter": 0.45, "via_drill": 0.2}  # mm: what the tracks use


def unique(*key: str) -> str:
    """An ID that stays the same for the same part."""
    return str(uuid.uuid5(uuid.NAMESPACE_URL, "/".join((NAME, *key))))


def sides(part: Part) -> tuple[list[tuple[str, str]], list[tuple[str, str]]]:
    """A part's pins, each with its pad, on its left and on its right."""
    pins = [(name, pad) for name, pads in part.pins.items() for pad in pads]
    half = (len(pins) + 1) // 2
    return pins[:half], pins[half:]


def width(part: Part) -> float:
    """The width of a part's box, on the grid."""
    return GRID * (2 + max(len(n) for n in part.pins) // 2 * (2 if len(part.pins) > len("AB") else 0))


def symbol(part: Part) -> str:
    """The part's symbol: a box with its pins."""
    left, right = sides(part)
    w = width(part)
    pins = []
    for side, x, angle in ((left, -w / 2 - GRID, 0), (right, w / 2 + GRID, 180)):
        for i, (name, pad) in enumerate(side):
            at = f"(at {x:.2f} {-i * GRID:.2f} {angle}) (length {GRID})"
            font = "(effects (font (size 1.27 1.27)))"
            pins.append(f'(pin passive line {at} (name "{name}" {font}) (number "{pad}" {font}))')
    names = "" if len(part.pins) > len("AB") else "(pin_names (hide yes)) (pin_numbers (hide yes))"
    box = f"(rectangle (start {-w / 2:.2f} {GRID / 2}) (end {w / 2:.2f} {-(len(left) - 0.5) * GRID:.2f})"
    return (
        f'(symbol "board:{part.mpn}" {names} (in_bom yes) (on_board yes)'
        f' (property "Reference" "U" (at 0 {GRID:.2f} 0) (effects (font (size 1.27 1.27))))'
        f' (property "Value" "{part.mpn}" (at 0 0 0) (effects (font (size 1.27 1.27))))'
        f' (symbol "{part.mpn}_1_1" {box} (stroke (width 0.2) (type default)) (fill (type background)))'
        f" {' '.join(pins)}))"
    )


def placed(item: Item, x: float, y: float, sheet: str) -> list[str]:
    """A part on its sheet, with a label on each connected pin and a cross on each open one."""
    part = item.part
    w = width(part)
    font = "(effects (font (size 1.27 1.27)))"
    hidden = "(effects (font (size 1 1)) (hide yes))"
    out = [
        (
            f'(symbol (lib_id "board:{part.mpn}") (at {x:.2f} {y:.2f} 0) (unit 1) (in_bom yes) (on_board yes)'
            f' (uuid "{unique(item.ref)}")'
            f' (property "Reference" "{item.ref}" (at {x:.2f} {y - 2 * GRID:.2f} 0) {font})'
            f' (property "Value" "{part.value or part.mpn}" (at {x:.2f} {y - GRID:.2f} 0) {font})'
            f' (property "Footprint" "{part.land}" (at {x:.2f} {y:.2f} 0) {hidden})'
            f' (property "LCSC" "{part.stock}" (at {x:.2f} {y:.2f} 0) {hidden})'
            f' (instances (project "{NAME}" (path "/{unique("root")}/{unique("sheet", sheet)}"'
            f' (reference "{item.ref}") (unit 1)))))'
        )
    ]
    left, right = sides(part)
    for side, dx, angle, justify in ((left, -w / 2 - GRID, 180, "right"), (right, w / 2 + GRID, 0, "left")):
        for i, (_, pad) in enumerate(side):
            at = f"(at {x + dx:.2f} {y + i * GRID:.2f}"
            key = unique(item.ref, pad)
            if pad in item.nets:
                look = f"(effects (font (size 1.27 1.27)) (justify {justify}))"
                out.append(f'(global_label "{item.nets[pad]}" (shape passive) {at} {angle}) {look} (uuid "{key}"))')
            else:
                out.append(f'(no_connect {at}) (uuid "{key}"))')
    return out


def sheet(name: str, items: Iterable[Item]) -> str:
    """A block's sheet, its parts in columns, the large ones first."""
    ordered = sorted(items, key=lambda i: -len(i.part.pins))
    labels = max((len(n) for i in ordered for n in i.nets.values()), default=0) * 1.3
    x, y, widest = MARGIN, MARGIN, 0.0
    body: list[str] = []
    for item in ordered:
        w = width(item.part) + 2 * (GRID + labels)
        high = (max(map(len, sides(item.part))) + 3) * GRID
        if y + high > PAPER[1] - MARGIN:
            x, y, widest = x + widest, MARGIN, 0.0
        at = (round((x + w / 2) / GRID) * GRID, round((y + 2 * GRID) / GRID) * GRID)
        body += placed(item, *at, name)
        y, widest = y + high, max(widest, w)
    symbols = " ".join(symbol(p) for p in {i.part.mpn: i.part for i in ordered}.values())
    return (
        f'(kicad_sch (version {VERSION}) (generator "{NAME}") (uuid "{unique("file", name)}") (paper "A3")'
        f' (title_block (title "{name}")) (lib_symbols {symbols})\n' + "\n".join(body) + ")\n"
    )


def write(circuit: Circuit) -> pathlib.Path:
    """Writes the project; returns the root sheet's file."""
    KICAD.mkdir(exist_ok=True)
    boxes = []
    blocks = itertools.groupby(sorted(circuit.items, key=lambda i: i.block), key=lambda i: i.block)
    for n, (block, items) in enumerate(blocks):
        file = f"{block.replace(' ', '-')}.kicad_sch"
        (KICAD / file).write_text(sheet(block, items))
        y = MARGIN + n * 8 * GRID
        boxes.append(
            f"(sheet (at {MARGIN} {y:.2f}) (size 60 12) (stroke (width 0.2) (type default)) (fill (color 0 0 0 0))"
            f' (uuid "{unique("sheet", block)}")'
            f' (property "Sheetname" "{block}" (at {MARGIN} {y - 1:.2f} 0) (effects (font (size 2 2)) (justify left)))'
            f' (property "Sheetfile" "{file}" (at {MARGIN} {y + 14:.2f} 0) (effects (font (size 1 1)) (hide yes)))'
            f' (instances (project "{NAME}" (path "/{unique("root")}" (page "{n + 2}")))))'
        )
    root = KICAD / f"{NAME}.kicad_sch"
    root.write_text(
        f'(kicad_sch (version {VERSION}) (generator "{NAME}") (uuid "{unique("root")}") (paper "A4") (lib_symbols)\n'
        + "\n".join(boxes)
        + '\n(sheet_instances (path "/" (page "1"))))\n'
    )
    types = {i.part.mpn: symbol(i.part).replace('"board:', '"') for i in circuit.items}
    (KICAD / "board.kicad_sym").write_text(
        f'(kicad_symbol_lib (version {VERSION}) (generator "{NAME}")\n' + "\n".join(types.values()) + ")\n"
    )
    (KICAD / "sym-lib-table").write_text(
        '(sym_lib_table (version 7) (lib (name "board") (type "KiCad") (uri "${KIPRJMOD}/board.kicad_sym") (options "")'
        ' (descr "")))\n'
    )
    # the lands come with the layout
    project = {
        "erc": {"rule_severities": {"footprint_link_issues": "ignore"}},
        "board": {"design_settings": {"rules": FAB}},
        "net_settings": {"classes": [{"name": "Default", **TRACKS}]},
    }
    (KICAD / f"{NAME}.kicad_pro").write_text(json.dumps(project))
    return root


def kicad(*args: str) -> None:
    """Runs KiCad's command line."""
    subprocess.run([CLI, *args], check=True, timeout=120, cwd=KICAD)  # noqa: S603 (fixed arguments of our own)


def build(circuit: Circuit) -> None:
    """Writes the schematic, checks it, and prints it."""
    file = write(circuit).name
    kicad("sch", "erc", "--severity-all", "--exit-code-violations", "-o", "erc.rpt", file)
    kicad("sch", "export", "pdf", "-o", f"{NAME}.pdf", file)
