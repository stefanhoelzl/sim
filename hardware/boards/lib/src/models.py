"""How the parts behave in the simulation: each as a piece of an ngspice netlist.

The target's pins come from its IBIS file (the board's `target.py`), the testers' from the RP2350 datasheet. Each has
two ends: fast (strong, high supply, cold) and slow (weak, low supply, hot).
"""

import functools
import itertools
import lzma
import math
import re
from dataclasses import dataclass
from typing import Literal

from target import FAMILY, IBIS
from target import PULL as TARGET_PULL

type End = Literal["fast", "slow"]
type Speed = Literal["ls", "ms", "fs", "hs"]  # OSPEEDR 00 to 11

COLUMN = {"slow": 1, "fast": 2}  # IBIS: typical, min, max
TABLES = ("pulldown", "pullup", "gnd_clamp", "power_clamp")

# The 3.3 V rail at its ends: the LDO's 1.5 % (SBVS322C §5.5)
V3 = {"slow": 3.3 * 0.985, "fast": 3.3 * 1.015}

# An RP2350 GPIO (datasheet Table 1683: 0.5 V at the drive's current; Table 1680: the pin's ratings). The edge and the
# fast end's impedance, half the stated limit, are assumptions: Raspberry Pi publishes no model.
DRIVE = 2e-3  # A, the weakest setting
TESTER_OHM = {"slow": 0.5 / DRIVE, "fast": 0.5 / DRIVE / 2}
TESTER_EDGE = {"slow": 6e-9, "fast": 2e-9}  # s, the slow slew setting
TESTER_F = 5e-12
TESTER_LOW, TESTER_HIGH = 0.8, 2.0  # V: VIL, VIH
TESTER_LEAST, TESTER_MOST = -0.5, 5.5  # V, GPIO0 to 39 with the tester on
TESTER_MEASURING_MOST = V3["slow"] + 0.5  # V, GPIO40 to 47
# Both chips' own pull-ups together (the target's; RP2350 datasheet Table 1683: 32 to 86 kOhm)
TESTER_PULL = {"slow": 86e3, "fast": 32e3}
PULL = {end: 1 / (1 / TARGET_PULL[end] + 1 / TESTER_PULL[end]) for end in ("slow", "fast")}
# What else hangs on a line: a TMUX1511 channel (SCDS390B §5.5), a switch that is off, a comparator's input, and a
# crystal's pin
SWITCH_OHM, SWITCH_F = 4.5, 4e-12
HANGING = {"TPS22917DBVR": 50e-12, "TLV3201AIDBVR": 4e-12}
CRYSTAL_F = 3e-12

# The track: 0.15 mm wide over a plane at 0.21 mm, er 4.4 (JLC04161H-7628): IPC-2141's microstrip
WIDTH, HEIGHT, THICKNESS, ER = 0.15, 0.21, 0.035, 4.4
OHM = 87 / math.sqrt(ER + 1.41) * math.log(5.98 * HEIGHT / (0.8 * WIDTH + THICKNESS))
DELAY = 3.34e-12 * math.sqrt(0.475 * ER + 0.67)  # s/mm
COPPER = 1.72e-5 / (WIDTH * THICKNESS)  # Ohm/mm
SECTION = 20  # mm: far shorter than any edge is long


@dataclass(frozen=True)
class Pad:
    """A target pin's IBIS data at one end: its tables as (V, A) pairs, its edge, its die, and its package."""

    tables: dict[str, tuple[tuple[float, float], ...]]
    rise: float  # s, the whole edge
    fall: float
    die: float  # F
    package: tuple[float, float, float]  # Ohm, H, F


@functools.cache
def _ibis() -> list[str]:
    return lzma.decompress(IBIS.read_bytes()).decode("latin-1").splitlines()


def number(text: str) -> float:
    """An IBIS number: `3.3pF`, `-31.1mA`."""
    m = re.fullmatch(r"([-+.\dE]+)([fpnumk]?)(?:[AFHVs]|Ohm)?", text)
    if not m:
        msg = f"no number: {text}"
        raise ValueError(msg)
    return float(m[1]) * {"": 1, "k": 1e3, "m": 1e-3, "u": 1e-6, "n": 1e-9, "p": 1e-12, "f": 1e-15}[m[2]]


@functools.cache
def pad(pin: str, speed: Speed, volts: Literal["3v3", "1v8"], end: End) -> Pad:
    """A target pin's data: the pin's row gives its package and its family, the family and the setting its model.

    Raises:
        KeyError: the file has no such model.

    """
    lines = _ibis()
    row = next(x.split() for x in lines if re.match(rf"\d+ {re.escape(pin)}\b", x))
    family = row[2] if row[2] != "nc" else FAMILY
    start = lines.index(next(x for x in lines if re.match(rf"\[Model Selector\] {family}\s*$", x)))
    wanted = re.compile(rf"(\S+_{speed}_{volts})\s")
    model = next((m[1] for x in lines[start + 1 : start + 80] if (m := wanted.match(x))), None)
    if model is None:
        msg = f"{pin}: no model for {speed} at {volts}"
        raise KeyError(msg)
    tables: dict[str, list[tuple[float, float]]] = {t: [] for t in TABLES}
    section, die, edges = "", 0.0, {"r": 0.0, "f": 0.0}
    first = lines.index(next(x for x in lines if re.match(rf"\[Model\]\s+{model}\s*$", x))) + 1
    for x in lines[first:]:
        if x.startswith("[Model]"):
            break
        if x.startswith("["):
            section = x[1 : x.index("]")].lower()
        elif x.startswith("C_comp"):
            die = number(x.split()[1 + COLUMN[end]])
        elif x.startswith("dV/dt_"):
            edges[x[6]] = number(x.split()[1 + COLUMN[end]].split("/")[1]) / 0.6  # stated from 20 to 80 %
        elif section in tables and re.match(r"\s*[-\d]", x):
            v = x.split()
            tables[section].append((float(v[0]), number(v[1 + COLUMN[end]])))
    package = (float(row[3]), float(row[4]), float(row[5]))
    return Pad({k: thin(v) for k, v in tables.items()}, edges["r"], edges["f"], die, package)


def thin(table: list[tuple[float, float]], step: float = 1e-5) -> tuple[tuple[float, float], ...]:
    """A table without the points a straight line gives as well (to `step` A)."""
    if not table:
        return ()
    table = sorted(table)
    out = [table[0]]
    for before, here, after in zip(table, table[1:], table[2:], strict=False):
        span = after[0] - out[-1][0]
        line = out[-1][1] + (after[1] - out[-1][1]) * (here[0] - out[-1][0]) / span
        if abs(line - here[1]) > step or abs(before[1] - 2 * here[1] + after[1]) > step:
            out.append(here)
    return (*out, table[-1])


def current(table: tuple[tuple[float, float], ...], volts: str) -> str:
    """A table as ngspice's piecewise linear function of a voltage."""
    if not table:
        return "0"
    return f"pwl({volts}, {', '.join(f'{v:g}, {i:.5g}' for v, i in table)})"


def track(a: str, b: str, length: float, name: str = "track") -> list[str]:
    """A track as a ladder of short sections, each its resistance, inductance, and capacitance; `name` keeps the nodes
    of two tracks in one netlist apart.
    """
    count = math.ceil(length / SECTION)
    part = length / count
    nodes = [a, *(f"{name}{i}" for i in range(1, count)), b]
    out: list[str] = []
    for i, (x, y) in enumerate(itertools.pairwise(nodes)):
        out += [
            f"R{name}{i} {x} {name}bend{i} {COPPER * part:.4g}",
            f"L{name}{i} {name}bend{i} {y} {OHM * DELAY * part:.4g}",
            f"C{name}{i} {y} 0 {DELAY / OHM * part:.4g}",
        ]
    return out
