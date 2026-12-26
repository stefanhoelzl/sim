"""The circuit classes and the measures. The human approved each one; a new one needs the same (guideline U-2). The
supply switches, approved likewise, are each board's own (its `supply.py`).
"""

from dataclasses import dataclass
from enum import Enum, auto


class Node(Enum):
    """Where a part of a class connects."""

    PIN = auto()  # the target's pin
    TESTER = auto()  # the tester's pin
    CONTROL = auto()  # a tester pin that switches something
    OTHER_PIN = auto()  # the target pin this one is joined with
    GND = auto()


class Kind(Enum):
    """What a part is."""

    RESISTOR = auto()
    CAPACITOR = auto()
    CRYSTAL = auto()
    SWITCH = auto()
    COMPARATOR = auto()


@dataclass(frozen=True)
class Part:
    """One part of a class between two nodes; an optional one is left out where the simulation shows no need for it."""

    kind: Kind
    a: Node
    b: Node
    optional: bool = False


@dataclass(frozen=True)
class Class:
    """A building block of the circuit at a target pin. A pin's circuit is the sum of the classes its roles need."""

    name: str
    parts: tuple[Part, ...]


# The line between the target pin and the tester pin. The firmware uses the slow, weak pin settings unless a test unit
# needs fast edges.
DIGITAL = Class("digital", (Part(Kind.RESISTOR, Node.PIN, Node.TESTER, optional=True),))
# The pull inside the chips, if it is fast enough; else a resistor to a control pin, which switches it on.
PULL_UP = Class("pull-up", (Part(Kind.RESISTOR, Node.PIN, Node.CONTROL, optional=True),))
# For the CC lines: two resistors divide what is sent down to the low swing, each on a tester pin of its own, so that
# they let go between frames; a comparator receives; the role resistor shows a source (driven high) or a device (low).
USB_PD = Class(
    "USB-PD",
    (
        Part(Kind.RESISTOR, Node.PIN, Node.CONTROL),
        Part(Kind.RESISTOR, Node.PIN, Node.CONTROL),
        Part(Kind.COMPARATOR, Node.PIN, Node.CONTROL),
        Part(Kind.RESISTOR, Node.PIN, Node.CONTROL),
    ),
)
# Joins D+ with D- for the charger detection.
CONNECT_TWO_LINES = Class("connect two lines", (Part(Kind.SWITCH, Node.PIN, Node.OTHER_PIN),))
# The crystal stays at its pins; the switch cuts the tester's line off while it runs.
CRYSTAL = Class(
    "crystal",
    (
        Part(Kind.CRYSTAL, Node.PIN, Node.OTHER_PIN),
        Part(Kind.CAPACITOR, Node.PIN, Node.GND, optional=True),
        Part(Kind.SWITCH, Node.PIN, Node.TESTER),
    ),
)
# The classes that can't be on one pin
CONFLICTS = frozenset(
    frozenset(pair)
    for pair in (
        (USB_PD, PULL_UP),
        (USB_PD, CONNECT_TWO_LINES),
        (USB_PD, CRYSTAL),
        (CRYSTAL, PULL_UP),
        (CRYSTAL, CONNECT_TWO_LINES),
    )
)


@dataclass(frozen=True)
class Needs:
    """What has to hold on a test unit's lines, beside the two measures of every line: voltage and current stay within
    what both chips withstand, and the receiver clearly reads a 0 as 0 and a 1 as 1.
    """

    delay: float | None = None  # s: a new level arrives at the receiver within it
    voltage: float | None = None  # V: how accurately the tester measures the target's output
    fast_edges: bool = False  # the firmware sets the target's pins to their fastest
