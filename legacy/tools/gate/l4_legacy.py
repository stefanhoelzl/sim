"""The legacy part of tools/gate/l4.py: the L4 cases of the legacy boards (acceptance-boot S8, S10, S15), the corpus images
that ran on `u585-full` and on `armcm33` (the CMSIS CoreValidation images) in gate statement 3 (gate_legacy.py
`l4_run`), and the Cube examples left out with their reasons. The verdict code they run with stays in l4.py."""
import pathlib, sys

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "tools/gate"))  # the generic part
import l4  # noqa: E402
from l4 import Pins  # noqa: E402

FULL = "u585-full"  # the full STM32U585 machine: the board of every case but the CoreValidation ones
CMSIS = "armcm33"  # the generic ARMCM33 machine (ROM0 at 0, RAM0 at 0x20000000): CoreValidation is built for the Arm device


def Case(suite, name, budget, board=FULL, **rule):  # noqa: N802 (the cases read as l4.Case values)
    """An l4.Case on the board FULL unless it names its BOARD."""
    return l4.Case(suite, name, budget, board, **rule)


LEDS = 0xC0  # LED6 = PH6 (red), LED7 = PH7 (green): B-U585I-IOT02A, active low
LED_PINS = "gpioh.pin"  # the pin array of the LEDs' port

# Run cost (`--stats` cpu_cycles: deterministic, the idle time up to the budget counts; wall is indicative, ~0.07 s each):
# the hello_world images 7.6 M cycles, each ztest image 7.0 M cycles; all finish well within the budget; GPIO_IOToggle and
# RCC_ClockConfig 104 M cycles each, in one 650 ms run. The gate log lists them.
CASES = [Case("zephyr", "sample.basic.helloworld", "50ms"),
         # CONFIG_HW_STACK_PROTECTION=y (snippet hw-stack-protection, corpus ZEPHYR_VARIANTS): MSPLIM/PSPLIM armed in a plain boot.
         Case("zephyr", "sample.basic.helloworld.hw_stack_protection", "50ms"),
         # CONFIG_BUILTIN_STACK_GUARD=y; test_arm_interrupt provokes the stack-limit usage fault (STKOF) on purpose.
         Case("zephyr", "arch.arm.interrupt", "50ms"),
         # FP context sharing and lazy stacking (CONFIG_FPU_SHARING).
         Case("zephyr", "arch.arm.swap.common.fpu_sharing", "50ms"),
         Case("zephyr", "arch.arm.user.stack.float", "50ms"),
         # ~60 s of simulated time, ~30 s of wall time.
         Case("zephyr", "kernel.fpu_sharing.generic.arm", "70s"),
         # STM32CubeU5 HAL examples (Projects/B-U585I-IOT02A, corpus suite stm32cubeu5). They print nothing: the LED pins
         # are the indication. The 650 ms budget of a toggling example shows each toggling pin at least three times.
         # GPIO_IOToggle (main.c:121-132, corpus/overlays/cube/examples.toml:8-10): forever toggle PH7, HAL_Delay(100),
         # toggle PH6, HAL_Delay(100), so each pin every 2 x 101 ticks, the two 101 ticks apart; no set-up edge (the pins
         # become outputs at ODR 0, the level they idle at); HCLK 160 MHz (PLL from MSI).
         Case("stm32cubeu5", "GPIO_IOToggle", "650ms", pins=Pins(LED_PINS, LEDS, LEDS, period_ms=202, alternate_ms=101),
              min_mhz=150),
         # Templates_LL: the clock tree to 160 MHz (HAL-free LL code: voltage scaling, flash latency, PLL1), then an empty loop.
         Case("stm32cubeu5", "Templates_LL", "300ms", min_mhz=150),
         # RCC_ClockConfig (main.c:104-131, examples.toml:17-19): LED7 toggles every HAL_Delay(100), 101 ticks, from the
         # PLL-booted 160 MHz clock. Its set-up edges: BSP_LED_Init drives LED7 and LED6 off (high) before the loop, so LED6
         # shows a change and LED7's first change is no toggle. The USER button (EXTI13, host input of A-machine-2) would
         # switch the clock configuration, so the run covers the boot and the toggle loop.
         Case("stm32cubeu5", "RCC_ClockConfig", "650ms", pins=Pins(LED_PINS, LEDS, 0x80, period_ms=101), min_mhz=150),
         # CMSIS-6 CoreValidation, Cortex-M33 with FPU and DSP, TrustZone off, four optimization levels: the XML report.
         *[Case("cmsis6", f"CoreValidation-CM33-GCC-{opt}", "2s", board=CMSIS) for opt in ("none", "balanced", "size", "speed")]]

# The Cube examples of the corpus (corpus/overlays/cube/examples.toml) that do not run as cases yet, with the reason: the
# first divergence of each is a bus fault (HardFault) on a peripheral the board does not have (`u585-full` has RCC, PWR,
# FLASH, ICACHE, GPIOA..I, USART1/3, UART4, TIM2..4, GPDMA1 and the EXTI and DBGMCU stubs; the rest of the SoC is unmapped).
EXCLUDED = {
    "GPIO_EXTI": "boots to its empty loop since the EXTI stub (S11), but its indication is LED7 toggling per USER button press "
                 "(EXTI13): needs host input (A-machine-2), nothing to check without it",
    "CRYP_AES_GCM": "HAL_CRYP_Init faults on AES->CR (AES unmapped, plan S12-S14); pass = LED7 on",
}

