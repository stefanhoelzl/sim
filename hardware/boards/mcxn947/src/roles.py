"""The roles of the target's pins (guidelines I-1, I-2); NXP's pin data gives the pins for them (`target.pin_data`).
RM is the reference manual, MCXNP184M150F70RM rev. 8.
"""

from classes import CONNECT_TWO_LINES, CRYSTAL, DIGITAL, PULL_UP
from inputs import Driver, Role

TARGET, TESTER, BOTH = Driver

# Any pin. The target marks a moment on MARK.
MARK = Role("[0-9]+", (DIGITAL,), TARGET, "GPIO")
ANY = Role("[0-9]+", (DIGITAL,), BOTH, "GPIO")
ANY_PULL_UP = Role("[0-9]+", (DIGITAL, PULL_UP), BOTH, "GPIO")
PORT2 = Role("P2_[0-9]+", (DIGITAL,), BOTH, "PIN")  # on VDD_P2
PORT5 = Role("P5_[0-9]", (DIGITAL,), BOTH, "PIN")  # on VDD_BAT, on in every power mode
# The pins that the pin interrupt and the pattern match see (RM 26.5.1.6); through them a pin triggers the converters
PIN_EVENT = Role("P[23]_[0-9]+", (DIGITAL,), TESTER, "PIN")  # the other pins that trigger the converters
PIN_INT = Role("P[01]_[0-9]+", (DIGITAL,), TESTER, "PIN")
# The pins that start the SmartDMA without the pin interrupt (RM Table 284), those of the debug port left out
SMARTDMA_IN = Role("P0_([3-9]|1[0-5])", (DIGITAL,), TESTER, "PIN")
# The trigger pins, by what they reach (RM 26.5.1)
TRIGGER = Role("IN[0-3]", (DIGITAL,), TESTER, "TRIG")  # EVTG, the amplifiers, FlexIO
TRIGGER_SERIAL = Role("IN([0-4]|1[01])", (DIGITAL,), TESTER, "TRIG")  # every LP_FLEXCOMM
TRIGGER_MOTOR = Role("IN[0-9]", (DIGITAL,), TESTER, "TRIG")  # the PWMs and the decoders
TRIGGER_CLOCK = Role("IN[07]", (DIGITAL,), TESTER, "TRIG")  # the PWMs' external clock
TRIGGER_OUT = Role("OUT[0-7]", (DIGITAL,), TARGET, "TRIG")

# Clocks and crystals (RM 34.4, 36.4)
CLOCK_32K = Role("EXTAL32K", (DIGITAL,), TESTER, "CHIP")
CLOCK_FAST = Role("EXTAL48M", (DIGITAL,), TESTER, "CHIP")
CRYSTAL_32K = tuple(Role(f, (CRYSTAL,), BOTH, "CHIP") for f in ("EXTAL32K", "XTAL32K"))
CRYSTAL_FAST = tuple(Role(f, (CRYSTAL,), BOTH, "CHIP", apart=True) for f in ("EXTAL48M", "XTAL48M"))
CLKOUT = Role("CLKOUT", (DIGITAL,), TARGET, "CHIP")
FREQME_IN0, FREQME_IN1 = (Role(f"CLK_IN{i}", (DIGITAL,), TESTER, "FREQME") for i in range(2))
AUDIOCLK = Role("MCLK", (DIGITAL,), TESTER, "SAI[01]")

# The master's lines, and the debug port beside them
NRST = Role("RESET_B", (DIGITAL,), BOTH, "PIN", still=True)
BOOT0 = Role("ISPMODE_N", (DIGITAL,), TESTER, "CHIP")
SWDIO = Role("SWDIO", (DIGITAL,), BOTH, "CHIP")  # also TMS
SWCLK = Role("SWCLK", (DIGITAL,), BOTH, "CHIP")  # also TCLK
SWO = Role("SWO", (DIGITAL,), TARGET, "CHIP")  # also TDO
TDI = Role("TDI", (DIGITAL,), TESTER, "CHIP")
TRACE = tuple(Role(f, (DIGITAL,), TARGET, "TRACE") for f in ("CLK", "DATA0", "DATA1", "DATA2", "DATA3"))
# The pins the boot ROM talks on (RM Table 198 and after): its serial ports, CAN, and USB
ISP_UART = (Role("P1_8", (DIGITAL,), TESTER, "PIN", apart=True), Role("P1_9", (DIGITAL,), TARGET, "PIN", apart=True))
ISP_I2C = tuple(Role(p, (DIGITAL, PULL_UP), BOTH, "PIN") for p in ("P0_16", "P0_17"))
ISP_SPI = tuple(Role(p, (DIGITAL,), BOTH, "PIN") for p in ("P1_0", "P1_1", "P1_2", "P1_3"))
FLASH_1BIT = tuple(Role(p, (DIGITAL,), BOTH, "PIN") for p in ("P3_0", "P3_7", "P3_8", "P3_9"))  # RM Table 227
ISP_CAN_TX = Role("P1_10", (DIGITAL,), TARGET, "PIN")
ISP_CAN = (ISP_CAN_TX, Role("P1_11", (DIGITAL,), TESTER, "PIN", follows=(ISP_CAN_TX,)))

# Power, wake-up, and tamper (RM 24.4, 36.4, 37.4, 57.4)
WAKEUP = Role("IN[0-9]+", (DIGITAL,), TESTER, "WUU0")
WAKEUP_NOT_P2 = Role("IN([0-9]|1[0-5]|1[89]|2[0-7])", (DIGITAL,), TESTER, "WUU0")  # not on port 2 (RM Table 302)
WAKEUP_VBAT = Role("VBAT_WAKEUP_b", (DIGITAL, PULL_UP), BOTH, "CHIP")
# The same pin without a pull-up, which would lift it above a lowered VDD_BAT
WAKEUP_VBAT_LOW = Role("VBAT_WAKEUP_b", (DIGITAL,), TARGET, "CHIP")
LPREQ = Role("LPREQ", (DIGITAL,), TARGET, "SPC", still=True)
RTC_CLKOUT = Role("CLKOUT", (DIGITAL,), TARGET, "RTC")
TAMPER = Role("TAMPER[0-7]", (DIGITAL,), TESTER, "CHIP")
TAMPER_OUT = Role("TAMPER[0-7]", (DIGITAL,), TARGET, "CHIP")
TAMPER_ACTIVE = Role("TAMPER[0-7]", (DIGITAL,), TESTER, "CHIP", follows=(TAMPER_OUT,))

# The serial ports: LP_FLEXCOMM's seven pins, each with a function of the UART, the SPI, and the I2C (RM 66.2.3)
# UART (RM 66.5.3)
UART_TX = Role("P1", (DIGITAL,), BOTH)  # an input too, on one wire
UART_TX_SHARED = Role("P1", (DIGITAL, PULL_UP), BOTH)  # one line for both directions
UART_RX = Role("P0", (DIGITAL,), TESTER)
UART_RTS = Role("P2", (DIGITAL,), TARGET)  # also the enable of an RS-485 driver
UART_CTS = Role("P3", (DIGITAL,), TESTER)
UART_DSR = Role("P4", (DIGITAL,), TESTER)
UART_DTR = Role("P5", (DIGITAL,), TARGET)
UART_DCD = Role("P6", (DIGITAL,), TESTER)

# SPI (RM 66.4.3). Every line can be driven from either side
SPI_SCK = Role("P1", (DIGITAL,), BOTH)
SPI_PCS0 = Role("P3", (DIGITAL,), BOTH)
SPI_D0, SPI_D1, SPI_D2, SPI_D3 = (
    Role(f, (DIGITAL,), BOTH, follows=(SPI_SCK, SPI_PCS0)) for f in ("P0", "P2", "P5", "P4")
)
SPI_PCS1, SPI_PCS2, SPI_PCS3 = (Role(f, (DIGITAL,), BOTH) for f in ("P6", "P5", "P4"))
SPI_HREQ = Role("P6", (DIGITAL,), BOTH)

# I2C (RM 66.3.3)
I2C_SCL = Role("P1", (DIGITAL, PULL_UP), BOTH)
I2C_SDA = Role("P0", (DIGITAL, PULL_UP), BOTH, follows=(I2C_SCL,))
# The second pair: a target's bus of its own
I2C_SCLS = Role("P2", (DIGITAL, PULL_UP), BOTH)
I2C_SDAS = Role("P3", (DIGITAL, PULL_UP), BOTH, follows=(I2C_SCLS,))
# The four-wire scheme: the chip gives the levels on the second pair and reads the first
I2C_SCL_OUT, I2C_SDA_OUT = (Role(f, (DIGITAL,), TARGET) for f in ("P2", "P3"))
I2C_SCL_IN = Role("P1", (DIGITAL,), TESTER, follows=(I2C_SCL_OUT,))
I2C_SDA_IN = Role("P0", (DIGITAL,), TESTER, follows=(I2C_SCL_OUT, I2C_SDA_OUT))
I2C_HREQ = Role("P4", (DIGITAL,), BOTH)

# UART and I2C in one LP_FLEXCOMM (RM 66.2.3): I2C keeps its two lines, the others move
BOTH_TX = Role("P2", (DIGITAL,), BOTH)
BOTH_RX = Role("P3", (DIGITAL,), TESTER)
BOTH_CTS = Role("P4", (DIGITAL,), TESTER)
BOTH_RTS = Role("P5", (DIGITAL,), TARGET)
BOTH_HREQ = Role("P6", (DIGITAL,), BOTH)

# I3C (RM 72.4)
I3C_SCL = Role("SCL", (DIGITAL, PULL_UP), BOTH)
I3C_SDA = Role("SDA", (DIGITAL, PULL_UP), BOTH, follows=(I3C_SCL,))
I3C_PUR = Role("PUR", (DIGITAL,), TARGET)

# CAN, smart card, audio, microphones (RM 68.4, 69.4, 67.4, 76.4)
CAN_TX = Role("TXD", (DIGITAL,), TARGET)
CAN_RX = Role("RXD", (DIGITAL,), TESTER, follows=(CAN_TX,))
SIM_CLK, SIM_RST, SIM_VCCEN = (Role(f, (DIGITAL,), TARGET) for f in ("CLK", "RST", "VCCEN"))
SIM_IO = Role("IO", (DIGITAL, PULL_UP), BOTH, follows=(SIM_CLK, SIM_RST))
SIM_PD = Role("PD", (DIGITAL,), TESTER)
SAI_TX_BCLK, SAI_TX_FS, SAI_RX_BCLK, SAI_RX_FS, SAI_MCLK = (
    Role(f, (DIGITAL,), BOTH) for f in ("TX_BCLK", "TX_FS", "RX_BCLK", "RX_FS", "MCLK")
)
SAI_TXD0, SAI_TXD1 = (Role(f"TXD{i}", (DIGITAL,), TARGET, follows=(SAI_TX_BCLK, SAI_TX_FS)) for i in range(2))
SAI_RXD0, SAI_RXD1 = (Role(f"RXD{i}", (DIGITAL,), TESTER, follows=(SAI_RX_BCLK, SAI_RX_FS)) for i in range(2))
# One SAI on the clocks of the other (RM 67.1.2)
SAI0_CLOCKS = tuple(Role(f, (DIGITAL,), BOTH, "SAI0") for f in ("TX_BCLK", "TX_FS"))
SAI0_RX_CLOCKS = tuple(Role(f, (DIGITAL,), BOTH, "SAI0") for f in ("RX_BCLK", "RX_FS"))
SAI0_TXD = Role("TXD0", (DIGITAL,), TARGET, "SAI0", follows=SAI0_CLOCKS)
SAI0_RXD = Role("RXD0", (DIGITAL,), TESTER, "SAI0", follows=SAI0_RX_CLOCKS)
SAI1_TXD = Role("TXD0", (DIGITAL,), TARGET, "SAI1", follows=(*SAI0_CLOCKS, *SAI0_RX_CLOCKS))
SAI1_RXD = Role("RXD0", (DIGITAL,), TESTER, "SAI1", follows=(*SAI0_CLOCKS, *SAI0_RX_CLOCKS))
SAI1_CLOCKS = tuple(Role(f, (DIGITAL,), TARGET, "SAI1") for f in ("TX_BCLK", "TX_FS"))
SAI0_MCLK = Role("MCLK", (DIGITAL,), TESTER, "SAI0")
SAI1_MCLK = Role("MCLK", (DIGITAL,), TARGET, "SAI1")
PDM_CLK = Role("CLK", (DIGITAL,), TARGET)
PDM_DATA0, PDM_DATA1 = (Role(f"DATA{i}", (DIGITAL,), TESTER, follows=(PDM_CLK,)) for i in range(2))

# Analog (RM 41.1.3, 42 to 47). The converters' own pins measure what the DACs and the amplifiers give inside
ADC_IN = Role("[AB][0-9]+", (DIGITAL,), TESTER)
ADC_IN_ANY = Role("[AB][0-9]+", (DIGITAL,), TESTER, "ADC[01]")
ADC_PAIR = (Role("A0", (DIGITAL,), TESTER), Role("B0", (DIGITAL,), TESTER))
DAC_OUT = Role("OUT", (DIGITAL,), TARGET, measured=True)
VREF_IN = Role("IN", (DIGITAL,), TESTER, "VREF")
VREF_OUT = Role("OUT", (DIGITAL,), TARGET, "VREF", measured=True)
CMP_IN = Role("IN[0-3]", (DIGITAL,), TESTER)
CMP_INP_ANALOG, CMP_INN_ANALOG = (Role(f, (DIGITAL,), TESTER) for f in ("IN4P", "IN[45]N"))  # on VDD_ANA
CMP_IN_ANY = Role("IN[0-3]", (DIGITAL,), TESTER, "CMP[0-2]")
CMP_OUT = {f"CMP{i}": Role("OUT", (DIGITAL,), TARGET, f"HSCMP{i}") for i in range(3)}
OPAMP_INP0, OPAMP_INP1, OPAMP_INN = (Role(f, (DIGITAL,), TESTER) for f in ("INP0", "INP1", "INN"))
OPAMP_OUT = Role("OUT", (DIGITAL,), TARGET, measured=True)
SINC_CLOCK_OUT = Role("MCLK_OUT[0-2]", (DIGITAL,), TARGET, "SINC0")
SINC_CLOCKS_OUT = tuple(Role(f"MCLK_OUT{i}", (DIGITAL,), TARGET, "SINC0") for i in range(3))
SINC_CLOCKS = tuple(Role(f"MCLK{i}", (DIGITAL,), TESTER, "SINC0") for i in range(5))
SINC_BITS = tuple(Role(f"MBIT{i}", (DIGITAL,), TESTER, "SINC0", follows=(SINC_CLOCK_OUT,)) for i in range(5))

# Timers (RM 48.4, 49.4, 52.4, 54.4, 55.4, 59.4, 60.4)
CT_MAT0, CT_MAT1, CT_MAT2, CT_MAT3 = (Role(f"MAT{i}", (DIGITAL,), TARGET) for i in range(4))
CT0_MAT, CT1_MAT = (Role("MAT0", (DIGITAL,), TARGET, f"CT{i}") for i in range(2))
CT_MAT_ANY = Role("MAT[0-3]", (DIGITAL,), TARGET, "CT[0-4]")
CT_IN = Role("INP[0-9]+", (DIGITAL,), TESTER, "CT")
CT_IN_POWER_DOWN = Role("INP[0-3]", (DIGITAL,), TESTER, "CT")  # on port 0, the only port on there (RM Table 335)
SCT_IN = tuple(Role(f"IN{i}", (DIGITAL,), TESTER, "SCT0") for i in range(8))
SCT_OUT = tuple(Role(f"OUT{i}", (DIGITAL,), TARGET, "SCT0") for i in range(10))
UTICK_CAP = tuple(Role(f"CAP{i}", (DIGITAL,), TESTER, "UTICK") for i in range(4))
LPTMR_IN = Role("ALT[23]", (DIGITAL,), TESTER)
LPTMR_IN_SLEEP = Role("ALT2", (DIGITAL,), TESTER)  # on port 5, on in every power mode (RM Table 335)
EWM_IN = Role("IN", (DIGITAL,), TESTER, "EWM0")
EWM_OUT = Role("OUT_b", (DIGITAL,), TARGET, "EWM0")
PWM_A = tuple(Role(f"A{i}", (DIGITAL,), BOTH) for i in range(4))
PWM_B = tuple(Role(f"B{i}", (DIGITAL,), BOTH) for i in range(4))
PWM_BOTH = tuple(Role(f, (DIGITAL,), TARGET, f"PWM{i}") for i in range(2) for f in ("A0", "B0"))
PWM_X = tuple(Role(f"X{i}", (DIGITAL,), BOTH) for i in range(4))

# Logic (RM 31.4, 71.4) and the SmartDMA's pins
PLU_IN = tuple(Role(f"IN{i}", (DIGITAL,), TESTER, "PLU") for i in range(6))
PLU_CLK = Role("CLK", (DIGITAL,), TESTER, "PLU")
PLU_OUT = tuple(Role(f"OUT{i}", (DIGITAL,), TARGET, "PLU") for i in range(8))
FLEXIO = tuple(Role(f"D{i}", (DIGITAL,), BOTH, "FLEXIO0") for i in range(32))
FLEXIO_PULL_UP = Role("D[0-9]+", (DIGITAL, PULL_UP), BOTH, "FLEXIO0")
FLEXIO_ANY = Role("D[0-9]+", (DIGITAL,), BOTH, "FLEXIO0")
# The data lines beside a clock, a select, or a strobe that FlexIO gives itself
FLEXIO_DATA = Role("D[0-9]+", (DIGITAL,), BOTH, "FLEXIO0", follows=(FLEXIO_ANY,))
FLEXIO_SDA = Role("D[0-9]+", (DIGITAL, PULL_UP), BOTH, "FLEXIO0", follows=(FLEXIO_PULL_UP,))
FLEXIO_BUS_8 = tuple(Role(f"D{i}", (DIGITAL,), BOTH, "FLEXIO0", follows=(FLEXIO[8],)) for i in range(8))
FLEXIO_BUS_16 = tuple(Role(f"D{i}", (DIGITAL,), BOTH, "FLEXIO0", follows=(FLEXIO[1],)) for i in range(8, 24))
SMARTDMA = Role("PIO[0-9]+", (DIGITAL,), BOTH, "SMARTDMA")

# Touch (RM 77.4): the low channels send in the mutual mode, the others receive
TSI_ANY = Role("CH[0-9]+", (DIGITAL,), BOTH, "TSI0")
TSI_SHIELD = Role("CH(0|6|12|18)", (DIGITAL,), BOTH, "TSI0")  # RM 77.7.1.13
TSI_TX = Role("CH[0-7]", (DIGITAL,), TARGET, "TSI0")
TSI_RX = Role("CH([89]|1[0-9]|2[0-4])", (DIGITAL,), BOTH, "TSI0")

# External memory (RM 10.4) and cards (RM 65.4)
FLEXSPI_SCLK, FLEXSPI_SS0, FLEXSPI_SS1 = (Role(f, (DIGITAL,), TARGET) for f in ("SCLK", "SS0_b", "SS1_b"))
FLEXSPI_DQS = Role("DQS", (DIGITAL,), BOTH, follows=(FLEXSPI_SCLK,))
FLEXSPI_DATA = tuple(Role(f"DATA{i}", (DIGITAL,), BOTH, follows=(FLEXSPI_SCLK, FLEXSPI_SS0)) for i in range(8))
FLEXSPI_BOTH = tuple(
    Role(f, (DIGITAL,), TARGET, f"FLEXSPI0_{port}") for port in "AB" for f in ("SCLK", "SS0_b", "SS1_b")
)
# Port B's clock as the inverse of port A's, which is only watched
FLEXSPI_SCLK_INVERTED = Role("SCLK", (DIGITAL,), TARGET, "FLEXSPI0_B", apart=True)


def _flexspi_port(port: str) -> tuple[Role, ...]:
    """One port of two memories used as one: its clock and select, its eight lines, and its strobe (RM 10.3.1)."""
    clock, select = (Role(f, (DIGITAL,), TARGET, port) for f in ("SCLK", "SS0_b"))
    data = (Role(f, (DIGITAL,), BOTH, port, follows=(clock,)) for f in (*(f"DATA{i}" for i in range(8)), "DQS"))
    return (clock, select, *data)


FLEXSPI_BOTH_DATA = (*_flexspi_port("FLEXSPI0_A"), *_flexspi_port("FLEXSPI0_B"))
FLEXSPI_INVERTED = (*FLEXSPI_BOTH_DATA[:6], FLEXSPI_BOTH[3])  # port B's clock as the inverse of port A's
SD_CLK = Role("CLK", (DIGITAL,), TARGET)
SD_CMD = Role("CMD", (DIGITAL, PULL_UP), BOTH, follows=(SD_CLK,))
SD_D = tuple(Role(f"D{i}", (DIGITAL,), BOTH, follows=(SD_CLK, SD_CMD)) for i in range(8))
SD_D1_INTERRUPT = Role("D1", (DIGITAL, PULL_UP), TESTER, follows=(SD_CLK,))

# Ethernet (RM 70): MII's lines; RMII uses a part of them, its clock on TX_CLK
ENET_TX_CLK, ENET_RX_CLK = (Role(f, (DIGITAL,), TESTER) for f in ("TX_CLK", "RX_CLK"))
ENET_TX_CLK_OUT = Role("TX_CLK", (DIGITAL,), TARGET)  # RMII's, given by the chip (data sheet 5.6.13.2)
ENET_TXD = tuple(Role(f"TXD{i}", (DIGITAL,), TARGET) for i in range(4))
ENET_TXEN, ENET_TXER = (Role(f, (DIGITAL,), TARGET) for f in ("TXEN", "TXER"))
# The tester sends in time with the clock that the chip gives, and answers a frame that the chip sends
ENET_LEADS = (ENET_TX_CLK_OUT, ENET_TXEN)
ENET_RXD = tuple(Role(f"RXD{i}", (DIGITAL,), TESTER, follows=ENET_LEADS) for i in range(4))
ENET_RXDV, ENET_RXER = (Role(f, (DIGITAL,), TESTER, follows=ENET_LEADS) for f in ("RXDV", "RXER"))
ENET_COL, ENET_CRS = (Role(f, (DIGITAL,), TESTER, follows=(ENET_TXEN,)) for f in ("COL", "CRS"))
ENET_MDC = Role("MDC", (DIGITAL,), TARGET)
ENET_MDIO = Role("MDIO", (DIGITAL, PULL_UP), BOTH, follows=(ENET_MDC,))

# USB (RM 61.4, 63.4, 64.4)
USB_DP, USB_DM = (Role(f, (DIGITAL,), BOTH) for f in ("DP", "DM"))
USB_DP_DEVICE, USB_DM_DEVICE = (Role(f, (DIGITAL, PULL_UP), BOTH) for f in ("DP", "DM"))
# A charger connects both lines, and the chip reports what it found: its 0.6 V on them is not measured
USB_DP_CHARGER = Role("DP", (DIGITAL, CONNECT_TWO_LINES), BOTH)
# USB1's pins lie the other way round than USB0's, so its layout, and with it the switch, belongs to D-
USB1_DM_CHARGER = Role("DM", (DIGITAL, CONNECT_TWO_LINES), BOTH)
USB0_DP, USB0_DM = (Role(f"USB0_{f}", (DIGITAL,), BOTH, "PIN") for f in ("DP", "DM"))
USB0_VBUS = Role("VBUS_DET", (DIGITAL,), TESTER, "USB0")
USB1_VBUS = Role("USB1_VBUS", (DIGITAL,), TESTER, "PIN", five_volts=True)
USB1_VBUS_PIN = Role("VBUS_DIG", (DIGITAL,), TESTER, "USB1")
USB1_ID, USB1_OC = (Role(f, (DIGITAL,), TESTER, "USB1") for f in ("ID", "OTG_OC"))
USB1_PWR = Role("OTG_PWR", (DIGITAL,), TARGET, "USB1")
