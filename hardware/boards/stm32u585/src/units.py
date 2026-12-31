"""The test units (guideline I-3): which roles a test needs at the same time, what has to hold on them, and what it
switches of the supply. A unit runs on one of its peripherals; those behave alike, so one of them is enough. Tests that
need the same are one unit.
"""

import roles as r
from classes import Needs
from inputs import units
from supply import Supply

US, NS = 1e-6, 1e-9

ANY = ("any",)  # each role names its own peripheral
LEVELS = Needs()

# The delays are the steps the old board's units resolve: a cycle of the peripheral's clock at the rate the test picks.

DEBUGGER = (r.SWDIO, r.SWCLK)
BUS_CLOCK = (r.CDSTOP, r.SRDSTOP)  # show when a peripheral asks for its bus clock during sleep

UART = {
    "send": (r.UART_TX, r.MARK),
    "receive": (r.UART_RX, r.MARK),
    "stop sending by CTS": (r.UART_CTS, r.UART_TX),
    "stop receiving by RTS": (r.UART_RX, r.UART_RTS, r.MARK),
    "RS-485": (r.UART_RTS, r.UART_TX, r.MARK),
    "shared line": (r.UART_TX_SHARED,),
    "both lines": (r.UART_TX, r.UART_RX),  # swapped, infrared
}
USART123 = ("USART1", "USART2", "USART3")
UARTS = (*USART123, "UART4", "UART5")  # UART4 and UART5 have no clock and no smartcard mode (RM0456 Table 674)
LPUART = ("LPUART1",)
USARTS = [
    *units("UART", UARTS, Needs(0.5 * US), UART),
    *units(
        "UART",
        USART123,
        Needs(0.5 * US),
        {
            "with clock": (r.UART_CK, r.UART_TX, r.UART_RX),
            "with the tester's clock": (r.UART_CK, r.UART_CTS, r.UART_RX, r.UART_TX, r.MARK),
            "smartcard": (r.UART_TX_SHARED, r.UART_CK, r.MARK),
        },
    ),
    *units(
        "UART",
        UARTS,
        Needs(0.5 * US),
        {
            "during sleep": (r.UART_RX, r.UART_TX, r.CLOCK_32K, r.UART_TRIGGER),
            "status during sleep": (r.UART_RX, r.UART_TX, *BUS_CLOCK),
            "start by comparator": (r.COMPARATOR_IN, r.UART_TX),
        },
    ),
    *units("UART", UARTS, Needs(125 * NS), {"clock change": (r.UART_TX, r.UART_RX, r.CLOCK_32K, r.MARK)}),
    *units(
        "LPUART",
        LPUART,
        Needs(125 * NS),
        {name: (*roles, r.CLOCK_32K) for name, roles in UART.items()}
        | {
            "during sleep": (r.UART_RX, r.UART_TX, r.CLOCK_32K, r.LPUART_TRIGGER, *BUS_CLOCK),
            "start by comparator": (r.COMPARATOR_IN, r.UART_TX, r.CLOCK_32K),
            "clock output": (r.UART_RX, r.MCO),
        },
    ),
]

ADC = [
    *units(
        "ADC1",
        ("ADC1",),
        Needs(167 * NS),
        {
            "trigger": (r.CLOCK_FAST, r.EXTI15, r.MARK),
            "sampling time": (r.CLOCK_FAST, r.ADC_IN, r.EXTI15, r.MARK),
        },
    ),
    *units("ADC1", ("ADC1",), LEVELS, {"data path": (r.ADC_IN, r.ADC_IN_DAC), "differential": r.ADC_IN_PAIR}),
    *units("ADC1", ("ADC1",), LEVELS, {"input": (r.ADC_IN,)}),
    *units("ADC1", ("ADC1",), LEVELS, {"switch booster": (r.CLOCK_FAST, r.ADC_IN)}, Supply.VDD_LOWER),
    *units("ADC4", ("ADC4",), LEVELS, {"data path": (r.ADC_IN_DAC,), "during sleep": (r.ADC_IN,)}),
    *units("ADC4", ("ADC4",), Needs(500 * NS), {"sampling time": (r.CLOCK_FAST, r.ADC_IN, r.EXTI15)}),
    *units("reference voltage", ANY, Needs(voltage=0.1), {"modes": (r.VREF_OUT,)}),
]

COMPS = ("COMP1", "COMP2")
OPAMPS = ("OPAMP1", "OPAMP2")
ANALOG = [
    *units(
        "DAC",
        ("DAC1",),
        Needs(30 * US, voltage=0.1),
        {"output": (r.DAC_OUT,), "during sleep": (r.DAC_OUT, r.CLOCK_32K)},
    ),
    *units("DAC", ("DAC1",), Needs(1 * US), {"trigger": (r.CLOCK_FAST, r.EXTI9, r.MARK)}),
    *units("DAC", ("DAC1",), Needs(250 * NS, voltage=0.1), {"hold": (r.DAC_OUT, r.CLOCK_32K, r.MARK)}),
    *units("comparator", COMPS, LEVELS, {"input": (r.COMP_INP,), "two inputs": (r.COMP_INP, r.COMP_INM, r.COMP_OUT)}),
    *units("comparator", COMPS, Needs(100 * NS), {"output": (r.COMP_INP, r.COMP_OUT)}),
    *units(
        "comparator",
        COMPS,
        LEVELS,
        {"input select": (r.COMP_INP, r.COMP_INP, r.COMP_INM, r.COMP_OUT)},
    ),
    *units(
        "comparator",
        COMPS,
        Needs(1 * US),
        {"stops a timer": (r.CLOCK_FAST, r.COMP_INP, r.TIM_PWM)},
    ),
    # Each has timers of its own that blank it (RM0456 Tables 358 and 359)
    *units(
        "comparator",
        ("COMP1",),
        Needs(1 * US),
        {"COMP1 blanked by a timer": (r.CLOCK_FAST, r.COMP_INP, r.COMP_OUT, r.TIM2_3_CH3)},
    ),
    *units(
        "comparator",
        ("COMP2",),
        Needs(1 * US),
        {"COMP2 blanked by a timer": (r.CLOCK_FAST, r.COMP_INP, r.COMP_OUT, r.TIM15_CH1)},
    ),
    *units("comparator window", ANY, LEVELS, {"mode": r.COMP_WINDOW}),
    *units(
        "amplifier",
        OPAMPS,
        Needs(voltage=0.1),
        {
            "output": (r.OPAMP_OUT,),  # gains, fed by the DAC inside
            "follower": (r.OPAMP_INP, r.OPAMP_OUT),
            "both inputs": (r.OPAMP_INP, r.OPAMP_INM, r.OPAMP_OUT),
            "gain node": (r.OPAMP_INP, r.OPAMP_INM_MEASURED, r.OPAMP_OUT),
        },
    ),
]

SUPPLY = [
    *units("supply", ANY, LEVELS, {"reset at power-on": (r.NRST,)}, Supply.VDD),
    *units(
        "supply",
        ANY,
        LEVELS,
        {
            "VBAT domain": (r.SWDIO, r.SWCLK),
            "backup memory": (),
            "clock failure on VBAT": (r.CLOCK_32K,),
        },
        Supply.VDD,
        Supply.VBAT,
    ),
    *units(
        "supply",
        ANY,
        Needs(250 * NS),
        {
            "active tamper on VBAT": (r.TAMP_OUT, r.TAMP_IN_ACTIVE, r.CLOCK_32K, r.MARK),
            "clock output on VBAT": (r.RTC_OUT, r.CLOCK_32K, r.MARK),
            "time stamp on VBAT": (r.RTC_TS, r.CLOCK_32K),
        },
        Supply.VDD,
        Supply.VBAT,
    ),
    *units(
        "supply",
        ANY,
        Needs(1 * US),
        {"low-speed clock output on VBAT": (r.LSCO, r.CLOCK_32K, r.NRST)},
        Supply.VDD,
        Supply.VBAT,
    ),
    *units("supply", ANY, LEVELS, {"VDDIO2": (r.ANY_VDDIO2,)}, Supply.VDDIO2),
    *units("supply", ANY, LEVELS, {"VDDUSB": (r.USB_DP,)}, Supply.VDDUSB),
    *units("supply", ANY, LEVELS, {"VDDA": (r.MARK,)}, Supply.VDDA),  # its two monitors
    *units("supply", ANY, LEVELS, {"monitor levels": (r.NRST, r.MARK)}, Supply.VDD_LOWER),
    *units("supply", ANY, LEVELS, {"read-out protection": (*DEBUGGER, r.NRST, r.BOOT0, r.MARK)}, Supply.VDD),
    *units("regulator", ANY, Needs(voltage=0.2), {"mode": (r.REGULATOR,)}),
    *units(
        "sleep",
        ANY,
        Needs(1 * US),
        {
            "status pins": (r.CSLEEP, r.CDSTOP, r.SRDSTOP, r.TIM2_CH, r.NRST),
            "status pins, autonomous": (r.CSLEEP, r.CDSTOP, r.SRDSTOP, r.MARK),
            "wake-up time": (r.WKUP1, r.MARK),
            "wake by event": (r.WKUP1, r.CSLEEP, r.CDSTOP),
        },
    ),
    *units(
        "sleep",
        ANY,
        LEVELS,
        {
            "wake-up pins": (r.WKUP, r.WKUP),
            "pulls": (r.ANY, r.WKUP1),
            "pull on a debug pin": (r.NJTRST, r.WKUP1),
            "external monitor input": (r.PVD_IN,),
        },
    ),
]

CLOCKS = [
    *units("clock", ANY, Needs(30 * US), {"32 kHz crystal": (*r.CRYSTAL_32K, r.MCO)}, Supply.VDD_LOWER),
    *units("clock", ANY, Needs(125 * NS), {"fast crystal": (*r.CRYSTAL_FAST, r.MCO)}),
    # The inner oscillators of 16 and 48 MHz, divided by up to 16
    *units("clock", ANY, Needs(125 * NS), {"output": (r.MCO, r.MARK), "trim by pin": (r.CRS_SYNC, r.MCO)}),
    *units("clock", ANY, Needs(21 * NS), {"trim input filter": (r.CRS_SYNC,)}),
    *units(
        "clock",
        ANY,
        Needs(1 * US),
        {
            "fast, from the tester": (r.CLOCK_FAST, r.CLOCK_FAST_OUT, r.MCO, r.MARK),
            "32 kHz, from the tester": (r.CLOCK_32K, r.CLOCK_32K_OUT, r.MARK),
            "32 kHz on the output": (r.CLOCK_32K, r.MCO),
            "low-speed output": (r.CLOCK_32K, r.LSCO, r.NRST),
            "audio input": (r.AUDIOCLK, r.MARK),
            "failure stops a timer": (r.CLOCK_FAST, r.TIM_PWM),
        },
    ),
]

RTC = [
    *units(
        "RTC",
        ANY,
        Needs(1 * US),
        {
            "time stamp": (r.RTC_TS, r.CLOCK_32K, r.CLOCK_FAST, r.MARK),
            "clock": (r.CLOCK_32K, r.CLOCK_FAST, r.MARK),
            "calibration output": (r.RTC_OUT, r.CLOCK_32K, r.MARK),
            "alarm output": (r.RTC_OUT1_OPEN, r.CLOCK_32K),
            "both outputs": (r.RTC_OUT1, r.RTC_OUT2),
            "stop by debugger": (r.RTC_OUT, r.CLOCK_32K, *DEBUGGER),
            "output during reset": (r.NRST, r.RTC_OUT, r.CLOCK_32K),
            "reference clock": (r.RTC_REFIN, r.CLOCK_32K, r.RTC_OUT2),
        },
    ),
    *units(
        "tamper",
        ANY,
        Needs(1 * US),
        {
            "active, shared": (r.TAMP_OUT3, r.TAMP_IN3, r.TAMP_IN2, r.CLOCK_32K),
            "active, several outputs": (
                *(r.TAMP_OUT3, r.TAMP_IN3, r.TAMP_OUT8, r.TAMP_IN8),
                *(r.TAMP_OUT1, r.TAMP_IN5, r.CLOCK_32K),
            ),
            "passive": (r.TAMP_IN, r.CLOCK_32K),
            "in deep sleep": (r.TAMP_IN_LOW_POWER, r.CLOCK_32K),
            "with time stamp": (r.TAMP_IN, r.CLOCK_32K, r.CLOCK_FAST, r.MARK),
            "with alarm output": (r.TAMP_IN, r.RTC_OUT, r.CLOCK_FAST, r.CLOCK_32K),
        },
    ),
]

DEBUG = [
    *units(
        "debug",
        ANY,
        Needs(0.5 * US),
        {
            "boot": (r.SWDIO, r.SWCLK, r.NRST, r.BOOT0, r.MARK),
            "trace on one wire": (r.JTDO, r.SWDIO, r.SWCLK),
            "trace port": r.TRACE,
            "JTAG": (r.NRST, r.NJTRST, r.SWDIO, r.SWCLK, r.JTDI, r.JTDO),
        },
    ),
]

PINS = [
    *units(
        "pin",
        ANY,
        Needs(1 * US),
        {
            "input and interrupt": (r.ANY, r.MARK),
            "drive": (r.ANY_PULL_UP, r.MARK),
            "low-power port": (r.LPGPIO, r.MARK),
        },
    ),
    *units(
        "pin",
        ANY,
        LEVELS,
        {
            "state at reset": (r.NRST, r.ANY),
            "RTC pins in sleep": (r.NRST, r.RTC_PIN),
            "CC1 at reset": (r.NRST, r.CC1, r.DBCC1),
            "oscillator pins": (r.CLOCK_FAST, r.CLOCK_FAST_OUT),
            "timer output": (r.TIM2_CH1,),
        },
    ),
]

DMA = units(
    "DMA",
    ANY,
    Needs(1 * US),
    {
        "trigger": (r.EXTI_DMA, r.MARK, r.MARK),
        "request": (r.TIM2_CH1, r.MARK, r.EXTI_DMA, r.MARK),
        "low-power trigger": (r.EXTI_LPDMA, r.LPGPIO, r.MARK),
        "beats": (r.MARK, r.MARK, r.MARK, r.MARK),
        "pin read": (r.ANY, r.TIM2_CH1, r.MARK),
        "low-power beats": (r.LPGPIO, r.LPGPIO, r.LPGPIO),
        "tamper trigger": (r.CLOCK_32K, r.TAMP_IN_LOW_POWER, r.LPGPIO),
    },
)

FDCAN = units(
    "CAN",
    ("FDCAN1",),
    Needs(125 * NS),
    {
        "node": (r.FDCAN_TX, r.FDCAN_RX, r.MARK),
        "receive": (r.FDCAN_RX, r.MARK),
        "clock from the tester": (r.CLOCK_FAST, r.FDCAN_TX, r.FDCAN_RX, r.MARK),
    },
)

I2CS = ("I2C1", "I2C2", "I2C3", "I2C4")
I2C = [
    *units(
        "I2C",
        I2CS,
        Needs(1 * US),
        {
            "bus": (r.I2C_SCL, r.I2C_SDA, r.MARK),
            "stop by debugger": (r.I2C_SCL, r.I2C_SDA, *DEBUGGER),  # the timeout
            "start by comparator": (r.COMPARATOR_IN, r.I2C_SCL, r.I2C_SDA),
        },
    ),
    *units("I2C", I2CS, Needs(1 * US), {"alert": (r.I2C_SMBA, r.I2C_SCL, r.I2C_SDA, r.MARK)}),  # and its answer
    # I2C3 has triggers of its own and runs in deeper sleep than the others
    *units(
        "I2C",
        ("I2C1", "I2C2", "I2C4"),
        Needs(1 * US),
        {
            "trigger, CPU domain": (r.EXTI_I2C, r.I2C_SCL, r.I2C_SDA),
            "during sleep, CPU domain": (r.I2C_SCL, r.I2C_SDA, *BUS_CLOCK),
        },
    ),
    *units("I2C", ("I2C3",), Needs(1 * US), {"trigger": (r.EXTI5, r.I2C_SCL, r.I2C_SDA)}),
    *units(
        "I2C",
        ("I2C3",),
        Needs(1 * US),
        {"during sleep": (r.I2C_SCL, r.I2C_SDA, r.CDSTOP, r.SRDSTOP)},
    ),
]

SPI_BUS = (r.SPI_SCK, r.SPI_NSS, r.SPI_MOSI, r.SPI_MISO)
SPI_BY_COMPARATOR = (r.COMPARATOR_IN, r.SPI_SCK, r.SPI_MOSI)
SPI = [
    *units(
        "SPI",
        ("SPI1", "SPI2"),
        Needs(125 * NS),
        {"bus": (*SPI_BUS, r.MARK), "ready": (r.SPI_SCK, r.SPI_RDY, r.MARK), "select": (r.SPI_SCK, r.SPI_NSS, r.MARK)},
    ),
    *units(
        "SPI",
        ("SPI1", "SPI2"),
        Needs(2 * US),
        {"trigger": (r.EXTI_SPI, r.SPI_SCK, r.SPI_MOSI), "start by comparator": SPI_BY_COMPARATOR},
    ),
    *units("SPI", ("SPI1", "SPI2"), Needs(1 * US), {"during sleep": (*SPI_BUS, *BUS_CLOCK)}),
    *units("SPI3", ("SPI3",), Needs(125 * NS), {"bus": SPI_BUS, "ready": (r.SPI_SCK, r.SPI_RDY, r.MARK)}),
    *units("SPI3", ("SPI3",), Needs(2 * US), {"start by comparator": SPI_BY_COMPARATOR}),
    *units("SPI3", ("SPI3",), Needs(1 * US), {"during sleep": (r.EXTI_SPI3, *SPI_BUS, *BUS_CLOCK)}),  # and its trigger
]

SAI = [
    *units(
        "SAI",
        ("SAI1", "SAI2"),
        Needs(125 * NS),
        {
            "one block": (r.SAI_SCK_A, r.SAI_FS_A, r.SAI_SD_A, r.MARK),
            "two blocks": (
                *(r.SAI_SCK_A, r.SAI_FS_A, r.SAI_SD_A),
                *(r.SAI_SD_B, r.SAI_SCK_B, r.SAI_MCLK_B, r.MARK),
            ),
            "independent blocks": (
                *(r.SAI_SCK_A, r.SAI_FS_A, r.SAI_SD_A, r.SAI_MCLK_A),
                *(r.SAI_SCK_B, r.SAI_FS_B, r.SAI_SD_B_OWN, r.SAI_MCLK_B, r.MARK),
            ),
            "clocks": (r.SAI_MCLK_A, r.SAI_SCK_A, r.SAI_FS_A, r.MARK),
            "S/PDIF": (r.SAI_SD_A,),
            "audio clock": (r.AUDIOCLK, r.SAI_MCLK_A),
        },
    ),
    *units(
        "SAI",
        ANY,
        Needs(125 * NS),
        {
            "SAI1 on SAI2's clocks": (*r.SAI2_CLOCKS, r.SAI1_SD_A, r.SAI1_SD_B, r.MARK),
            "SAI2 on SAI1's clocks": (*r.SAI1_CLOCKS, r.SAI2_SD_B, r.MARK),
        },
    ),
    *units("SAI", ("SAI1",), Needs(125 * NS), {"microphones": (*r.SAI_PDM, r.SAI_FS_A, r.MARK)}),
]

MDF = [
    *units(
        "filter",
        ("MDF1",),
        Needs(250 * NS),
        {
            "clock output": (r.MDF_CCK, r.MDF_SDI, r.MARK),
            "with ADF": (r.MDF_CCK, r.ADF_CCK, r.MDF_SDI, r.ADF_SDI, r.MARK),
            "clock input": (r.MDF_CKI0, r.MDF_SDI0, r.MARK),
            "common clock": (r.MDF_CCK, r.MDF_SDI0, r.MDF_SDI_OTHER, r.MARK),
            "both clocks": (r.MDF_CCK0, r.MDF_CCK1, r.MARK),
            "trigger": (r.EXTI11, r.MDF_CCK, r.MDF_SDI),
            "stops a timer": (r.MDF_CKI0, r.MDF_SDI0, r.TIM_PWM),
            "audio clock": (r.AUDIOCLK, r.MDF_CCK, r.MARK),
        },
    ),
    *units(
        "filter ADF",
        ANY,
        Needs(250 * NS),
        {
            "clock and data": (r.ADF_CCK, r.ADF_SDI, r.MARK),
            "trigger": (r.EXTI15, r.ADF_CCK, r.ADF_SDI),
            "audio clock": (r.AUDIOCLK, r.ADF_CCK, r.MARK),
            "both clocks": (r.ADF_CCK0, r.ADF_CCK1, r.MARK),
        },
    ),
    *units("filter ADF", ANY, Needs(1 * US), {"during sleep": (r.ADF_CCK, r.ADF_SDI, *BUS_CLOCK)}),
]

SD = (r.SDMMC_CK, r.SDMMC_CMD)
SDMMC = [
    *units(
        "SDMMC",
        ("SDMMC1", "SDMMC2"),
        Needs(125 * NS),
        {"command": (*SD, r.MARK), "data, 1 bit": (*SD, r.SDMMC_D[0], r.MARK)},
    ),
    *units("SDMMC", ("SDMMC1", "SDMMC2"), Needs(fast_edges=True), {"delay block": (*SD, r.SDMMC_D[0])}),
    *units(
        "SDMMC",
        ("SDMMC1",),
        Needs(250 * NS),
        {
            "data, 4 bits": (*SD, *r.SDMMC_D[:4], r.MARK),
            "data, 8 bits": (r.SDMMC_CK, *r.SDMMC_D),
            "card interrupt": (r.SDMMC_CK, r.SDMMC_D[0], r.SDMMC_D1_INTERRUPT),
            "command direction": (*SD, r.SDMMC_CDIR, r.MARK),
            "D0 direction": (*SD, r.SDMMC_D[0], r.SDMMC_D0DIR, r.MARK),
            "D1 to D3 direction": (*SD, *r.SDMMC_D[:3], r.SDMMC_D123DIR, r.MARK),
            "clock input": (*SD, r.SDMMC_CKIN, *r.SDMMC_D[:4]),  # double data rate takes four lines
        },
    ),
]

OSPI = (r.OSPI_CLK, r.OSPI_NCS)
OCTOSPI = [
    *units(
        "OCTOSPI",
        ("OCTOSPIM_P1", "OCTOSPIM_P2"),
        Needs(fast_edges=True),
        {"delay block": (*OSPI, *r.OSPI_IO[:2], r.OSPI_DQS)},
    ),
    *units(
        "OCTOSPI",
        ("OCTOSPIM_P1", "OCTOSPIM_P2"),
        Needs(250 * NS),
        {
            "8 bits": (*OSPI, *r.OSPI_IO, r.OSPI_DQS, r.MARK),
            "1 bit": (*OSPI, *r.OSPI_IO[:2], r.MARK),
            "inverted clock": (*OSPI, r.OSPI_NCLK),
        },
    ),
    *units(
        "OCTOSPI",
        ANY,
        Needs(250 * NS),
        {
            "both ports": (r.OSPI1_CLK, r.OSPI1_NCS, r.OSPI1_DQS, r.OSPI2_CLK, r.OSPI2_NCS, r.OSPI2_DQS),
            "both ports, data": (r.OSPI1_IO0, r.OSPI1_IO4, r.OSPI2_IO0, r.OSPI2_IO4),
            "shared port": (r.OSPI1_CLK, r.OSPI1_IO0, r.OSPI1_NCS, r.OSPI2_NCS),
        },
    ),
]

FMC_BUS = (r.FMC_NE, r.FMC_NOE, r.FMC_NWE)
FMC_NAND = (r.FMC_NCE, r.FMC_NOE, r.FMC_NWE)
FMC = units(
    "memory",
    ("FMC",),
    Needs(250 * NS),
    {
        "8 bits": (*FMC_BUS, r.FMC_NL, r.FMC_NBL0, r.FMC_D_RELEASED),
        "16 bits": (*FMC_BUS, r.FMC_NL, r.FMC_NBL0, r.FMC_NBL1, r.FMC_A0, r.FMC_D_RELEASED, r.FMC_D_HIGH),
        "shared lines": (*FMC_BUS, r.FMC_NL, r.FMC_NBL0, r.FMC_DA0, r.FMC_A16),
        "wait": (*FMC_BUS, r.FMC_NWAIT, r.FMC_D_LOW),
        "with clock": (
            *(r.FMC_CLK, *FMC_BUS, r.FMC_NL, r.FMC_NBL0, r.FMC_NWAIT),
            *(r.FMC_D_LOW, r.FMC_D_HIGH, r.FMC_A0, r.FMC_A16),
        ),
        "bursts": (r.FMC_CLK, *FMC_BUS, r.FMC_NL, r.FMC_A0, r.FMC_A1, r.FMC_A2, r.FMC_D_LOW),
        "addresses": (r.FMC_NE, r.FMC_A0, r.FMC_A24, r.FMC_A25),
        "banks": (r.FMC_NE1, r.FMC_NE2, r.FMC_NE3, r.FMC_NE4),
        "free clock": (r.FMC_CLK, r.FMC_NE1, r.FMC_NE2, r.MARK),
        "write buffer": (r.FMC_NE1, r.FMC_NE2, r.FMC_NWE, r.FMC_NOE, r.MARK),
        "NAND": (*FMC_NAND, r.FMC_CLE, r.FMC_ALE, r.FMC_D_RELEASED, r.FMC_D_HIGH),
        "NAND ready": (*FMC_NAND, r.FMC_NWAIT, r.FMC_INT, r.MARK),
        "idle in sleep": (*FMC_BUS, r.FMC_NL, r.FMC_CLK, r.FMC_D_LOW, r.WKUP, r.MARK),
    },
)

DCMI_SYNC = (r.DCMI_CLOCK, r.DCMI_HSYNC, r.DCMI_VSYNC)
CAMERA = [
    *units(
        "camera",
        ("DCMI",),
        Needs(250 * NS),
        {
            "sync": (*DCMI_SYNC, r.MARK),
            "one data line": (*DCMI_SYNC, r.DCMI_D_ANY, r.MARK),
            "8 bits": (*DCMI_SYNC, *r.DCMI_D[:8], r.MARK),
            "upper bits": (*DCMI_SYNC, r.DCMI_D[0], *r.DCMI_D[8:]),
        },
    ),
    *units(
        "parallel port",
        ("PSSI",),
        Needs(250 * NS),
        {
            "one data line": (r.PSSI_CLOCK, r.PSSI_D_ANY, r.MARK),
            "flow control": (r.PSSI_CLOCK, r.PSSI_D_ANY, r.PSSI_DE, r.PSSI_RDY, r.MARK),
            "8 bits": (r.PSSI_CLOCK, *r.PSSI_D[:8]),
            "upper bits": (r.PSSI_CLOCK, r.PSSI_D[0], *r.PSSI_D[8:]),
        },
    ),
    *units(
        "parallel port",
        ("PSSI",),
        Needs(1 * US),
        {"shared flow control": (r.PSSI_CLOCK, r.PSSI_D_ANY, r.PSSI_RDY_SHARED, r.MARK)},
    ),
]

CH12 = (r.TIM_CH1, r.TIM_CH2)
TIMERS = [
    *units(
        "timer",
        ("TIM1", "TIM8"),
        Needs(1 * US),
        {
            "output": (r.TIM_CH1, r.MARK),
            "complementary": (r.TIM_CH1, r.TIM_CH1N, r.MARK),
            "channel 4 complementary": (r.TIM_CH4, r.TIM_CH4N, r.MARK),
            "six steps": (r.TIM_CH1, r.TIM_CH1N, r.TIM_CH2, r.MARK),
            "break": (r.TIM_BKIN, r.TIM_CH1, r.TIM_CH1N, r.MARK),
            "two breaks": (r.TIM_BKIN, r.TIM_BKIN2, r.TIM_CH1, r.TIM_CH1N),
            "shared break": (r.TIM_BKIN_SHARED, r.MARK),
            "shared break 2": (r.TIM_BKIN2_SHARED, r.MARK),
            "two channels": CH12,
            "external trigger": (r.TIM_ETR, r.TIM_CH1),
            "three channels": (*CH12, r.TIM_CH3),
            "encoder index": (*CH12, r.TIM_ETR, r.TIM_CH3, r.TIM_CH4),
            "encoder pulse": (*CH12, r.TIM_CH4),
            "pulse on compare": (r.TIM_CH3, r.TIM_CH4),
            "direction output": (r.TIM_CH4, r.TIM_CH3, r.TIM_CH3N),
            "stop by debugger": (r.TIM_CH1, r.TIM_CH1N, r.SWDIO, r.SWCLK),
            "stop by supply monitor": (r.PVD_IN, r.TIM_CH1),
        },
    ),
    *units("timer", ("TIM8",), Needs(1 * US), {"hall sensor": (r.TIM_CH1, r.TIM_CH2, r.TIM1_CH1)}),
    *units(
        "timer",
        ("TIM2", "TIM3", "TIM4", "TIM5"),
        Needs(1 * US),
        {
            "general: channel": (r.TIM_CH1,),
            "general: preload": (r.TIM_CH1, r.TIM_CH3, r.MARK),
            "general: two channels": CH12,
            "general: external trigger": (r.TIM_ETR, r.TIM_CH1),
            "general: three channels": (*CH12, r.TIM_CH3),
            "general: encoder index": (*CH12, r.TIM_ETR, r.TIM_CH3, r.TIM_CH4),
            "general: upper channels": (r.TIM_CH3, r.TIM_CH4),
            "general: stop by debugger": (r.TIM_CH1, r.SWDIO, r.SWCLK),
            "general: output in sleep": (r.TIM_CH1, r.WKUP2),
            "general: comparator": (r.COMPARATOR_IN, r.TIM_CH1),
        },
    ),
    *units("timer", ("TIM5",), Needs(1 * US), {"chained": (r.TIM_CH1, r.TIM_CH2, r.TIM2_4_CH1)}),
    *units(
        "timer",
        ("TIM15", "TIM16", "TIM17"),
        Needs(1 * US),
        {
            "small: output": (r.TIM_CH1, r.MARK),
            "small: complementary": (r.TIM_CH1, r.TIM_CH1N, r.MARK),
            "small: break": (r.TIM_BKIN, r.TIM_CH1, r.TIM_CH1N, r.MARK),
            "small: shared break": (r.TIM_BKIN_SHARED, r.MARK),
            "small: clock failure": (r.CLOCK_FAST, r.TIM_BKIN_SHARED, r.TIM_CH1),
            "small: stop by debugger": (r.TIM_CH1, r.TIM_CH1N, *DEBUGGER),
            "small: stop by supply monitor": (r.PVD_IN, r.TIM_CH1),
        },
    ),
    *units(
        "timer",
        ("TIM15",),
        Needs(1 * US),
        {
            "TIM15: two channels": CH12,
            "TIM15: channel 2": (r.TIM_CH2, r.MARK),
            "TIM15: chained": (*CH12, r.TIM2_4_CH1, r.MARK),
            "TIM15: by TIM16": (r.TIM16_CH1, r.TIM_CH1),
        },
    ),
    *units("timer", ANY, Needs(1 * US), {"infrared": (r.IR_OUT, r.TIM16_CH1, r.TIM17_CH1)}),
    *units("timer", ANY, Needs(1 * US), {"on the tester's clock": (r.CLOCK_FAST,), "on 32 kHz": (r.CLOCK_32K,)}),
]
LPTIM123 = ("LPTIM1", "LPTIM2", "LPTIM3")
LPTIM = [
    *units(
        "low-power timer",
        LPTIM123,
        Needs(125 * NS),
        {
            "output": (r.LPTIM_CH1, r.CLOCK_32K, r.MARK),
            "external clock": (r.LPTIM_IN1, r.LPTIM_CH1, r.CLOCK_32K, r.MARK),
            "external trigger": (r.LPTIM_ETR, r.LPTIM_CH1, r.CLOCK_32K),
            "external clock and trigger": (r.LPTIM_IN1, r.LPTIM_ETR, r.LPTIM_CH1, r.CLOCK_32K, r.MARK),
            "comparator": (r.COMPARATOR_IN, r.LPTIM_CH1, r.CLOCK_32K),
            "capture": (r.LPTIM_CH1, r.LPTIM_CH2, r.CLOCK_32K),
        },
    ),
    *units("low-power timer", LPTIM123, Needs(1 * US), {"stop by debugger": (r.LPTIM_CH1, r.CLOCK_32K, *DEBUGGER)}),
    *units("low-power timer", ("LPTIM1", "LPTIM2"), LEVELS, {"encoder": (r.LPTIM_IN1, r.LPTIM_IN2)}),
    *units(
        "low-power timer",
        ("LPTIM4",),
        Needs(30 * US),
        {
            "LPTIM4 output": (r.LPTIM_OUT, r.CLOCK_32K, r.MARK),
            "LPTIM4 stop by debugger": (r.LPTIM_OUT, r.CLOCK_32K, *DEBUGGER),
        },
    ),
    *units(
        "low-power timer",
        ("LPTIM4",),
        Needs(125 * NS),
        {"LPTIM4 external clock and trigger": (r.LPTIM_IN1, r.LPTIM_ETR, r.LPTIM_OUT, r.CLOCK_32K, r.MARK)},
    ),
]

TOUCH = [
    *units(
        "touch",
        tuple(f"TSC_G{i}" for i in range(1, 9)),
        Needs(0.5 * US),
        {
            "one electrode": (r.TSC_IO, r.TSC_IO, r.MARK),
            "sync": (r.TSC_SYNC, r.TSC_IO, r.TSC_IO, r.MARK),
        },
    ),
    *units(
        "touch",
        tuple(f"TSC_G{i}" for i in range(2, 9)),
        Needs(0.5 * US),
        {"two electrodes": (r.TSC_IO, r.TSC_IO, r.TSC_IO)},
    ),
    *units("touch", ANY, Needs(0.5 * US), {"two groups": (r.TSC_G4_IO, r.TSC_G4_IO, r.TSC_G6_IO, r.TSC_G6_IO)}),
]

USB = [
    *units(
        "USB",
        ANY,
        Needs(21 * NS),
        {
            "device": (r.CLOCK_FAST, r.USB_DP, r.USB_DM, r.MARK),
            "host": (r.CLOCK_FAST, r.USB_DP_DEVICE, r.USB_DM_DEVICE, r.MARK),
            "frame output": (r.USB_SOF, r.USB_DP_DEVICE, r.USB_DM_DEVICE),
            "drive output": (r.USB_NOE, r.USB_DP_DEVICE, r.USB_DM_DEVICE),
            "during sleep": (r.CLOCK_32K, r.USB_DP_DEVICE, r.USB_DM, r.MARK),
        },
    ),
    *units("USB", ANY, LEVELS, {"charger": (r.USB_DP_CHARGER, r.USB_DM), "ID": (r.USB_ID,)}),
    *units(
        "USB",
        ANY,
        Needs(21 * NS),
        {"role change": (r.USB_DP_DEVICE, r.USB_DM, r.USB_VBUS, r.USB_ID, r.MARK, r.MARK)},
        Supply.VBUS,
    ),
    *units(
        "USB-PD",
        ANY,
        Needs(62 * NS),
        {
            "frames on CC1": (r.PD_CC1, r.PD_CC2_IGNORED, r.MARK),
            "frames on CC2": (r.PD_CC2, r.PD_CC1_IGNORED, r.MARK),
        },
    ),
    *units(
        "USB-PD",
        ANY,
        LEVELS,
        {
            "fast role swap": (r.FRSTX1, r.FRSTX2, r.MCO, r.MARK),
            "cable detection": (r.PD_CC1, r.PD_CC2, r.MARK),
            "wake-up": (r.CLOCK_32K, r.CC1, r.MARK),
            "dead battery": (r.CC2, r.DBCC2, r.MARK),
        },
    ),
]

UNITS = (
    *(*USARTS, *ADC, *ANALOG, *SUPPLY, *CLOCKS, *RTC, *DEBUG, *PINS, *DMA, *FDCAN, *I2C, *SPI, *SAI, *MDF),
    *(*SDMMC, *OCTOSPI, *FMC, *CAMERA, *TIMERS, *LPTIM, *TOUCH, *USB),
)
