"""The form of a board's inputs (guidelines I-1 to I-3): a role, and a test unit. The board's own are in its `roles.py`
and its `units.py`.
"""

import re
from collections.abc import Mapping
from dataclasses import dataclass
from enum import Enum, auto
from typing import TYPE_CHECKING

from target import pin_data

if TYPE_CHECKING:
    from classes import Class, Needs
    from supply import Supply


class Driver(Enum):
    """Who drives a line."""

    TARGET = auto()
    TESTER = auto()
    BOTH = auto()


@dataclass(frozen=True)
class Role:
    """A pin's function as the datasheet names it, without its peripheral: `TX` of USART1 is USART1_TX. The test unit
    gives the peripherals, unless the role has one of its own. Another role only where the pin or the classes differ.
    """

    function: str
    classes: tuple[Class, ...]
    driver: Driver
    peripheral: str | None = None
    measured: bool = False  # needs a tester pin that measures voltages
    five_volts: bool = False  # carries 5 V
    follows: tuple[Role, ...] = ()  # the roles the tester reacts to on this one
    apart: bool = False  # runs on its own time: another tester than the unit's may have it, however fast the unit is
    still: bool = False  # stands still while the unit's other lines run: their time says nothing about its own

    def pins(self, peripheral: str) -> frozenset[str]:
        """The target pins that can take the role.

        Raises:
            ValueError: the target's pin data knows no such function.

        """
        wanted = re.compile(f"{self.peripheral or peripheral}_{self.function}")
        found = frozenset(p for p, functions in pin_data().items() if any(map(wanted.fullmatch, functions)))
        if not found:
            msg = f"no pin has {wanted.pattern}"
            raise ValueError(msg)
        return found


@dataclass(frozen=True)
class TestUnit:
    """One test."""

    name: str
    peripherals: tuple[str, ...]
    roles: tuple[Role, ...]
    needs: Needs
    supply: tuple[Supply, ...] = ()

    def options(self) -> dict[str, tuple[frozenset[str], ...]]:
        """Per peripheral, the target pins of each role, in the roles' order."""
        return {p: tuple(role.pins(p) for role in self.roles) for p in self.peripherals}


type Tests = Mapping[str, tuple[Role, ...]]


def units(prefix: str, peripherals: tuple[str, ...], needs: Needs, tests: Tests, *supply: Supply) -> list[TestUnit]:
    """Tests with the same peripherals, needs, and supply."""
    return [TestUnit(f"{prefix} {name}", peripherals, roles, needs, supply) for name, roles in tests.items()]
