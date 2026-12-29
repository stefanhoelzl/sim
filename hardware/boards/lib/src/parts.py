"""The part types: one entry each, with its pins, its land, and the number the fab stocks it under. The target is the
board's own (its `target.py`).
"""

import pathlib
import re
from dataclasses import dataclass, field, replace

from cache import KICAD

SYMBOLS = pathlib.Path(KICAD, "share/kicad/symbols")


@dataclass(frozen=True)
class Part:
    """A part type. `pins`: each pin name's pads."""

    mpn: str
    stock: str
    land: str
    pins: dict[str, tuple[str, ...]] = field(hash=False)
    value: str = ""


def two(*names: str) -> dict[str, tuple[str, ...]]:
    """The pins of a part whose pads count from 1."""
    return {n: (str(i),) for i, n in enumerate(names, 1)}


def symbol(library: str, name: str) -> dict[str, tuple[str, ...]]:
    """The pins of KiCad's symbol: each name's pads."""
    text = (SYMBOLS / f"{library}.kicad_symdir" / f"{name}.kicad_sym").read_text()
    pins: dict[str, tuple[str, ...]] = {}
    for pin, pad in re.findall(r'\(pin .*?\(name "([^"]*)".*?\(number "([^"]*)"', text, re.DOTALL):
        key = pin.split("/ADC")[0]
        pins[key] = (*pins.get(key, ()), pad)
    return pins


R0402, C0402, C0603, C0805 = (
    "Resistor_SMD:R_0402_1005Metric",
    "Capacitor_SMD:C_0402_1005Metric",
    "Capacitor_SMD:C_0603_1608Metric",
    "Capacitor_SMD:C_0805_2012Metric",
)
AB = two("1", "2")


def _passive(mpn: str, stock: str, land: str, value: str) -> tuple[str, Part]:
    return value, Part(mpn, stock, land, AB, value)


# The fab's basic parts, by value
RESISTORS = dict(
    (
        _passive("0402WGF220JTCE", "C25092", R0402, "22"),
        _passive(
            "0603WAF270JT5E", "C25190", "Resistor_SMD:R_0603_1608Metric", "27"
        ),  # RP2350's USB (datasheet Table 1678)
        _passive("0402WGF330JTCE", "C25105", R0402, "33"),
        _passive("0402WGF499JTCE", "C25120", R0402, "49.9"),
        _passive("0402WGF1000TCE", "C25076", R0402, "100"),
        _passive("0402WGF1200TCE", "C25079", R0402, "120"),
        _passive("0402WGF2000TCE", "C25087", R0402, "200"),
        _passive("0603WAF2700T5E", "C22966", "Resistor_SMD:R_0603_1608Metric", "270"),
        _passive("0402WGF3300TCE", "C25104", R0402, "330"),
        _passive("0402WGF4700TCE", "C25117", R0402, "470"),
        _passive("0402WGF1501TCE", "C25867", R0402, "1.5k"),
        _passive("0402WGF4701TCE", "C25900", R0402, "4.7k"),
        _passive("0402WGF5101TCE", "C25905", R0402, "5.1k"),
        _passive("0402WGF9101TCE", "C25926", R0402, "9.1k"),
        _passive("0402WGF1002TCE", "C25744", R0402, "10k"),
        _passive("0402WGF1502TCE", "C25756", R0402, "15k"),
        _passive("0402WGF5102TCE", "C25794", R0402, "51k"),
        _passive("0402WGF1003TCE", "C25741", R0402, "100k"),
    )
)
CAPACITORS = dict(
    (
        _passive("CL05C100JB5NNNC", "C32949", C0402, "10p"),
        _passive("0402CG150J500NT", "C1548", C0402, "15p"),
        _passive("0402CG101J500NT", "C1546", C0402, "100p"),
        _passive("CL05B104KO5NNNC", "C1525", C0402, "100n"),
        _passive("CL05B224KO5NNNC", "C16772", C0402, "220n"),
        _passive("CL05A105KA5NQNC", "C52923", C0402, "1u"),
        _passive("CL10A225KO8NNNC", "C23630", C0603, "2.2u"),
        _passive("CL05A475MP5NRNC", "C23733", C0402, "4.7u"),
        _passive("CL21A106KAYNNNE", "C15850", C0805, "10u"),
    )
)

# The testers' small parts on Raspberry Pi's footprints, so that its layout fits them (src/layouts/rp2350)
TESTER_PARTS = {
    "100n": replace(CAPACITORS["100n"], land="lands:generic_capc1005x50"),
    "4.7u": replace(CAPACITORS["4.7u"], land="lands:generic_capc1005x50"),
    "4.7u wide": replace(CAPACITORS["4.7u"], land="lands:generic_capc1005x50_wide"),
    "33": replace(RESISTORS["33"], land="lands:generic_resc1005x35"),
}
TESTER = Part(
    "RP2350B",
    "C42415655",
    "lands:rpi_rp2350b_vias",  # Raspberry Pi's, from its minimal board (src/lands/LICENSE-RPI.txt)
    symbol("MCU_RaspberryPi", "RP2350B"),
)
CORE_LDO = Part(  # 1.1 V, SBVS320D Table 4-1 (DQN), pad 5 the thermal pad
    "TLV75511PDQNR",
    "C2873109",
    "Package_SON:Texas_X2SON-4_1x1mm_P0.65mm",
    {"OUT": ("1",), "GND": ("2", "5"), "EN": ("3",), "IN": ("4",)},
)
SMPS_COIL = Part("FTC252012S2R2MBCA", "C5832372", "Inductor_SMD:L_Changjiang_FTC252012S", AB, "2.2uH")
SMPS_COIL_1U5 = Part("FTC252012S1R5MBCA", "C5832371", "Inductor_SMD:L_Changjiang_FTC252012S", AB, "1.5uH")
OSCILLATOR = Part(
    "X1G0041710018",
    "C255991",
    "Oscillator:Oscillator_SMD_SeikoEpson_SG210-4Pin_2.5x2.0mm",
    symbol("Oscillator", "SG-210STF"),
    "12MHz",
)
CRYSTAL_FAST = Part(
    "X322516MLB4SI",
    "C13738",
    "Crystal:Crystal_SMD_3225-4Pin_3.2x2.5mm",
    {"1": ("1",), "2": ("3",), "GND": ("2", "4")},
    "16MHz",
)
CRYSTAL_24M = Part("X322524MMB4SI", "C70583", CRYSTAL_FAST.land, CRYSTAL_FAST.pins, "24MHz")
# YXC YST310S, 3.2 x 1.5 mm, 70 kOhm, CL 12.5 pF: AN2867 margin 5 at LSEDRV 11, not 10 on rev X. As Epson's FC-135
# (Q13FC13500004, C32346) in size, pads, and values; the fab marks that one hard to place and this one not
CRYSTAL_32K = Part(
    "XKXGI-SUA-32.768K",
    "C5213671",
    "Crystal:Crystal_SMD_3215-2Pin_3.2x1.5mm",
    {"1": ("1",), "2": ("2",)},
    "32.768kHz",
)
USB_SOCKET = Part(
    "TYPE-C-31-M-12",
    "C165948",
    "lands:USB_C_Receptacle_HRO_TYPE-C-31-M-12",
    symbol("Connector", "USB_C_Receptacle_USB2.0_16P"),
)
SOT_5, SOT_6 = "Package_TO_SOT_SMD:SOT-23-5", "Package_TO_SOT_SMD:SOT-23-6"
# An SRV05-4 (Hongjiacheng's data sheet rev 2.2: pads 1, 3, 4, 6 a line each, 2 ground, 5 the rail), which the fab
# keeps as a preferred part, on the USBLC6-2's pads: each line passes two of them, joined by its track
USB_ESD = Part("SRV05-4", "C7420376", SOT_6, symbol("Power_Protection", "USBLC6-2P6"))
# A bare pad to probe a net at; the fab places nothing on it
PROBE = Part("probe", "", "TestPoint:TestPoint_Pad_D1.5mm", {"1": ("1",)})
LDO = Part(  # SBVS322C Table 4-1 (DYD), pad 6 the thermal pad
    "TLV75733PDYDR", "C22399950", "lands:TI_DYD0005A", {"IN": ("1",), "GND": ("2", "6"), "EN": ("3",), "OUT": ("5",)}
)
LDO_LOW = Part("TLV75801PDBVR", "C2877852", SOT_5, symbol("Regulator_Linear", "TLV75801PDBV"))
MUX = Part("TPS2116DRLR", "C3235557", "Package_TO_SOT_SMD:SOT-583-8", symbol("Power_Management", "TPS2116DRL"))
LOAD_SWITCH = Part("TPS22917DBVR", "C2681320", SOT_6, symbol("Power_Management", "TPS22917DBV"))
ANALOG_SWITCH = Part(  # SCDS390B §4 (RSV)
    "TMUX1511RSVR",
    "C2673275",
    "lands:TI_RSV0016A",
    two("SEL1", "S1", "D1", "SEL2", "S2", "D2", "NC7", "GND", "D3", "S3", "SEL3", "NC12", "D4", "S4", "SEL4", "VDD"),
)
COMPARATOR = Part("TLV3201AIDBVR", "C105188", SOT_5, two("OUT", "GND", "IN+", "IN-", "VCC"))  # SBOS561C §5 (DBV)
