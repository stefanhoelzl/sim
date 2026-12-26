"""The circuit's form (guideline S-2): a part on the board with the nets on its pads, the board's parts, and the
layout a part stands in. `board.py` puts the whole board together.

A line's net is the target pin's name. Behind a part that parts the line, the tester's side ends in _T.
"""

from dataclasses import dataclass, field, replace
from typing import TYPE_CHECKING

import parts as p

if TYPE_CHECKING:
    from classes import Class
    from supply import Supply

GND, V5, V3, V2 = "GND", "+5V", "+3V3", "+2V3"


@dataclass(frozen=True)
class Item:
    """A part on the board: its reference, its type, and the net of each pad. A pad without a net stays open. `at`
    names the chip and its pin the part belongs to, where the net alone doesn't say it.
    """

    ref: str
    part: p.Part
    nets: dict[str, str]
    block: str
    at: str = ""
    layout: str = ""  # its layout and its part in it, "name:reference", in front of the target pin `at` names


@dataclass
class Circuit:
    """The board's parts. `values` holds what the simulation gives (guideline S-4): the resistor of an optional part,
    by target pin and class; without one the part isn't there.
    """

    values: dict[tuple[str, Class], str] = field(default_factory=dict)
    items: list[Item] = field(default_factory=list)
    block: str = ""

    def add(self, ref: str, part: p.Part, at: str = "", layout: str = "", **nets: str) -> None:
        """Puts a part on the board; the nets by pin name.

        Raises:
            ValueError: the part has no such pin, or the reference is taken.

        """
        unknown = sorted(nets.keys() - part.pins.keys())
        if unknown or any(i.ref == ref for i in self.items):
            msg = f"{ref}: no pin {', '.join(unknown)}" if unknown else f"{ref}: twice"
            raise ValueError(msg)
        pads = {pad: net for name, net in nets.items() for pad in part.pins[name]}
        self.items.append(Item(ref, part, pads, self.block, at, layout))

    def r(self, name: str, value: str, a: str, b: str) -> None:
        """A resistor."""
        self.add(f"R_{name}", p.RESISTORS[value], **{"1": a, "2": b})

    def c(self, name: str, net: str, *values: str, at: str = "") -> None:
        """Capacitors from a net to GND."""
        for i, value in enumerate(values, 1):
            self.add(
                f"C_{name}_{i}" if len(values) > 1 else f"C_{name}", p.CAPACITORS[value], at, **{"1": net, "2": GND}
            )

    def nets(self) -> dict[str, list[tuple[str, str]]]:
        """Each net's pads."""
        out: dict[str, list[tuple[str, str]]] = {}
        for i in self.items:
            for pad, net in i.nets.items():
                out.setdefault(net, []).append((i.ref, pad))
        return out


def switch(s: Supply) -> str:
    """The net of the tester pin that switches a supply."""
    return f"SWITCH_{s.name}"


def lay(c: Circuit, name: str, at: str, roles: dict[str, str]) -> None:
    """Puts parts into a layout, each in its role: in front of a target pin (`at` its name), or around a chip (`at` the
    chip's reference).
    """
    at = at if any(i.ref == at for i in c.items) else f"U_TARGET.{at}"
    c.items = [replace(i, at=at, layout=f"{name}:{roles[i.ref]}") if i.ref in roles else i for i in c.items]
