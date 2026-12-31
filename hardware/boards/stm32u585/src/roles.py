"""The roles of the target's pins (guidelines I-1, I-2); ST's pin data gives the pins for them (`target.pin_data`)."""

from classes import CONNECT_TWO_LINES, CRYSTAL, DIGITAL, PULL_UP, USB_PD
from inputs import Driver, Role

TARGET, TESTER, BOTH = Driver

# Any pin. The target marks a moment on MARK.
MARK = Role("[0-9]+", (DIGITAL,), TARGET, "GPIO")
ANY = Role("[0-9]+", (DIGITAL,), BOTH, "GPIO")
ANY_PULL_UP = Role("[0-9]+", (DIGITAL, PULL_UP), BOTH, "GPIO")
ANY_VDDIO2 = Role("PG([2-9]|1[0-5])", (DIGITAL,), BOTH, "PIN")
RTC_PIN = Role("PC1[35]", (DIGITAL,), BOTH, "PIN")
LPGPIO = Role("P", (DIGITAL,), BOTH, "LPGPIO1")
EXTI5 = Role("5", (DIGITAL,), TESTER, "GPIO")
EXTI9 = Role("9", (DIGITAL,), TESTER, "GPIO")
EXTI11 = Role("11", (DIGITAL,), TESTER, "GPIO")
EXTI15 = Role("15", (DIGITAL,), TESTER, "GPIO")
EXTI_SPI = Role("[49]", (DIGITAL,), TESTER, "GPIO")
EXTI_I2C = Role("[59]", (DIGITAL,), TESTER, "GPIO")  # EXTI5, EXTI9: those of I2C1, I2C2, and I2C4
EXTI_SPI3 = Role("[48]", (DIGITAL,), TESTER, "GPIO")  # EXTI4, EXTI8 (RM0456 Table 700)
EXTI_DMA = Role("[0-7]", (DIGITAL,), TESTER, "GPIO")
EXTI_LPDMA = Role("[0-4]", (DIGITAL,), TESTER, "GPIO")

# Clocks and crystals
CLOCK_32K = Role("OSC32_IN", (DIGITAL,), TESTER, "RCC")
CLOCK_32K_OUT = Role("OSC32_OUT", (DIGITAL,), BOTH, "RCC")
# Digital mode only: HSEEXT 0 asks for a small, slow signal (DS13086 Table 78), which the board doesn't make
CLOCK_FAST = Role("OSC_IN", (DIGITAL,), TESTER, "RCC")
CLOCK_FAST_OUT = Role("OSC_OUT", (DIGITAL,), BOTH, "RCC")
CRYSTAL_32K = (Role("OSC32_IN", (CRYSTAL,), BOTH, "RCC"), Role("OSC32_OUT", (CRYSTAL,), BOTH, "RCC"))
CRYSTAL_FAST = (Role("OSC_IN", (CRYSTAL,), BOTH, "RCC"), Role("OSC_OUT", (CRYSTAL,), BOTH, "RCC"))
MCO = Role("MCO", (DIGITAL,), TARGET, "RCC")
LSCO = Role("LSCO", (DIGITAL,), TARGET, "RCC")
AUDIOCLK = Role("AUDIOCLK", (DIGITAL,), TESTER, "RCC")
CRS_SYNC = Role("SYNC", (DIGITAL,), TESTER, "CRS")

# The master's lines
NRST = Role("NRST", (DIGITAL,), BOTH, "PIN")
BOOT0 = Role("PH3", (DIGITAL,), TESTER, "PIN")
SWDIO = Role("JTMS-SWDIO", (DIGITAL,), BOTH, "DEBUG")
SWCLK = Role("JTCK-SWCLK", (DIGITAL,), BOTH, "DEBUG")
JTDI = Role("JTDI", (DIGITAL,), BOTH, "DEBUG")
JTDO = Role("JTDO-SWO", (DIGITAL,), BOTH, "DEBUG")
NJTRST = Role("NJTRST", (DIGITAL,), BOTH, "DEBUG")
TRACE = tuple(Role(f, (DIGITAL,), TARGET, "DEBUG") for f in ("TRACECLK", "TRACED0", "TRACED1", "TRACED2", "TRACED3"))

# Analog (RM0456 §33 to §38). The chip's DAC feeds its ADC on PA4 and PA5, and its amplifiers inside.
ADC_IN = Role("IN[0-9]+", (DIGITAL,), TESTER)
ADC_IN_DAC = Role("IN(9|10)", (DIGITAL,), TARGET)
ADC_IN_PAIR = (Role("IN9", (DIGITAL,), TARGET), Role("IN10", (DIGITAL,), TARGET), Role("IN(8|11)", (DIGITAL,), TESTER))
VREF_OUT = Role("VREF\\+", (DIGITAL,), TARGET, "PIN", measured=True)
DAC_OUT = Role("OUT[12]", (DIGITAL,), BOTH, measured=True)
COMPARATOR_IN = Role("INP", (DIGITAL,), TESTER, "COMP[12]")
COMP_INP = Role("INP", (DIGITAL,), TESTER)
COMP_WINDOW = (
    Role("INP", (DIGITAL,), TESTER, "COMP2"),
    Role("INM", (DIGITAL,), TESTER, "COMP1"),
    Role("OUT", (DIGITAL,), TARGET, "COMP1"),
)
COMP_INM = Role("INM", (DIGITAL,), TESTER)
COMP_OUT = Role("OUT", (DIGITAL,), TARGET)
OPAMP_INP = Role("VINP", (DIGITAL,), TESTER)
OPAMP_INM = Role("VINM", (DIGITAL,), TESTER)
OPAMP_INM_MEASURED = Role("VINM", (DIGITAL,), TARGET, measured=True)
OPAMP_OUT = Role("VOUT", (DIGITAL,), BOTH, measured=True)
REGULATOR = Role("VLXSMPS", (DIGITAL,), TARGET, "PIN", measured=True)

# Power, RTC, and tamper (RM0456 §10, §63, §64)
WKUP1 = Role("WKUP1", (DIGITAL,), TESTER, "PWR")
WKUP2 = Role("WKUP2", (DIGITAL,), TESTER, "PWR")
WKUP = Role("WKUP[1-8]", (DIGITAL,), TESTER, "PWR")
CSLEEP = Role("CSLEEP", (DIGITAL,), TARGET, "PWR")
CDSTOP = Role("CDSTOP", (DIGITAL,), TARGET, "PWR")
SRDSTOP = Role("SRDSTOP", (DIGITAL,), TARGET, "PWR")
PVD_IN = Role("PVD_IN", (DIGITAL,), TESTER, "PWR")
RTC_OUT = Role("OUT[12]", (DIGITAL,), TARGET, "RTC")
RTC_OUT1 = Role("OUT1", (DIGITAL,), TARGET, "RTC")
RTC_OUT1_OPEN = Role("OUT1", (DIGITAL, PULL_UP), TARGET, "RTC")
RTC_OUT2 = Role("OUT2", (DIGITAL,), TARGET, "RTC")
RTC_TS = Role("TS", (DIGITAL,), BOTH, "RTC")
RTC_REFIN = Role("REFIN", (DIGITAL,), TESTER, "RTC")
TAMP_IN = Role("IN[1-8]", (DIGITAL,), TESTER, "TAMP")
TAMP_IN_LOW_POWER = Role("IN[123]", (DIGITAL,), TESTER, "TAMP")
TAMP_OUT = Role("OUT[1-8]", (DIGITAL,), TARGET, "TAMP")
TAMP_OUT3 = Role("OUT3", (DIGITAL,), TARGET, "TAMP")
TAMP_IN2, TAMP_IN3 = (Role(f, (DIGITAL,), TESTER, "TAMP", follows=(TAMP_OUT3,)) for f in ("IN2", "IN3"))
TAMP_OUT1, TAMP_OUT8 = (Role(f, (DIGITAL,), TARGET, "TAMP") for f in ("OUT1", "OUT8"))
TAMP_IN5 = Role("IN5", (DIGITAL,), TESTER, "TAMP", follows=(TAMP_OUT1,))
TAMP_IN8 = Role("IN8", (DIGITAL,), TESTER, "TAMP", follows=(TAMP_OUT8,))
TAMP_IN_ACTIVE = Role("IN[1-8]", (DIGITAL,), TESTER, "TAMP", follows=(TAMP_OUT,))

# UART (RM0456 §66.5.2, §67.4.2). TX and RX can be swapped, and CK comes from either side.
UART_TX = Role("TX", (DIGITAL,), BOTH)
UART_TX_SHARED = Role("TX", (DIGITAL, PULL_UP), BOTH)  # one line for both directions
UART_CK = Role("CK", (DIGITAL,), BOTH)
UART_RX = Role("RX", (DIGITAL,), BOTH, follows=(UART_CK,))
UART_CTS = Role("CTS", (DIGITAL,), TESTER)  # also NSS
UART_RTS = Role("RTS", (DIGITAL,), TARGET)  # also DE
UART_TRIGGER = Role("[69]", (DIGITAL,), TESTER, "GPIO")  # EXTI6, EXTI9 (RM0456 Table 677)
LPUART_TRIGGER = Role("[68]", (DIGITAL,), TESTER, "GPIO")  # EXTI6, EXTI8

# Serial buses (RM0456 §39, §40, §65, §68 to §70). SPI, SAI, and SDMMC lines can be driven from either side.
I2C_SCL = Role("SCL", (DIGITAL, PULL_UP), BOTH)
I2C_SDA = Role("SDA", (DIGITAL, PULL_UP), BOTH, follows=(I2C_SCL,))
I2C_SMBA = Role("SMBA", (DIGITAL, PULL_UP), BOTH)
SPI_SCK = Role("SCK", (DIGITAL,), BOTH)
SPI_NSS = Role("NSS", (DIGITAL,), BOTH)
SPI_MOSI = Role(
    "MOSI",
    (DIGITAL,),
    BOTH,
    follows=(
        SPI_SCK,
        SPI_NSS,
    ),
)
SPI_MISO = Role(
    "MISO",
    (DIGITAL,),
    BOTH,
    follows=(
        SPI_SCK,
        SPI_NSS,
    ),
)
SPI_RDY = Role("RDY", (DIGITAL,), BOTH, follows=(SPI_SCK,))
SAI_SCK_A, SAI_FS_A, SAI_MCLK_A, SAI_SCK_B, SAI_MCLK_B = (
    Role(f, (DIGITAL,), BOTH) for f in ("SCK_A", "FS_A", "MCLK_A", "SCK_B", "MCLK_B")
)
SAI_SD_A, SAI_SD_B = (Role(f, (DIGITAL,), BOTH, follows=(SAI_SCK_A, SAI_FS_A)) for f in ("SD_A", "SD_B"))
# Block B on clocks of its own, and one SAI on the clocks of the other (RM0456 §69.4.4)
SAI_FS_B = Role("FS_B", (DIGITAL,), BOTH)
SAI_SD_B_OWN = Role("SD_B", (DIGITAL,), BOTH, follows=(SAI_SCK_B, SAI_FS_B))
SAI1_CLOCKS, SAI2_CLOCKS = (tuple(Role(f, (DIGITAL,), BOTH, s) for f in ("SCK_A", "FS_A")) for s in ("SAI1", "SAI2"))
SAI1_SD_A, SAI1_SD_B = (Role(f, (DIGITAL,), BOTH, "SAI1", follows=SAI2_CLOCKS) for f in ("SD_A", "SD_B"))
SAI2_SD_B = Role("SD_B", (DIGITAL,), BOTH, "SAI2", follows=SAI1_CLOCKS)
SAI_CK = tuple(Role(f, (DIGITAL,), TARGET) for f in ("CK1", "CK2"))
SAI_PDM = (*SAI_CK, *(Role(f, (DIGITAL,), TESTER, follows=SAI_CK) for f in ("D1", "D2", "D3")))
FDCAN_TX = Role("TX", (DIGITAL,), TARGET)
FDCAN_RX = Role("RX", (DIGITAL,), TESTER, follows=(FDCAN_TX,))
MDF_CCK = Role("CCK[01]", (DIGITAL,), BOTH)
MDF_CCK0 = Role("CCK0", (DIGITAL,), TARGET)
MDF_CCK1 = Role("CCK1", (DIGITAL,), TARGET)
MDF_CKI0 = Role("CKI0", (DIGITAL,), TESTER)  # the clock of SDI0 alone
MDF_SDI = Role("SDI[0-5]", (DIGITAL,), TESTER, follows=(MDF_CCK,))
MDF_SDI0 = Role("SDI0", (DIGITAL,), TESTER, follows=(MDF_CCK,))
MDF_SDI_OTHER = Role("SDI[1-5]", (DIGITAL,), TESTER, follows=(MDF_CCK,))
ADF_CCK = Role("CCK[01]", (DIGITAL,), BOTH, "ADF1")
ADF_CCK0, ADF_CCK1 = (Role(f, (DIGITAL,), TARGET, "ADF1") for f in ("CCK0", "CCK1"))
ADF_SDI = Role("SDI0", (DIGITAL,), TESTER, "ADF1", follows=(ADF_CCK,))

# Parallel buses (RM0456 §27 to §29, §31, §41, §42)
SDMMC_CK = Role("CK", (DIGITAL,), TARGET)
SDMMC_CMD = Role("CMD", (DIGITAL, PULL_UP), BOTH, follows=(SDMMC_CK,))
SDMMC_D = tuple(Role(f"D{i}", (DIGITAL,), BOTH, follows=(SDMMC_CK, SDMMC_CMD)) for i in range(8))
SDMMC_D1_INTERRUPT = Role("D1", (DIGITAL, PULL_UP), TESTER, follows=(SDMMC_CK,))
SDMMC_CDIR, SDMMC_D0DIR, SDMMC_D123DIR = (Role(f, (DIGITAL,), TARGET) for f in ("CDIR", "D0DIR", "D123DIR"))
SDMMC_CKIN = Role("CKIN", (DIGITAL,), TESTER, follows=(SDMMC_CK,))
OSPI_CLK, OSPI_NCLK, OSPI_NCS = (Role(f, (DIGITAL,), TARGET) for f in ("CLK", "NCLK", "NCS"))
OSPI_DQS = Role("DQS", (DIGITAL,), BOTH, follows=(OSPI_CLK,))
OSPI_IO = tuple(Role(f"IO{i}", (DIGITAL,), BOTH, follows=(OSPI_CLK, OSPI_NCS)) for i in range(8))
OSPI1_CLK, OSPI1_NCS = (Role(f, (DIGITAL,), TARGET, "OCTOSPIM_P1") for f in ("CLK", "NCS"))
OSPI2_CLK, OSPI2_NCS = (Role(f, (DIGITAL,), TARGET, "OCTOSPIM_P2") for f in ("CLK", "NCS"))
OSPI1_DQS, OSPI1_IO0, OSPI1_IO4 = (Role(f, (DIGITAL,), BOTH, "OCTOSPIM_P1") for f in ("DQS", "IO0", "IO4"))
OSPI2_DQS, OSPI2_IO0, OSPI2_IO4 = (Role(f, (DIGITAL,), BOTH, "OCTOSPIM_P2") for f in ("DQS", "IO0", "IO4"))
FMC_NE = Role("NE[1-4]", (DIGITAL,), TARGET)
FMC_NE1, FMC_NE2, FMC_NE3, FMC_NE4 = (Role(f"NE{i}", (DIGITAL,), TARGET) for i in range(1, 5))
FMC_NOE, FMC_NWE, FMC_NL, FMC_CLK = (Role(f, (DIGITAL,), TARGET) for f in ("NOE", "NWE", "NL", "CLK"))
FMC_NBL0, FMC_NBL1, FMC_NCE, FMC_CLE, FMC_ALE = (
    Role(f, (DIGITAL,), TARGET) for f in ("NBL0", "NBL1", "NCE", "CLE", "ALE")
)
FMC_A0, FMC_A1, FMC_A2, FMC_A16, FMC_A24, FMC_A25 = (Role(f"A{i}", (DIGITAL,), TARGET) for i in (0, 1, 2, 16, 24, 25))
FMC_NWAIT = Role("NWAIT", (DIGITAL,), TESTER, follows=(FMC_NOE,))
FMC_INT = Role("INT", (DIGITAL,), TESTER)
FMC_D_LOW = Role("D[0-7]", (DIGITAL,), BOTH, follows=(FMC_NOE,))
FMC_D_HIGH = Role("D([89]|1[0-5])", (DIGITAL,), BOTH, follows=(FMC_NOE,))
FMC_D_RELEASED = Role(
    "D[0-7]", (DIGITAL, PULL_UP), BOTH, follows=(FMC_NOE,)
)  # shows when the target lets go of the line
FMC_DA0 = Role("DA0", (DIGITAL, PULL_UP), BOTH, follows=(FMC_NOE,))
DCMI_CLOCK, DCMI_HSYNC, DCMI_VSYNC = (Role(f, (DIGITAL,), TESTER) for f in ("PIXCLK", "HSYNC", "VSYNC"))
DCMI_D = tuple(Role(f"D{i}", (DIGITAL,), TESTER) for i in range(14))
DCMI_D_ANY = Role("D[0-9]+", (DIGITAL,), TESTER)
PSSI_CLOCK = Role("PDCK", (DIGITAL,), TESTER)
PSSI_D = tuple(Role(f"D{i}", (DIGITAL,), BOTH) for i in range(16))
PSSI_D_ANY = Role("D[0-9]+", (DIGITAL,), BOTH)
PSSI_DE, PSSI_RDY = (Role(f, (DIGITAL,), BOTH) for f in ("DE", "RDY"))
PSSI_RDY_SHARED = Role("RDY", (DIGITAL, PULL_UP), BOTH)  # one line for DE and RDY

# Timers (RM0456 §54 to §60)
TIM_CH1, TIM_CH2, TIM_CH3, TIM_CH4 = (Role(f"CH{i}", (DIGITAL,), BOTH) for i in range(1, 5))
TIM_CH1N, TIM_CH3N, TIM_CH4N = (Role(f"CH{i}N", (DIGITAL,), TARGET) for i in (1, 3, 4))
TIM_ETR = Role("ETR", (DIGITAL,), TESTER)
TIM_BKIN = Role("BKIN", (DIGITAL,), TESTER)
TIM_BKIN_SHARED = Role("BKIN", (DIGITAL, PULL_UP), BOTH)
TIM_BKIN2 = Role("BKIN2", (DIGITAL,), TESTER)
TIM_BKIN2_SHARED = Role("BKIN2", (DIGITAL, PULL_UP), BOTH)
TIM1_CH1 = Role("CH1", (DIGITAL,), TARGET, "TIM1")
TIM2_4_CH1 = Role("CH1", (DIGITAL,), TARGET, "TIM[234]")
TIM2_CH1 = Role("CH1", (DIGITAL,), BOTH, "TIM2")
TIM2_CH = Role("CH[1-4]", (DIGITAL,), TESTER, "TIM2")
TIM2_3_CH3 = Role("CH3", (DIGITAL,), TARGET, "TIM[23]")
TIM15_CH1 = Role("CH1", (DIGITAL,), TARGET, "TIM15")
TIM16_CH1 = Role("CH1", (DIGITAL,), TARGET, "TIM16")
TIM17_CH1 = Role("CH1", (DIGITAL,), TARGET, "TIM17")
TIM_PWM = Role("CH[1-4]", (DIGITAL,), TARGET, "TIM[18]")
IR_OUT = Role("OUT", (DIGITAL,), TARGET, "IR")
LPTIM_IN1, LPTIM_IN2, LPTIM_ETR = (Role(f, (DIGITAL,), TESTER) for f in ("IN1", "IN2", "ETR"))
LPTIM_CH1, LPTIM_CH2 = (Role(f, (DIGITAL,), BOTH) for f in ("CH1", "CH2"))
LPTIM_OUT = Role("OUT", (DIGITAL,), TARGET)

# Touch (RM0456 §47): one line of a group is the sampling capacitor, the others are electrodes
TSC_IO = Role("IO[1-4]", (DIGITAL,), BOTH)
TSC_G4_IO, TSC_G6_IO = (Role("IO[1-4]", (DIGITAL,), BOTH, f"TSC_G{g}") for g in (4, 6))
TSC_SYNC = Role("SYNC", (DIGITAL,), TESTER, "TSC")

# USB (RM0456 §72) and USB-PD (§74)
USB_DP, USB_DM = (Role(f"OTG_FS_{f}", (DIGITAL,), BOTH, "USB") for f in ("DP", "DM"))
USB_DP_DEVICE, USB_DM_DEVICE = (Role(f"OTG_FS_{f}", (DIGITAL, PULL_UP), BOTH, "USB") for f in ("DP", "DM"))
USB_DP_CHARGER = Role("OTG_FS_DP", (DIGITAL, CONNECT_TWO_LINES), BOTH, "USB")
USB_ID = Role("OTG_FS_ID", (DIGITAL,), TESTER, "USB")
USB_VBUS = Role("OTG_FS_VBUS", (DIGITAL,), TESTER, "USB", five_volts=True)
USB_SOF, USB_NOE = (Role(f"OTG_FS_{f}", (DIGITAL,), TARGET, "USB") for f in ("SOF", "NOE"))
PD_CC1, PD_CC2 = (Role(f, (USB_PD,), BOTH, "UCPD1") for f in ("CC1", "CC2"))
# The other line of the cable: its frames, which the port has to ignore, run on their own time
PD_CC1_IGNORED, PD_CC2_IGNORED = (Role(f, (USB_PD,), BOTH, "UCPD1", apart=True) for f in ("CC1", "CC2"))
CC1, CC2 = (Role(f, (DIGITAL,), BOTH, "UCPD1") for f in ("CC1", "CC2"))
DBCC1, DBCC2 = (Role(f, (DIGITAL,), TESTER, "UCPD1") for f in ("DBCC1", "DBCC2"))
FRSTX1, FRSTX2 = (Role(f, (DIGITAL,), TARGET, "UCPD1") for f in ("FRSTX1", "FRSTX2"))
