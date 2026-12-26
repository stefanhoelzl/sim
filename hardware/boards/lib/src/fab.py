"""The fab's files (guideline S-6), as JLCPCB takes them for a quote and an order, in `build/fab/`: the board's Gerber
and drill files in one archive, the parts with the numbers the fab stocks them under, and where each part lies. The fab
reads a part's name only as a letter and a number, so each part gets such a designator, and `names.csv` says which is
which, and `order.md` what the order form is set to. The fab counts some packages' turns from another side than
KiCad (`TURNS`, as its preview of this board showed); its preview is to be looked at again before an order.
"""

import csv
import pathlib
import tempfile
import zipfile
from collections import Counter, defaultdict
from typing import TYPE_CHECKING

from schematic import KICAD, NAME, kicad
from target import BUILD

if TYPE_CHECKING:
    from circuit import Circuit, Item

FAB = BUILD / "fab"
LAYERS = ("F.Cu", "In1.Cu", "In2.Cu", "B.Cu", "F.Paste", "F.SilkS", "B.SilkS", "F.Mask", "B.Mask", "Edge.Cuts")
# What KiCad's exports are asked for, as the fab's guide for KiCad has it
GERBERS = ("--layers", ",".join(LAYERS), "--no-x2", "--no-netlist", "--subtract-soldermask", "--check-zones")
DRILL = ("--excellon-separate-th", "--generate-map", "--map-format", "gerberx2")
PLACES = ("--side", "front", "--format", "csv", "--units", "mm")
COLUMNS = {
    "Ref": "Designator",
    "PosX": "Mid X",
    "PosY": "Mid Y",
    "Side": "Layer",
    "Rot": "Rotation",
}  # KiCad's: the fab's
PARTS = ("Comment", "Designator", "Footprint", "LCSC Part #")
# Degrees the fab's part lies turned against our footprint, counterclockwise, by the fab's number: as the fab's own
# footprint of the part (EasyEDA's) lies against ours, pad by pad. The fab's preview showed the first four so; the
# footprints say the same of them, and the last two besides. Every other part lies as ours does (the target's
# footprint is not in EasyEDA's library: its turn is to be looked at in the preview)
TURNS = {
    "C105188": 180,  # TLV3201, SOT-23-5
    "C2877852": 180,  # TLV75801, SOT-23-5
    "C2681320": 180,  # TPS22917, SOT-23-6
    "C2673275": 270,  # TMUX1511, RSV
    "C3235557": 270,  # TPS2116, SOT-583
    "C7420376": 270,  # SRV05-4, SOT-23-6, drawn a quarter turn from the other SOT-23-6
}

# The picture: one file of the layers one sees from above, the lowest first, as large as the board, in the colours of
# KiCad's own theme, whose dark ground a plot leaves out
PICTURE = (
    "--mode-single",
    "--layers",
    "B.Cu,F.Cu,F.SilkS,Edge.Cuts",
    "--page-size-mode",
    "2",
    "--exclude-drawing-sheet",
    "--theme",
    "KiCad Default",
)
GROUND = "#001023"
# What the order form is set to, where it differs from the form's defaults or decides the price (the human's
# choices of 2026-12-25), and what to look at before paying: `order.md`
ORDER = (
    ("Files", "`gerbers.zip` for the quote; `bom.csv` and `positions.csv` for the assembly"),
    ("Layers", "4"),
    ("Dimensions", "as the form reads them from the Gerbers"),
    ("PCB thickness", "1.6 mm"),
    ("Surface finish", "OSP"),
    ("Outer / inner copper weight", "1 oz / 0.5 oz"),
    ("Specify stackup", "no (the simulation counts on JLC04161H-7628)"),
    ("Via covering", "plugged"),
    ("Min via hole size/diameter", "0.3mm/(0.4/0.45mm): its note allows 0.2 mm holes in 0.45 mm vias at no charge"),
    ("Mark on PCB", "remove mark"),
    ("PCB assembly", "economic, top side, tooling holes added by JLCPCB"),
    ("Parts selection", "by customer; every row of the parts list matched and selected"),
    ("Confirm parts placement", "yes"),
)
LOOK = (
    "In the placement preview each chip's pin-1 dot lies at the board's pin-1 mark (`TURNS` corrects the known ones).",
    'A part the preview draws no body for (one from "My Parts") is checked on the drawing the fab sends to confirm.',
    "`names.csv` says which designator is which part.",
)


def picture() -> pathlib.Path:
    """Draws the board as built, from above, as KiCad's editor shows it: the bottom layer's copper under the top
    layer's, the silkscreen, and the outline, on the editor's dark ground; returns the file, beside the board's.
    """
    target = KICAD / f"{NAME}.svg"
    kicad("pcb", "export", "svg", "--output", str(target), *PICTURE, str(KICAD / f"{NAME}.kicad_pcb"))
    drawn = target.read_text()
    head, mark, rest = drawn.partition("</desc>\n")
    if not mark:
        msg = f"{target.name}: not the picture KiCad draws"
        raise ValueError(msg)
    target.write_text(f'{head}{mark}<rect width="100%" height="100%" fill="{GROUND}"/>\n{rest}')
    return target


def write(circuit: Circuit) -> pathlib.Path:
    """Writes the fab's files for the board as it is built; returns their folder.

    Raises:
        ValueError: a part that has no place on the board, or a place without a part.

    """
    board = str(KICAD / f"{NAME}.kicad_pcb")
    FAB.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as folder:
        kicad("pcb", "export", "gerbers", "--output", f"{folder}/", *GERBERS, board)
        kicad("pcb", "export", "drill", "--output", f"{folder}/", *DRILL, board)
        with zipfile.ZipFile(FAB / "gerbers.zip", "w", zipfile.ZIP_DEFLATED) as archive:
            for file in sorted(pathlib.Path(folder).iterdir()):
                if file.suffix != ".gbrjob":  # KiCad's job file, which the fab's guide leaves out
                    archive.write(file, file.name)
        kicad("pcb", "export", "pos", "--output", f"{folder}/places.csv", *PLACES, board)
        with pathlib.Path(folder, "places.csv").open(newline="") as file:
            places = [{ours: row[theirs] for theirs, ours in COLUMNS.items()} for row in csv.DictReader(file)]
    kinds: dict[str, list[Item]] = defaultdict(list)  # by the fab's number: one row each
    stocked = [item for item in circuit.items if item.part.stock]  # a bare pad is no part to place
    places = [row for row in places if row["Designator"] in {item.ref for item in stocked}]
    for item in stocked:
        kinds[item.part.stock].append(item)
    differ = {item.ref for item in stocked} ^ {row["Designator"] for row in places}
    if differ:
        msg = f"{min(differ)}: on the board or in the circuit, but not in both"
        raise ValueError(msg)
    letters: Counter[str] = Counter()
    names = {}  # each part's designator: its kind's letter and a number, in the order of the names
    for ref in sorted(item.ref for item in stocked):
        letter = ref.split("_")[0]
        letters[letter] += 1
        names[ref] = f"{letter}{letters[letter]}"
    parts = [
        {
            "Comment": items[0].part.value or items[0].part.mpn,
            "Designator": ",".join(names[item.ref] for item in items),
            "Footprint": items[0].part.land.split(":")[1],
            "LCSC Part #": stock,
        }
        for stock, items in sorted(kinds.items())
    ]
    _table(FAB / "bom.csv", PARTS, parts)
    stocks = {item.ref: item.part.stock for item in circuit.items}
    for row in places:  # by its name still, for the footprint
        turn = float(row["Rotation"]) + TURNS.get(stocks[row["Designator"]], 0)
        row |= {"Designator": names[row["Designator"]], "Rotation": f"{turn % 360:.1f}"}
    _table(FAB / "positions.csv", tuple(COLUMNS.values()), places)
    _table(
        FAB / "names.csv",
        ("Designator", "Name"),
        [{"Designator": number, "Name": ref} for ref, number in names.items()],
    )
    rows = "".join(f"| {setting} | {value} |\n" for setting, value in ORDER)
    look = "".join(f"- [ ] {line}\n" for line in LOOK)
    text = f"# {NAME}: the order at JLCPCB\n\n| Setting | Value |\n|---|---|\n{rows}\nBefore paying:\n\n{look}"
    (FAB / "order.md").write_text(text)
    return FAB


def _table(path: pathlib.Path, columns: tuple[str, ...], rows: list[dict[str, str]]) -> None:
    """A table as the fab reads it."""
    with path.open("w", newline="") as file:
        writer = csv.DictWriter(file, columns)
        writer.writeheader()
        writer.writerows(rows)
