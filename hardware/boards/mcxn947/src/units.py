"""The test units (guideline I-3): which roles a test needs at the same time, what has to hold on them, and what it
switches of the supply. A unit runs on one of its peripherals; those behave alike, so one of them is enough. Tests that
need the same are one unit. RM is the reference manual, MCXNP184M150F70RM rev. 8.
"""

import roles as r
from classes import Needs
from inputs import units
from supply import Supply

US, NS = 1e-6, 1e-9

ANY = ("any",)  # each role names its own peripheral
LEVELS = Needs()

SUPPLY = [
    *units("supply", ANY, LEVELS, {"reset at power-on": (r.NRST, r.BOOT0, r.MARK)}, Supply.VDD),
    *units("supply", ANY, LEVELS, {"monitor levels": (r.NRST, r.MARK)}, Supply.VDD_LOWER),
    *units("supply", ANY, LEVELS, {"VDD_P2": (r.PORT2,)}, Supply.VDD_P2),
    *units("supply", ANY, LEVELS, {"VDD_USB": (r.USB0_DP,)}, Supply.VDD_USB),
    *units(
        "VBAT mode",
        ANY,
        LEVELS,
        {
            "registers and memory": (r.SWDIO, r.SWCLK),
            "wake-up pin": (r.WAKEUP_VBAT, r.CLOCK_32K),  # by the alarm, the timer, the clock monitor
            "port 5": (r.PORT5, r.PORT5, r.WAKEUP_VBAT),
        },
        Supply.VDD,
        Supply.VDD_BAT,
    ),
    *units(
        "VBAT mode",
        ANY,
        Needs(1 * US),
        {
            "active tamper": (r.TAMPER_OUT, r.TAMPER_ACTIVE, r.CLOCK_32K, r.WAKEUP_VBAT),
            "passive tamper": (r.TAMPER, r.CLOCK_32K, r.WAKEUP_VBAT),
            "clock output": (r.RTC_CLKOUT, r.CLOCK_32K),
        },
        Supply.VDD,
        Supply.VDD_BAT,
    ),
    *units("supply", ANY, LEVELS, {"low VDD_BAT": (r.MARK, r.NRST)}, Supply.VDD_BAT_LOWER),  # interrupt, reset
    # resets the running chip; VDD goes off too before both come back (data sheet 3.5)
    *units("supply", ANY, LEVELS, {"loss of VDD_BAT": (r.MARK, r.NRST)}, Supply.VDD, Supply.VDD_BAT),
    # The detector ends in a tamper event, whose flag should hold the pin low (the security manual has the details): it
    # is read with VDD_BAT back at its full level, since the lowered one's high is too low for a tester
    *units("VBAT mode", ANY, LEVELS, {"low VDD_BAT": (r.WAKEUP_VBAT_LOW,)}, Supply.VDD, Supply.VDD_BAT_LOWER),
]

SLEEP = [
    *units("sleep", ANY, LEVELS, {"VDD_P2 off": (r.PORT2, r.LPREQ, r.WAKEUP_NOT_P2)}, Supply.VDD_P2),  # as each port's
    *units("sleep", ANY, LEVELS, {"wake by VDD_USB": (r.USB0_DP, r.LPREQ)}, Supply.VDD_USB),
    *units("sleep", ANY, Needs(125 * NS), {"shortest wake-up": (r.WAKEUP, r.MARK)}),  # 0.22 us (data sheet, Table 19)
    *units(
        "sleep",
        ANY,
        Needs(1 * US),
        {
            "power request": (r.LPREQ, r.WAKEUP, r.MARK),  # and DMA or a trigger by the wake-up pin
            "debugger": (r.SWDIO, r.SWCLK, r.LPREQ, r.WAKEUP),
            "wake by port 5": (r.PORT5, r.LPREQ),
            "wake by reset": (r.NRST, r.LPREQ),
            "wake-up filter": (r.WAKEUP, r.CLOCK_32K, r.LPREQ, r.MARK),  # its cycles of the 32 kHz clock
        },
    ),
    *units("sleep", ANY, LEVELS, {"two wake-up pins": (r.WAKEUP, r.WAKEUP), "pin states": (r.ANY, r.WAKEUP)}),
]

CLOCKS = [
    *units("clock", ANY, Needs(30 * US), {"32 kHz crystal": (*r.CRYSTAL_32K, r.CLKOUT)}),
    # The PLLs on it, the trims, and the USB PLL, which takes 12 MHz and more
    *units("clock", ANY, Needs(21 * NS), {"fast, from the tester": (r.CLOCK_FAST, r.CLKOUT, r.MARK)}),
    *units("clock", ANY, Needs(125 * NS), {"fast crystal": (*r.CRYSTAL_FAST, r.CLKOUT)}),
    *units(
        "clock",
        ANY,
        Needs(1 * US),
        {
            "32 kHz, from the tester": (r.CLOCK_32K, r.CLKOUT, r.MARK),
            "fast, its loss": (r.CLOCK_FAST, r.CLKOUT, r.NRST, r.MARK),
            "32 kHz, its loss": (r.CLOCK_32K, r.NRST, r.MARK),
            "frequency measurement": (r.FREQME_IN0, r.FREQME_IN1, r.MARK),
            "during sleep": (r.CLOCK_FAST, r.CLOCK_32K, r.CLKOUT, r.LPREQ, r.NRST),  # what stays on, and its loss
            "RTC output": (r.RTC_CLKOUT, r.CLOCK_32K, r.CLKOUT, r.MARK),
        },
    ),
]

TAMPER = units(
    "tamper",
    ANY,
    Needs(1 * US),
    {
        "passive": (r.TAMPER, r.CLOCK_32K, r.MARK),
        "active": (r.TAMPER_OUT, r.TAMPER_ACTIVE, r.CLOCK_32K),
        "reset": (r.TAMPER, r.CLOCK_32K, r.NRST),
    },
)

BOOT_PINS = (r.NRST, r.BOOT0)
DEBUG = [
    *units(
        "debug",
        ANY,
        Needs(0.5 * US),
        {
            "boot": (r.SWDIO, r.SWCLK, *BOOT_PINS, r.MARK),
            "ISP by the debugger": (r.SWDIO, r.SWCLK, *BOOT_PINS, *r.ISP_UART),
            "trace on one wire": (r.SWO, r.SWDIO, r.SWCLK),
            "trace port": r.TRACE,
            "JTAG": (r.SWDIO, r.SWCLK, r.TDI, r.SWO, r.NRST, r.ANY),  # and the boundary scan
        },
    ),
    *units(
        "boot ROM",
        ANY,
        Needs(0.5 * US),
        {
            "UART": (*BOOT_PINS, *r.ISP_UART),
            "I2C": (*BOOT_PINS, *r.ISP_I2C),
            "SPI": (*BOOT_PINS, *r.ISP_SPI, r.ANY),  # any pin as the request line
            "interface detection": (*BOOT_PINS, *r.ISP_UART, *r.ISP_I2C, *r.ISP_SPI, *r.ISP_CAN),
        },
    ),
    *units("boot ROM", ANY, Needs(125 * NS), {"CAN": (*BOOT_PINS, *r.ISP_CAN)}),  # 1 Mbit/s
    *units("boot ROM", ("PIN_USB0",), Needs(21 * NS), {"USB0": (*BOOT_PINS, r.USB_DP, r.USB_DM, r.USB0_VBUS)}),
    *units(
        "boot ROM",
        ("PIN_USB1",),
        Needs(21 * NS),
        {"USB1": (*BOOT_PINS, r.USB_DP, r.USB_DM, r.USB1_VBUS, *r.CRYSTAL_FAST)},  # needs the crystal (RM 15.2.1)
        Supply.VBUS,
    ),
    # The flash's clock is the target's, 30 MHz at the least and 48 MHz on one bit (RM Table 235, 15.4.5.1); the tester
    # sends its answer in time with it
    *units(
        "boot ROM",
        ("FLEXSPI0_A", "FLEXSPI0_B"),
        Needs(21 * NS),
        {
            "outer flash": (*BOOT_PINS, r.FLEXSPI_SCLK, r.FLEXSPI_SS0, *r.FLEXSPI_DATA, r.FLEXSPI_DQS, r.ANY),
            "outer flash, programmed": (
                *BOOT_PINS,
                *r.ISP_UART,
                r.FLEXSPI_SCLK,
                r.FLEXSPI_SS0,
                *r.FLEXSPI_DATA,
                r.FLEXSPI_DQS,
            ),
        },
    ),
    # The ROM waits longer for the flash after a power-on
    *units(
        "boot ROM",
        ("FLEXSPI0_A", "FLEXSPI0_B"),
        Needs(21 * NS),
        {"outer flash after power-on": (*BOOT_PINS, r.FLEXSPI_SCLK, r.FLEXSPI_SS0, *r.FLEXSPI_DATA[:2])},
        Supply.VDD,
    ),
    *units(
        "boot ROM",
        ("FLEXSPI0_A",),
        Needs(21 * NS),
        {
            "outer flash, inverted clock": (
                *(*BOOT_PINS, r.FLEXSPI_SCLK, r.FLEXSPI_SS0),
                *(*r.FLEXSPI_DATA[:2], r.FLEXSPI_SCLK_INVERTED),
            )
        },
    ),
    *units(
        "boot ROM",
        ANY,
        Needs(21 * NS),
        {
            "recovery flash": (*BOOT_PINS, *r.FLASH_1BIT, r.MARK),
            "recovery flash, programmed": (*BOOT_PINS, *r.ISP_UART, *r.FLASH_1BIT),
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
            "port 5": (r.PORT5, r.MARK),
            "pin interrupt": (r.PIN_INT, r.MARK),
            "pattern match": (*(r.PIN_INT,) * 4, r.MARK),
        },
    ),
    *units("pin", ANY, LEVELS, {"state at reset": (r.NRST, r.ANY)}),
]

DMA = units(
    "DMA",
    ANY,
    Needs(1 * US),
    {
        "stop by debugger": (r.PIN_INT, r.MARK, r.SWDIO, r.SWCLK),
        "pin read": (r.ANY, r.PIN_INT, r.MARK),  # and a trigger with two marks: start and end, or one of each core
        "SmartDMA started by pins": (*(r.SMARTDMA_IN,) * 4, r.SMARTDMA, r.MARK),
        "SmartDMA": (*(r.SMARTDMA,) * 4, r.MARK),
        "SmartDMA, 8 bits": (*(r.SMARTDMA,) * 10,),
    },
)

DEBUGGER = (r.SWDIO, r.SWCLK)
FLEXCOMMS = tuple(f"FC{i}" for i in range(10))
TRIGGERS_ROUTED = FLEXCOMMS[:4]  # the only ones whose trigger outputs 0 to 2 lead anywhere (RM 26.5.1.2)
IN_POWER_DOWN = ("FC0", "FC1")  # the only ones that run there (RM Table 335)
UART = [
    *units(
        "UART",
        FLEXCOMMS,
        Needs(0.5 * US),
        {
            "send": (r.UART_TX, r.MARK),
            "receive": (r.UART_RX, r.MARK),
            "stop sending by CTS": (r.UART_CTS, r.UART_TX),
            "stop receiving by RTS": (r.UART_RX, r.UART_RTS, r.MARK),
            "RS-485": (r.UART_RTS, r.UART_TX, r.UART_RX, r.MARK),
            "shared line": (r.UART_TX_SHARED, r.UART_RTS),
            "both lines": (r.UART_TX, r.UART_RX, r.MARK),  # infrared, Modbus, breaks, timeouts, address match
            "modem lines": (r.UART_DTR, r.UART_DSR, r.UART_DCD, r.MARK),
            "trigger": (r.TRIGGER_SERIAL, r.UART_TX, r.UART_RX),  # as CTS, as RXD, as a carrier on TXD
            "receive from a comparator": (r.CMP_IN_ANY, r.UART_TX, r.MARK),
            "over USB's pins": (r.USB0_DP, r.USB0_DM, r.MARK),  # RM 61.3.3.3
        },
    ),
    *units("UART", TRIGGERS_ROUTED, Needs(0.5 * US), {"trigger output": (r.UART_TX, r.UART_RX, r.TRIGGER_OUT)}),
    *units(
        "UART",
        IN_POWER_DOWN,
        Needs(0.5 * US),
        {
            "in power down": (r.UART_RX, r.UART_TX, r.CLOCK_32K, r.LPREQ),
            "started by a wake-up pin": (r.WAKEUP, r.UART_TX, r.LPREQ),
        },
    ),
]

SPI_BUS = (r.SPI_SCK, r.SPI_PCS0, r.SPI_D0, r.SPI_D1)
SPI = [
    *units(
        "SPI",
        FLEXCOMMS,
        Needs(125 * NS),
        {
            "bus": (*SPI_BUS, r.MARK),  # as controller and as target, one and two bits
            "4 bits": (*SPI_BUS, r.SPI_D2, r.SPI_D3, r.MARK),
            "selects": (r.SPI_SCK, r.SPI_PCS0, r.SPI_PCS1, r.SPI_PCS2, r.SPI_PCS3),
            "host request": (*SPI_BUS, r.SPI_HREQ),
        },
    ),
    *units(
        "SPI",
        FLEXCOMMS,
        Needs(2 * US),
        {
            "trigger": (r.TRIGGER_SERIAL, r.SPI_SCK, r.SPI_D0),
            "stop by debugger": (r.SPI_SCK, r.SPI_PCS0, r.SPI_D0, *DEBUGGER),
        },
    ),
    # The end of a frame, the end of a received word
    *units("SPI", TRIGGERS_ROUTED, Needs(1 * US), {"trigger output": (r.SPI_SCK, r.SPI_PCS0, r.SPI_D0, r.TRIGGER_OUT)}),
    *units("SPI", IN_POWER_DOWN, Needs(125 * NS), {"in power down": (*SPI_BUS, r.LPREQ)}),
]

I2C_BUS = (r.I2C_SCL, r.I2C_SDA)
I2C = [
    *units(
        "I2C",
        FLEXCOMMS,
        Needs(1 * US),
        {
            "bus": (*I2C_BUS, r.MARK),  # as controller and as target, SMBus alert, read request, timeouts
            "two buses": (*I2C_BUS, r.I2C_SCLS, r.I2C_SDAS),
            "four wires": (r.I2C_SCL_IN, r.I2C_SDA_IN, r.I2C_SCL_OUT, r.I2C_SDA_OUT),
            "host request": (*I2C_BUS, r.I2C_HREQ),
            "trigger": (r.TRIGGER_SERIAL, *I2C_BUS),
            "stop by debugger": (*I2C_BUS, *DEBUGGER),
            "UART beside it": (*I2C_BUS, r.BOTH_TX, r.BOTH_RX, r.BOTH_CTS, r.BOTH_RTS, r.BOTH_HREQ),
        },
    ),
    # Alone, and with the UART beside it, whose triggers replace two of its own (RM 66.2.2.6)
    *units("I2C", TRIGGERS_ROUTED, Needs(1 * US), {"trigger output": (*I2C_BUS, r.BOTH_TX, r.BOTH_RX, r.TRIGGER_OUT)}),
    *units("I2C", IN_POWER_DOWN, Needs(1 * US), {"in power down": (*I2C_BUS, r.LPREQ)}),
]
I3C = [
    *units(
        "I3C",
        ("I3C0", "I3C1"),
        Needs(40 * NS),
        {"bus": (r.I3C_SCL, r.I3C_SDA, r.MARK), "pull-up control": (r.I3C_SCL, r.I3C_SDA, r.I3C_PUR)},
    ),
    *units("I3C", ("I3C0", "I3C1"), Needs(1 * US), {"stop by debugger": (r.I3C_SCL, r.I3C_SDA, *DEBUGGER)}),
    *units("I3C", ("I3C0",), Needs(1 * US), {"in power down": (r.I3C_SCL, r.I3C_SDA, r.LPREQ)}),
    *units("I3C", ("I3C1",), Needs(1 * US), {"in deep sleep": (r.I3C_SCL, r.I3C_SDA, r.LPREQ)}),
]

CAN = units(
    "CAN",
    ("CAN0", "CAN1"),
    Needs(125 * NS),
    {
        "node": (r.CAN_TX, r.CAN_RX, r.MARK),
        "during sleep": (r.CAN_TX, r.CAN_RX, r.LPREQ),
        "stop by debugger": (r.CAN_TX, r.CAN_RX, *DEBUGGER),
    },
)

CARD_LINES = (r.SIM_CLK, r.SIM_RST, r.SIM_VCCEN, r.SIM_IO, r.SIM_PD, r.CLOCK_32K)
SMARTCARD = units(
    "smart card",
    ("SIM0", "SIM1"),
    Needs(0.5 * US),
    {"card": (*CARD_LINES, r.MARK), "during sleep": (*CARD_LINES, r.LPREQ)},
)

SAI_TX, SAI_RX = (r.SAI_TX_BCLK, r.SAI_TX_FS), (r.SAI_RX_BCLK, r.SAI_RX_FS)
AUDIO = [
    *units(
        "SAI",
        ("SAI0", "SAI1"),
        Needs(125 * NS),
        {
            "send": (*SAI_TX, r.SAI_TXD0, r.SAI_TXD1, r.MARK),
            "receive": (*SAI_RX, r.SAI_RXD0, r.SAI_RXD1, r.MARK),
            "both, on one clock": (*SAI_TX, r.SAI_TXD0, r.SAI_RXD0, r.MARK),
            "both, on two clocks": (*SAI_TX, r.SAI_TXD0, *SAI_RX, r.SAI_RXD0),
            "clocks": (r.SAI_MCLK, *SAI_TX, r.MARK),
            "during sleep": (r.SAI_MCLK, *SAI_TX, r.SAI_TXD0, r.SAI_RXD0, r.LPREQ),
            "stop by debugger": (*SAI_TX, r.SAI_TXD0, *DEBUGGER),
        },
    ),
    *units(
        "SAI",
        ANY,
        Needs(125 * NS),
        {
            "one on the other's clocks": (*r.SAI0_CLOCKS, r.SAI0_TXD, r.SAI1_TXD, r.SAI1_RXD),
            "one on the other's receive clocks": (*r.SAI0_RX_CLOCKS, r.SAI0_RXD, r.SAI1_TXD, r.SAI1_RXD),
            "one on the other's master clock": (r.SAI0_MCLK, r.SAI1_MCLK, *r.SAI1_CLOCKS),
            "master clock to a timer": (r.AUDIOCLK, r.CT0_MAT),
            "master clock to the state timer": (r.AUDIOCLK, r.SCT_OUT[0]),
            "bit clock to a timer": (r.SAI0_CLOCKS[0], r.CT0_MAT),
        },
    ),
    *units(
        "microphones",
        ("PDM0",),
        Needs(125 * NS),
        {
            "two pairs": (r.PDM_CLK, r.PDM_DATA0, r.PDM_DATA1, r.MARK),
            "on the audio clock": (r.AUDIOCLK, r.PDM_CLK, r.MARK),
            "during sleep": (r.PDM_CLK, r.PDM_DATA0, r.LPREQ),
            "stop by debugger": (r.PDM_CLK, r.PDM_DATA0, *DEBUGGER),
        },
    ),
]

# DAC2 is another module, with 14 bits (RM 43)
ADCS, DACS, OPAMPS = ("ADC0", "ADC1"), (("DAC0", "DAC1"), ("DAC2",)), ("OPAMP0", "OPAMP1", "OPAMP2")
ANALOG = [
    *units(
        "ADC",
        ADCS,
        LEVELS,
        {
            "input": (r.ADC_IN,),
            "differential": r.ADC_PAIR,
            "two channels": (r.ADC_IN, r.ADC_IN),
            "outer reference": (r.VREF_IN, r.ADC_IN),
        },
    ),
    *units(
        "ADC",
        ADCS,
        Needs(167 * NS),
        {
            "trigger": (r.PIN_INT, r.ADC_IN, r.MARK),
            "trigger output": (r.PIN_INT, r.TRIGGER_OUT),
            "trigger by ports 2 and 3": (r.PIN_EVENT, r.ADC_IN, r.MARK),
            "two triggers": (r.PIN_INT, r.PIN_INT, r.ADC_IN, r.TRIGGER_OUT),
            "sampling time": (r.CLOCK_FAST, r.ADC_IN, r.PIN_INT, r.MARK),
            "during sleep": (r.PIN_INT, r.ADC_IN, r.LPREQ),
        },
    ),
    *units("ADC", ADCS, LEVELS, {"low voltage": (r.ADC_IN,)}, Supply.VDD_LOWER),
    *units(
        "reference voltage",
        ANY,
        Needs(voltage=0.1),
        {"modes": (r.VREF_OUT,), "during sleep": (r.VREF_OUT, r.LPREQ, r.WAKEUP)},
    ),
    *(
        unit
        for name, dacs in zip(("DAC", "DAC of 14 bits"), DACS, strict=True)
        for unit in (
            *units(
                name,
                dacs,
                Needs(30 * US, voltage=0.1),
                {"output": (r.DAC_OUT, r.MARK), "during sleep": (r.DAC_OUT, r.LPREQ, r.WAKEUP)},
            ),
            *units(name, dacs, Needs(1 * US, voltage=0.1), {"trigger": (r.PIN_INT, r.DAC_OUT)}),
        )
    ),
    # The one of 14 bits has no choice of its reference
    *units("DAC", DACS[0], Needs(30 * US, voltage=0.1), {"outer reference": (r.VREF_IN, r.DAC_OUT)}),
    *(
        unit
        for name, out in r.CMP_OUT.items()
        for unit in units(
            name,
            (name,),
            Needs(100 * NS),
            {
                "output": (r.CMP_IN, out, r.MARK),
                "two inputs": (r.CMP_IN, r.CMP_IN, out),  # and the round robin
                "outer reference": (r.VREF_IN, r.CMP_IN, out),
                "analog supply": (r.CMP_INP_ANALOG, r.CMP_INN_ANALOG, out),
                "window": (r.CMP_IN, r.PIN_INT, out),
            },
        )
    ),
    # They differ in what runs and wakes the chip during sleep (RM Table 335)
    *(
        unit
        for name, out in r.CMP_OUT.items()
        for unit in units(
            name,
            (name,),
            Needs(1 * US),
            {
                "output during sleep": (r.CMP_IN, out, r.LPREQ),
                "round robin during sleep": (r.CMP_IN, r.CMP_IN, r.LPREQ, r.MARK),  # and its DMA request
                "on 32 kHz": (r.CLOCK_32K, r.CMP_IN, out, r.MARK),  # the filter's and the round robin's clock
                "window by the PWM": (r.PWM_BOTH[0], r.CMP_IN, out),
            },
        )
    ),
    *units(
        "comparator",
        tuple(r.CMP_OUT),
        Needs(1 * US),
        {
            "round robin": (r.CMP_IN, r.CMP_IN, r.CMP_IN, r.MARK),
            "to a timer": (r.CMP_IN, r.CT0_MAT, r.MARK),  # a timer's capture and trigger, the low-power timer's count
            "to FlexIO": (r.CMP_IN, r.FLEXIO_ANY, r.MARK),
        },
    ),
    *units("comparator", ("CMP0",), Needs(1 * US), {"four inputs": (*(r.CMP_IN,) * 4, r.MARK)}),
    *units(
        "amplifier",
        OPAMPS,
        Needs(voltage=0.1),
        {
            "gain": (r.OPAMP_INP0, r.OPAMP_INP1, r.OPAMP_OUT),
            "both inputs": (r.OPAMP_INP0, r.OPAMP_INP1, r.OPAMP_INN, r.OPAMP_OUT),
            "on the reference voltage": (r.OPAMP_INN, r.OPAMP_OUT, r.VREF_OUT),
            "during sleep": (r.OPAMP_INP0, r.OPAMP_OUT, r.LPREQ),
            "input switched by a trigger": (r.TRIGGER, r.OPAMP_INP0, r.OPAMP_INP1, r.OPAMP_OUT),
        },
    ),
    *units(
        "SINC filter",
        ANY,
        Needs(125 * NS),
        {
            "own clock": (r.SINC_CLOCK_OUT, *r.SINC_BITS, r.MARK),
            "clock outputs": (*r.SINC_CLOCKS_OUT, r.MARK),
            "starts the ADC": (r.SINC_CLOCKS[0], r.SINC_BITS[0], r.ADC_IN_ANY, r.MARK),
            "outer clock": (r.SINC_CLOCKS[0], r.SINC_BITS[0], r.MARK),
            "five outer clocks": (*r.SINC_CLOCKS, *r.SINC_BITS),
            "trigger": (r.PIN_INT, r.SINC_CLOCK_OUT, r.SINC_BITS[0]),
            "during sleep": (r.SINC_CLOCK_OUT, r.SINC_BITS[0], r.LPREQ),
        },
    ),
]

CTIMERS, PWMS = tuple(f"CT{i}" for i in range(5)), ("PWM0", "PWM1")
MATCHES = (r.CT_MAT0, r.CT_MAT1, r.CT_MAT2, r.CT_MAT3)
TIMERS = [
    *units(
        "timer",
        CTIMERS,
        Needs(1 * US),
        {
            "matches": (*MATCHES, r.MARK),
            "capture": (*(r.CT_IN,) * 4, r.MARK),
            "count": (r.CT_IN, r.CT_IN, r.CT_MAT0),
            "trigger": (r.CT_IN, r.CT_MAT0, r.MARK),
            "stop by debugger": (r.CT_MAT0, r.SWDIO, r.SWCLK),
        },
    ),
    *units("timer", ("CT0",), Needs(1 * US), {"in power down": (r.CT_IN_POWER_DOWN, r.CT_MAT0, r.LPREQ)}),
    *units("timer", ANY, Needs(1 * US), {"two started together": (r.CT0_MAT, r.CT1_MAT, r.MARK)}),
    *units(
        "state timer",
        ANY,
        Needs(1 * US),
        {
            "inputs": (*r.SCT_IN[:7], r.SCT_OUT[0]),  # its input 7 is its clock (RM 26.5.1.2)
            "input pin 7": (r.SCT_IN[7], r.SCT_OUT[0]),
            "outputs": (*r.SCT_OUT[:8], r.MARK),
            "upper outputs": (*r.SCT_OUT[8:], r.MARK),
            "pattern match": (*(r.PIN_INT,) * 4, r.SCT_OUT[0]),
            "stop by debugger": (r.SCT_OUT[0], *DEBUGGER),
            "clock by input": (r.SCT_IN[0], r.SCT_IN[1], r.SCT_OUT[0], r.SCT_OUT[1]),
        },
    ),
    *units(
        "PWM",
        PWMS,
        Needs(1 * US),
        {
            "submodule": (r.PWM_A[0], r.PWM_B[0], r.PWM_X[0], r.MARK),
            "three phases": (*r.PWM_A[:3], *r.PWM_B[:3], r.MARK),
            "all submodules": (*r.PWM_A, *r.PWM_B, *r.PWM_X),
            "fault": (r.TRIGGER_MOTOR, r.PWM_A[0], r.PWM_B[0], r.MARK),
            "sync and force": (r.TRIGGER_MOTOR, r.TRIGGER_MOTOR, r.PWM_A[0], r.PWM_B[0]),
            "outer clock": (r.TRIGGER_CLOCK, r.PWM_A[0]),
            "capture": (r.PWM_X[0], r.PWM_A[1], r.PWM_B[1], r.MARK),
            "trigger output": (r.PWM_A[0], r.TRIGGER_OUT),
            "fault by comparator": (r.CMP_IN_ANY, r.PWM_A[0], r.PWM_B[0]),
            "fault by the ADC": (r.ADC_IN_ANY, r.PWM_A[0], r.PWM_B[0], r.MARK),
            "fault by the SINC filter": (r.SINC_CLOCKS[0], r.SINC_BITS[0], r.PWM_A[0], r.PWM_B[0], r.MARK),
            "starts the ADC": (r.PWM_A[0], r.ADC_IN_ANY, r.MARK),
            "starts the SINC filter": (r.PWM_A[0], r.SINC_CLOCK_OUT, r.SINC_BITS[0], r.MARK),
            "on 32 kHz": (r.CLOCK_32K, r.PWM_A[0]),
            "during sleep": (r.PWM_A[0], r.PWM_B[0], r.LPREQ, r.WAKEUP),
            "stop by debugger": (r.PWM_A[0], r.PWM_B[0], r.PWM_X[0], *DEBUGGER),
        },
    ),
    *units("PWM", ANY, Needs(1 * US), {"two in step": r.PWM_BOTH}),
    *units(
        "decoder",
        ANY,
        Needs(1 * US),
        {"phases, index, home": (*(r.TRIGGER_MOTOR,) * 4, r.TRIGGER_OUT), "trigger": (*(r.TRIGGER_MOTOR,) * 3, r.MARK)},
    ),
    *units(
        "tick timer",
        ANY,
        Needs(1 * US),
        {"captures": (*r.UTICK_CAP, r.MARK), "during sleep": (r.UTICK_CAP[0], r.LPREQ)},
    ),
    *units(
        "low-power timer",
        ("LPTMR0", "LPTMR1"),
        Needs(125 * NS),
        {
            "count pulses": (r.LPTMR_IN, r.MARK),
            "trigger output": (r.LPTMR_IN, r.TRIGGER_OUT),
            "stop by debugger": (r.LPTMR_IN, r.TRIGGER_OUT, *DEBUGGER),
            "during sleep": (r.LPTMR_IN_SLEEP, r.LPREQ),
        },
    ),
    *units(
        "low-power timer",
        ("LPTMR0", "LPTMR1"),
        Needs(1 * US),
        {"glitch filter": (r.LPTMR_IN, r.CLOCK_32K, r.MARK)},  # it counts its clock's edges (RM 59.3.4.3)
    ),
    *units("low-power timer", ANY, Needs(1 * US), {"on 32 kHz": (r.CLOCK_32K, r.TRIGGER_OUT, r.MARK)}),
    *units(
        "outer watchdog",
        ANY,
        Needs(1 * US),
        {
            "input and output": (r.EWM_IN, r.EWM_OUT, r.CLOCK_32K, r.MARK),
            "during sleep": (r.EWM_OUT, r.WAKEUP, r.LPREQ),
            "output at reset": (r.EWM_OUT, r.NRST),
            "during debug halt": (r.EWM_OUT, *DEBUGGER),  # it runs on (RM 60.3.1.2)
        },
    ),
]

LOGIC = [
    *units(
        "logic",
        ANY,
        Needs(125 * NS),
        {
            "inputs": (*r.PLU_IN, r.PLU_OUT[0]),
            "outputs": (r.PLU_IN[0], *r.PLU_OUT),
            "clocked": (r.PLU_CLK, r.PLU_IN[0], r.PLU_OUT[0], r.PLU_OUT[1]),
            "during sleep": (r.PLU_CLK, r.PLU_IN[0], r.PLU_OUT[0], r.LPREQ),
            "event generator": (*(r.TRIGGER,) * 4, r.TRIGGER_OUT),
        },
    ),
    *units(
        "FlexIO",
        ANY,
        Needs(125 * NS),
        {
            "pins": (r.FLEXIO_DATA, *(r.FLEXIO_ANY,) * 3, r.MARK),
            "8 bits": (*r.FLEXIO_BUS_8, *r.FLEXIO[8:11]),
            "16 bits": (*r.FLEXIO_BUS_16, r.FLEXIO[0], r.FLEXIO[1]),
            "32 bits": (*r.FLEXIO, r.MARK),
            "trigger": (r.TRIGGER, r.FLEXIO_ANY, r.MARK),
            "open drain": (r.FLEXIO_PULL_UP, r.FLEXIO_SDA, r.MARK),
            "during sleep": (r.FLEXIO_ANY, r.FLEXIO_ANY, r.LPREQ),
            "stop by debugger": (r.FLEXIO_ANY, r.FLEXIO_ANY, *DEBUGGER),
        },
    ),
]

TOUCH = units(
    "touch",
    ANY,
    Needs(0.5 * US),
    {
        "one electrode": (r.TSI_ANY, r.MARK),
        "two electrodes": (r.TSI_ANY, r.TSI_ANY, r.MARK),
        "electrode and shield": (r.TSI_ANY, r.TSI_SHIELD, r.MARK),
        "mutual": (r.TSI_TX, r.TSI_RX, r.MARK),
        "during sleep": (r.TSI_ANY, r.CLOCK_32K, r.LPREQ),
    },
)

FLASH, PORTS = (r.FLEXSPI_SCLK, r.FLEXSPI_SS0), ("FLEXSPI0_A", "FLEXSPI0_B")
MEMORY = [
    *units(
        "serial memory",
        PORTS,
        Needs(250 * NS),
        {
            "8 bits": (*FLASH, *r.FLEXSPI_DATA, r.FLEXSPI_DQS, r.MARK),
            "4 bits": (*FLASH, *r.FLEXSPI_DATA[:4], r.MARK),
            "1 bit": (*FLASH, *r.FLEXSPI_DATA[:2], r.MARK),
            "during sleep": (*FLASH, *r.FLEXSPI_DATA[:2], r.LPREQ),
            "two selects": (*FLASH, r.FLEXSPI_SS1, r.FLEXSPI_DATA[0]),
        },
    ),
    *units(
        "serial memory",
        ANY,
        Needs(250 * NS),
        {"both ports": r.FLEXSPI_BOTH, "both ports, data": r.FLEXSPI_BOTH_DATA, "inverted clock": r.FLEXSPI_INVERTED},
    ),
]

SD = (r.SD_CLK, r.SD_CMD)
CARD = [
    *units(
        "card",
        ("SDHC0",),
        Needs(125 * NS),
        {
            "command": (*SD, r.MARK),
            "data, 1 bit": (*SD, r.SD_D[0], r.MARK),
            "detect": (*SD, r.SD_D[3], r.LPREQ),
            "interrupt during sleep": (*SD, r.SD_D1_INTERRUPT, r.SD_D[3], r.LPREQ),
        },
    ),
    *units(
        "card",
        ("SDHC0",),
        Needs(250 * NS),
        {
            "data, 4 bits": (*SD, *r.SD_D[:4], r.MARK),
            "data, 8 bits": (*SD, *r.SD_D),
            "card interrupt": (*SD, r.SD_D[0], r.SD_D1_INTERRUPT, r.SD_D[2], r.SD_D[3]),
        },
    ),
    *units("card", ("SDHC0",), Needs(fast_edges=True), {"delay line": (*SD, r.SD_D[0])}),
]

MII_TX = (r.ENET_TX_CLK, r.ENET_TXEN, r.ENET_TXER, *r.ENET_TXD)
MII_RX = (r.ENET_RX_CLK, r.ENET_RXDV, r.ENET_RXER, *r.ENET_RXD)
RMII = (r.ENET_TXEN, *r.ENET_TXD[:2], r.ENET_RXDV, r.ENET_RXER, *r.ENET_RXD[:2])
ETHERNET = [
    *units(
        "Ethernet",
        ("ENET0",),
        Needs(250 * NS),
        {
            # The software reset waits for both clocks (RM 70.5.1.81)
            "send": (*MII_TX, r.ENET_RX_CLK, r.MARK),
            "receive": (*MII_RX, r.ENET_TX_CLK, r.MARK),
            "both, half duplex": (*MII_TX, *MII_RX, r.ENET_COL, r.ENET_CRS),
            "management": (r.ENET_MDC, r.ENET_MDIO, r.MARK),
            "time stamps": (*MII_RX, r.ENET_TX_CLK, r.TRIGGER_OUT),
            "time stamps, sending": (*MII_TX, r.ENET_RX_CLK, r.TRIGGER_OUT),  # and the time on the send clock
            "wake-up": (*MII_RX, r.ENET_TX_CLK, r.LPREQ),
        },
    ),
    *units(
        "Ethernet",
        ("ENET0",),
        Needs(21 * NS),
        {
            "RMII": (r.ENET_TX_CLK, *RMII, r.MARK),
            "RMII, clock from the chip": (r.CLOCK_FAST, r.ENET_TX_CLK_OUT, *RMII, r.MARK),
        },
    ),
]

USB = [
    # Two different controllers (RM 61, 64)
    *units(
        "USB0",
        ("PIN_USB0",),
        Needs(21 * NS),
        {
            "device": (r.CLOCK_FAST, r.USB_DP, r.USB_DM, r.USB0_VBUS, r.MARK),
            "host": (r.CLOCK_FAST, r.USB_DP_DEVICE, r.USB_DM_DEVICE, r.MARK),
            "during sleep": (r.CLOCK_FAST, r.USB_DP_DEVICE, r.USB_DM, r.LPREQ),
            "start of frame to a timer": (r.CLOCK_FAST, r.USB_DP_DEVICE, r.USB_DM, r.CT_MAT_ANY),
            "oscillator trimmed by the host": (r.USB_DP, r.USB_DM, r.CLKOUT),
        },
    ),
    *units(
        "USB1",
        ("PIN_USB1",),
        Needs(21 * NS),
        {
            "device": (r.CLOCK_FAST, r.USB_DP, r.USB_DM, r.MARK),
            "host": (r.CLOCK_FAST, r.USB_DP_DEVICE, r.USB_DM_DEVICE, r.MARK),
            "start of frame to a timer": (r.CLOCK_FAST, r.USB_DP_DEVICE, r.USB_DM, r.CT_MAT_ANY),
        },
    ),
    *units(
        "USB1",
        ("PIN_USB1",),
        Needs(21 * NS),
        {
            "during sleep": (
                *(r.CLOCK_FAST, r.CLOCK_32K, r.USB_DP_DEVICE, r.USB_DM_DEVICE),
                *(r.USB1_VBUS, r.USB1_ID, r.USB1_OC, r.LPREQ),
            )
        },
        Supply.VBUS,
    ),
    *units("USB1", ANY, LEVELS, {"wake by VBUS": (r.CLOCK_FAST, r.USB1_VBUS, r.CLOCK_32K, r.LPREQ)}, Supply.VBUS),
    # Both have the same detection module, on other terms (RM 63)
    *units("USB0", ("PIN_USB0",), LEVELS, {"charger": (r.USB_DP_CHARGER, r.USB_DM)}),
    *units("USB1", ("PIN_USB1",), LEVELS, {"charger": (r.USB1_DM_CHARGER, r.USB_DP)}),
    *units("USB", ANY, LEVELS, {"supply seen by pins": (r.USB0_VBUS, r.USB1_VBUS_PIN)}),
    *units("USB", ANY, Needs(1 * US), {"host's supply": (r.CLOCK_FAST, r.USB1_PWR, r.USB1_OC, r.MARK)}),
    *units(
        "USB",
        ("PIN_USB1",),
        Needs(21 * NS),
        {"role change": (r.CLOCK_FAST, r.USB_DP_DEVICE, r.USB_DM, r.USB1_VBUS, r.USB1_ID, r.MARK)},
        Supply.VBUS,
    ),
]

UNITS = (
    *(*SUPPLY, *SLEEP, *CLOCKS, *TAMPER, *DEBUG, *PINS, *DMA, *UART, *SPI, *I2C, *I3C, *CAN, *SMARTCARD, *AUDIO),
    *(*ANALOG, *TIMERS, *LOGIC, *TOUCH, *MEMORY, *CARD, *ETHERNET, *USB),
)
