"""The target of this board, the STM32U585 in its LQFP-144 with the switching regulator: its part, its pins as ST's
pin data gives them, where ST's IBIS file is, and the chip's own numbers. And the board's folders.

The IBIS file is checked in, `models/`, with the Readme.txt of ST's archive, which holds its licence: ST hands the
archive (st-stm32u585-ibis in sources/manifest.toml) out to a browser only, so no build could fetch it.
"""

import functools
import pathlib
import xml.etree.ElementTree as ET

from cache import download
from parts import Part

BUILD = pathlib.Path(__file__).parents[1] / "build"  # what `./x board build` writes
LAYOUTS = pathlib.Path(__file__).with_name("layouts")  # the layouts of this target's own circuits
# st-open-pin-data-stm32u585zitxq-7d1f151 in sources/manifest.toml, pinned as a download in env/versions.toml
PIN_DATA = download("st-open-pin-data-stm32u585zitxq")
IBIS = pathlib.Path(__file__).parents[1] / "models" / "stm32u575_585_lqfp144_smps.ibs.xz"
FAMILY = "io8_100m_ft"  # for a pin the file gives no model (PA15 and PB15): the plain 5 V tolerant pad
V_LOWER = {"slow": 2.24, "fast": 2.37}  # the lower supply: 2.3 V by its divider, 1 % parts and the reference's 1 %
LEVELS = {"3.3V": False, "2.3V": True}  # the supply's levels, and whether each is the lower one
# What feeds a pin's output, where it isn't VDD (DS13086 §3.9.1 and §3.9.2). VBAT's pins run from VDD while that is on
FED_BY = {"PG([2-9]|1[0-5])": "VDDIO2", "PC1[345]": "VBAT", "PA1[12]": "VDDUSB"}
# DS13086 Tables 27 and 95: the pin's rating over its supply, and its input levels as parts of it
TARGET_LEAST, TARGET_OVER, TARGET_MOST = -0.3, 4.0, 6.0  # V
TARGET_LOW, TARGET_HIGH = 0.3, 0.7
PULL = {"slow": 50e3, "fast": 30e3}  # Ohm: a pin's own pull-up (DS13086 Table 95: 30 to 50 kOhm)
USB_DOWN = {"PA11": 14.25e3, "PA12": 14.25e3}  # Ohm: the host's least pull-down on D+ and D- (USB 2.0 §7.1.5)
FAST_AT_RESET = {"PA13", "PB3"}  # SWDIO and JTDO drive at the fastest setting before any firmware runs (RM0456 §13.4.3)
SOURCE = 15e3  # Ohm, about what the DAC has without its buffer, the weakest of the measured outputs
MEASURED = 2.5  # V, the highest level a test measures: VREFBUF's


@functools.cache
def pin_data() -> dict[str, frozenset[str]]:
    """Each pin's functions, and two more: PIN_ with its name, and GPIO_ with its number, which is its EXTI line."""
    out = {}
    for pin in ET.parse(PIN_DATA).getroot().findall("{*}Pin"):  # noqa: S314 (pinned by its sha256)
        name = pin.attrib["Name"].split("-")[0].split(" ")[0]
        signals = pin.findall("{*}Signal")
        functions = {s.attrib["Name"].replace("AUDIOCLK", "RCC_AUDIOCLK") for s in signals} | {f"PIN_{name}"}
        if "GPIO" in functions:
            functions.add(f"GPIO_{name[2:]}")
        if any(s.attrib.get("IOModes", "").startswith("LPInput") for s in signals):
            functions.add("LPGPIO1_P")
        out[name] = frozenset(functions)
    return out


@functools.cache
def pin_numbers() -> dict[str, tuple[str, ...]]:
    """Each pin's numbers on the package; the supply pins share a name."""
    out: dict[str, tuple[str, ...]] = {}
    for pin in ET.parse(PIN_DATA).getroot().findall("{*}Pin"):  # noqa: S314 (pinned by its sha256)
        name = pin.attrib["Name"].split("-")[0].split(" ")[0]
        out[name] = (*out.get(name, ()), pin.attrib["Position"])
    return out


def positions() -> dict[str, int]:
    """Each pin's number, counted around the package."""
    return {name: int(numbers[0]) for name, numbers in pin_numbers().items()}


TARGET = Part("STM32U585ZIT6Q", "C5271030", "Package_QFP:LQFP-144_20x20mm_P0.5mm", pin_numbers())
