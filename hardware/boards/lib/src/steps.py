"""The steps of the guidelines from first to last, for the board whose modules the path holds (`main.py`)."""

import sys

import checks
import describe
import fab
import formulas
import layout
import schematic
import simulate
from board import board


def build() -> None:
    """Runs every step and writes the board's `build/`."""
    hints = simulate.hints()
    circuit = board(simulate.values(hints))
    results = [*checks.check(circuit), *formulas.check(circuit)]
    sys.stderr.writelines(f"{r}\n" for r in results)
    if not all(r.holds for r in results):
        sys.exit("a formula's limit isn't kept")
    schematic.build(circuit)
    layout.build(circuit, hints)
    describe.write(circuit, hints, simulate.edges(hints))
    fab.write(circuit)
    fab.picture()
