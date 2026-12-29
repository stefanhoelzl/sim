"""The target of this board, the MCXN947 in its HDQFP-172: its part, its pins, and the chip's own numbers. And the
board's folders.

The functions of the port pins are NXP's pin data, as Zephyr's hal_nxp has it: the header of the BGA-184 part, less what
the header of this package takes away (nxp-hal-mcxn947vdf-pinctrl and nxp-hal-mcxn947vpb-pinctrl in
sources/manifest.toml). Neither has the numbers of the pins or the pins without a port: those are the data sheet's
(MCXNP184M150F70 rev. 9, Table 93).

The IBIS file is checked in, `models/`: no build could fetch NXP's archive (nxp-mcx-n94x-n54x-ibis in
sources/manifest.toml).
"""

import functools
import lzma
import pathlib
import re

from cache import download
from parts import Part

BUILD = pathlib.Path(__file__).parents[1] / "build"  # what `./x board build` writes
LAYOUTS = pathlib.Path(__file__).with_name("layouts")  # the layouts of this target's own circuits
PIN_DATA = download("nxp-hal-mcxn947vdf-pinctrl")
LEFT_OUT = download("nxp-hal-mcxn947vpb-pinctrl")  # the functions this package hasn't
# NXP's IBIS files: none is for this package. The pads are the same in all; the package is taken as the worst of the
# HLQFP-100's leads, longer than this one's
IBIS = pathlib.Path(__file__).parents[1] / "models" / "n9xx_150mhz_100hlqfp_14x14_p02g.ibs.xz"
SPEEDS = ("sr1", "sr0")  # the slow and the fast slew rate (SRE); the firmware takes the slower that is in time
# The pads' models by port, and of the pins of another type than their port's (DS Table 93, "Pad type": MED, FAST, SLOW,
# AON; MED+I2C and MED+I2C+I3C; RST). The analog and the USB pins, which have none, are taken as medium pads
PADS = {"P0": "50mhz", "P1": "50mhz", "P2": "100mhz", "P3": "100mhz", "P4": "25mhz", "P5": "aon"}
PADS |= dict.fromkeys(("RESET_B", "P5_2"), "rst")
PADS |= dict.fromkeys(("P0_4", "P0_5", "P0_16", "P0_17", "P0_20", "P0_21"), "i2c")
PADS |= dict.fromkeys(("P1_0", "P1_1", "P1_8", "P1_9", "P1_16", "P1_17"), "i2c")
# The data sheet's section 3 and Table 8: the pin's rating, over its supply and at most, and its input levels as parts
# of its supply
TARGET_LEAST, TARGET_OVER, TARGET_MOST = -0.3, 0.3, 3.63  # V
TARGET_LOW, TARGET_HIGH = 0.3, 0.7
PULL = {"slow": 75e3, "fast": 33e3}  # Ohm: a pin's own pull-up (33 to 75 kOhm)
# Ohm: the host's least pull-down on D+ and D- (USB 2.0 §7.1.5)
USB_DOWN = dict.fromkeys(("USB0_DP", "USB0_DM", "USB1_DP", "USB1_DM"), 14.25e3)
SOURCE = 250.0  # Ohm, the operational amplifiers', the weakest of the measured outputs (DS, their output resistance)
MEASURED = 2.1  # V, the highest level a test measures: VREF_OUT's (DS Table 64)
# SWDIO and SWO: their settings at reset are the fast slew rate and the strong drive (RM 75.6.1.11, 75.6.1.13)
FAST_AT_RESET = {"P0_0", "P0_2"}
# The pins from 1 to 172, counterclockwise, a side's 43 after the other's
PACKAGE = """
    P1_9 P1_10 P1_11 P1_12 P1_13 P1_14 P1_15 P1_16 P1_17 P1_18 P1_19
    RESET_B P1_30 P1_31 VSS VDD_CORE VDD_LDO_CORE VDD VDD_P2 P2_0 P2_1 P2_2
    P2_3 P2_4 P2_5 VSS VDD_P2 P2_6 P2_7 P2_8 P2_9 P2_10 P2_11
    VSS VDD_P2 VDD_P4 VSS_P4 P4_0 ANA_0 ANA_1 P4_1 P4_2 P4_3
    P4_4 ANA_4 ANA_5 P4_5 ANA_6 P4_6 P4_7 ANA_7 VDD_ANA VREFH VREFL
    VSS_P4 VDD_P4 P4_12 P4_13 ANA_14 P4_14 P4_15 P4_16 P4_17 ANA_18 P4_18
    P4_19 P4_20 P4_21 ANA_22 P4_22 P4_23 VSS_P4 VDD_P4 USB1_DP USB1_DM USB1_VBUS
    VSS VDD_USB USB0_DM USB0_DP VSS VDD_BAT P5_0 P5_1 P5_2 P5_3
    P5_4 P5_5 P5_6 P5_7 P5_8 P5_9 VSS_DCDC VSS_DCDC DCDC_LX DCDC_LX VDD_DCDC
    VDD_LDO_SYS VDD_SYS P3_23 P3_22 P3_21 P3_20 VSS VDD_CORE VDD_P3 P3_17 P3_16
    P3_15 P3_14 P3_13 P3_12 VSS VDD_P3 P3_11 P3_10 P3_9 P3_8 P3_7
    P3_6 VSS VDD_P3 P3_5 P3_4 P3_3 P3_2 P3_1 P3_0 VDD_P3
    VDD VSS P0_0 P0_1 P0_2 P0_3 P0_4 P0_5 P0_6 P0_7 P0_8
    P0_9 P0_10 P0_11 VDD VSS P0_12 P0_13 P0_14 P0_15 P0_16 P0_17
    P0_18 P0_19 P0_20 P0_21 P0_22 P0_23 P0_24 P0_25 P0_26 P0_27 P1_0
    P1_1 P1_2 P1_3 VDD VSS P1_4 P1_5 P1_6 P1_7 P1_8
"""
PINS = PACKAGE.split()
# What feeds a pin's output, where it isn't VDD (DS Table 93, "IO Supply")
FED_BY = {r"P2_\d+": "VDD_P2", r"P5_\d+": "VDD_BAT", "USB[01]_D[PM]": "VDD_USB"}
# The port at VDD_BAT stays at 3.3 V when VDD is lowered; VDD_P2's switch takes its supply from VDD
OWN_SUPPLY = {name for name in PINS if name.startswith("P5_")}
# What the pins without a port do
ANALOG = {
    "ANA_0": ("ADC0_A0",),
    "ANA_1": ("ADC0_B0",),
    "ANA_4": ("ADC1_A0",),
    "ANA_5": ("ADC1_B0",),
    "ANA_6": ("DAC2_OUT", "ADC0_A3", "ADC1_A3"),
    "ANA_7": ("VREF_IN", "VREF_OUT", "ADC0_A7", "ADC1_A7"),
    "ANA_14": ("OPAMP0_INN",),
    "ANA_18": ("OPAMP1_INN",),
    "ANA_22": ("OPAMP2_INN",),
}

# Functions that only the pin tables of the manual name (RM Table 119)
MORE = {"P1_0": ("LPTMR0_ALT3",), "P1_8": ("LPTMR1_ALT3",)}


@functools.cache
def ibis() -> list[str]:
    """The lines of the IBIS file."""
    return lzma.decompress(IBIS.read_bytes()).decode("latin-1").splitlines()


def pad_model(pin: str, speed: str, volts: str) -> tuple[str, tuple[float, float, float]]:
    """A pin's model in the IBIS file at a slew rate and a supply (3v3 or 1v8), and its package's part (Ohm, H, F). The
    drive strength is what the data sheet's edges are stated for (DS Table 28): normal at 3.3 V, high below 2.7 V, and
    high for the pins that are so at reset.
    """
    high = int(volts == "1v8" or pin in FAST_AT_RESET)
    pad = PADS.get(pin) or PADS.get(pin[:2], "50mhz")
    setting = {"aon": "", "rst": "", "i2c": f"_ds0{high}_ds10_{speed}"}.get(pad, f"_ds{high}_{speed}")
    # typical, least, most: the most
    ohm, henry, farad = (float(next(x for x in ibis() if x.startswith(f"{v}_pkg")).split()[3]) for v in "RLC")
    return f"p_io_{pad}{setting}_{'3p3v' if volts == '3v3' else '1p8v'}_mio", (ohm, henry, farad)


@functools.cache
def pin_data() -> dict[str, frozenset[str]]:
    """Each pin's functions, and more: PIN_ with its name, and for a port's pin GPIO_ with its number in the port and
    CHIP_ with each function, for the functions that name no peripheral (CHIP_CLKOUT).
    """
    gone = set(re.findall(r"#undef (\w+)", LEFT_OUT.read_text()))
    found: dict[str, set[str]] = {name: {f"PIN_{name}", *ANALOG.get(name, ()), *MORE.get(name, ())} for name in PINS}
    for macro, port, pin in re.findall(r"#define (\w*?PIO(\d)_(\d+)) N9X_MUX", PIN_DATA.read_text()):
        if macro not in gone:
            function = macro.removesuffix(f"PIO{port}_{pin}").removesuffix("_")
            more = {function, f"CHIP_{function}"} if function else {f"GPIO_{pin}"}
            found[f"P{port}_{pin}"] |= more
    return {name: frozenset(functions) for name, functions in found.items()}


@functools.cache
def pin_numbers() -> dict[str, tuple[str, ...]]:
    """Each pin's numbers on the package; the supply pins share a name."""
    out: dict[str, tuple[str, ...]] = {}
    for number, name in enumerate(PINS, 1):
        out[name] = (*out.get(name, ()), str(number))
    return out


TARGET = Part("MCXN947VPBT", "C43382225", "lands:NXP_SOT1940-1_HDQFP-172", pin_numbers())
