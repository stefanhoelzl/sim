# STM32U585 peripheral inventory and v1 priority list

Phase 0 deliverable: every SVD peripheral instance, which corpus firmware
touches it (static analysis), and whether v1 models it, stubs it (default Stub), or ignores it.

- Data: `inventory.toml` (generated, machine-readable: windows, IRQs, priority, per-ELF evidence).
- Script: `legacy/tools/inventory/analyze.py` (rerun command in its docstring; it regenerates the
  `inventory.toml` and the GENERATED section of this file, through `legacy/crates/sim-board-stm32u585/spec/`, a
  symlink to `specs/hardware/stm32u585/`, the parent of this directory; the priority decisions live in its `PRIORITY_TABLE`).
- Sources: `SVD STM32U585 v2.1` (manifest id `stm32u585-svd-dfp-3.2.0`), RM0456 Rev 7 (`rm0456-r7`)
  §2.3.2 Table 6 "Memory map and peripheral register boundary addresses" (pp.144-149) for window
  sizes, §22.3 Table 186 "STM32U5 series vector table" (pp.913-917) for IRQ corrections; corpus
  manifests (`./x corpus --keys`): Zephyr v4.4.2, STM32CubeU5 v1.9.0, Embassy abf0a528, CMSIS_6 v6.4.0.
  stm32-data was not needed (the SVD carries the IRQ lines; DMA request mapping is not v1-relevant
  because no acceptance firmware uses DMA).

## Method

Per ELF, statically (nothing is executed):

| Kind | Evidence |
|---|---|
| `lit` | 32-bit literal-pool words in code (objdump `.word`, separated from code by `$d` mapping symbols) |
| `data` | aligned 32-bit words in allocated non-code sections (`.rodata`/`.data`: Zephyr device config structs, HAL tables) |
| `movw` | MOVW+MOVT pairs to the same register (LLVM/Embassy style) |
| `imm` | 32-bit MOV modified immediates (e.g. Zephyr `mov.w r3, #0xe000e000` for SysTick) |
| `dt` | Zephyr devicetree device names `<node>@<addr>` in strings (one per instantiated device) |
| `sym` | linked driver symbols naming a family: `HAL_*`/`LL_*`, Zephyr `*stm32*`, `embassy_stm32::<module>` and `peripherals::<INSTANCE>` generics |

A value counts if it falls in the instance's register window (non-secure `0x4xxx_xxxx` or secure
alias `0x5xxx_xxxx`; RM0456 Table 6 size, at least 1 KB). Unaligned values and a few
bit-mask/float-like window bases (e.g. `0x40000000` = TIM2 base = bit 30 = `2.0f`) are recorded as
`weak` and are not counted. Zephyr Kconfig driver selections are recorded per ELF in the TOML.

Acceptance firmware (specs/planned/scope.md): Zephyr `sample.basic.helloworld` + the 5 Cube examples.
Test corpus: the other 80 Zephyr arch/kernel tests, 18 Embassy tests, 4 CMSIS CoreValidation builds.

## v1 priority list

### MODEL (needed to boot / pass the acceptance firmware)

| Peripheral(s) | Model | Reason / evidence |
|---|---|---|
| RCC | RCC | All 6 acceptance ELFs (17-25 literals in each Cube ELF). Clock tree MSI (PLL mode) -> PLL1 160 MHz; Zephyr DT also turns on HSI48 and LSE; RCC_ClockConfig switches PLL1SRC MSI<->HSI in an ISR. HAL/LL/Zephyr poll RDY flags and SWS: ready/status bits must follow the enables. |
| PWR | PWR | All 6. Voltage scaling (VOS + VOSRDY poll) before raising SYSCLK, DBP for the LSE backup domain (Zephyr), UCPD dead-battery disable, supply config (Cube `HAL_PWREx_*`). |
| FLASH | FLASH (interface) | All 6. ACR.LATENCY written and read back in a loop (HAL_RCC_ClockConfig, `LL_SetFlashLatency`). Program/erase not needed. |
| ICache | ICACHE | All 6. `HAL_ICACHE_Enable` / Zephyr `cache_instr_enable`: enable + wait on BUSYF/BSYENDF. Caching is transparent; only the control/status behavior matters. |
| EXTI | EXTI | 5 of 6 (all but Templates_LL). GPIO_EXTI and RCC_ClockConfig: PC13 falling edge -> EXTI13 -> IRQ 24 (EXTICR port select, FTSR, FPR clear). Zephyr: exti + gpio-intc init. |
| GPIOA-GPIOI | one GPIO model, 9 instances | Zephyr instantiates all 9 ports (`gpio@4202xxxx` device names, `gpio_stm32_cfg_a..i`). Cube: PH6/PH7 LEDs (the pass/fail observable), PC13 button, PA8 MCO (AF0). USART pinctrl PA9/PA10, PD8/PD9. |
| USART1 | USART | Zephyr `zephyr,console` node (`serial@40013800`). `uart_stm32_init` programs BRR/CR1 and spins on ISR.TEACK and ISR.REACK (zephyr/drivers/serial/uart_stm32.c), so a zero-reading stub hangs boot. scope-v1: modeled, not connected. |
| USART3, UART4 | same USART model | Also DT-enabled in hello_world (`serial@40004800`, `serial@40004c00` = bt-hci UART) and initialized with the same TEACK/REACK spin. Same register map as USART1, so these are just more instances. |
| AES | AES | Cube CRYP_AES_GCM checks AES-128-GCM ciphertext, plaintext and tag; the pass LED needs a working AES (GCM init/header/payload/final phases, CCF). |

Core-model scope (not SoC peripherals; see crates/sim-cortex-m/spec/ref/system-registers.md):

| Block | Acceptance use |
|---|---|
| SCB (`0xE000ED00`) | All 6: VTOR, AIRCR priority grouping, CPACR (FPU enable in SystemInit), SHPR, fault status |
| NVIC (`0xE000E100`) | 5 of 6: ISER/IPR for EXTI13 (Cube) and Zephyr `arm_irq_enable`/priority setup |
| SysTick (`0xE000E010`) | Cube HAL tick, 1 ms (`HAL_InitTick`/`HAL_SYSTICK_Config`); Zephyr system timer (`CONFIG_CORTEX_M_SYSTICK=y`, reached via `mov.w #0xE000E000` + offset, so it shows as "SCS base") |
| FPU (CPACR in SCB; STIR/FPCCR block at `0xE000EF00`) | CPACR in all Cube ELFs (SystemInit). The `0xE000EF00` block only in the test corpus (1 Zephyr FP-sharing build, 4 CMSIS builds); 5 Zephyr builds set `CONFIG_FPU=y` |
| MPU | Test corpus only: CMSIS CoreValidation (3 builds). No Zephyr build sets `CONFIG_ARM_MPU=y` |
| DWT, ITM, FPB, TPIU, SAU | Not touched by any corpus ELF (SAU: TrustZone off) |
| DBGMCU (`0xE0044000`, ST block on the PPB) | STUB: one literal in hello_world, 98 test ELFs (Zephyr `soc_config.c`: DBGMCU clock, debug-in-low-power bits); reset values are enough |

No timer peripheral is needed for acceptance: both Zephyr (SysTick, not LPTIM1, although
`lptim1` is `okay` in the board DT as LP tick source) and Cube (SysTick) tick from the core.

### STUB (touched, default Stub is enough for v1)

From the acceptance firmware:

| Peripheral | Reason |
|---|---|
| USART2, UART5, LPUART1 | hello_world has their base addresses only in a literal pool of the instance-to-clock lookup (`uart_stm32` / LL); no DT node, no device, never accessed. |
| LPGPIO1 | Cube `HAL_GPIO_Init` compares the port with LPGPIO1; not accessed by the examples. |
| SAES | Symbol evidence only: Cube HAL CRYP also drives SAES; CRYP_AES_GCM uses AES. |
| DBGMCU | See core table. |

Touched only by the test corpus (default Stub in v1; these become MODEL candidates when the
corresponding test suite becomes a target): TIM5 (Embassy time driver, all 18 Embassy tests), CRS,
SYSCFG (all Embassy tests: RCC/HSI48 and EXTI setup), RNG, GPDMA1, LPDMA1, SPI1, SPI2 and SPI3
(symbol only), HASH, SAES, PKA, CORDIC, ADC1/ADC12/ADC4, RTC, OTG_FS, IWDG. Total STUB count and the
exact ELF lists are in the generated tables below. Note: the Embassy tests need these for their
own pass criteria, so "stub" here only means "not needed for v1 acceptance".

### UNTOUCHED

Every other instance (no address and no symbol evidence in any corpus ELF): see the `v1` column
below. They get the default Stub when mapped, like any unlisted peripheral.

## Caveats and uncertainties

- **Static evidence is not access.** A literal or data word in a window may be a comparison
  constant or a table entry, not a load/store. Known cases: USART2/UART5/LPUART1 (hello_world
  clock lookup), LPGPIO1 (HAL instance check), and Cube's GPIOA-GPIOE `data` hits (the HAL
  `LPGPIO_Map` port table in every Cube ELF; only GPIOA (MCO), GPIOC (button), GPIOH (LEDs) are
  really used by Cube). The priority list was decided by reading the drivers, not by counts.
- **False negatives.** Addresses formed arithmetically (base + index * stride, e.g. a GPIO port
  computed from a pin number, or `0xE000E000` + offset) count only for the base's window; register
  accesses through pointers loaded from RAM structs are found only through the struct's initializer.
  Embassy tests are RAM-linked and LLVM uses MOVW/MOVT; MOVW/MOVT pairs are matched per register
  within a function, without data-flow analysis.
- **False positives in the test corpus.** The alignment filter removes ASCII/test-data words
  (e.g. `0x46005353` in Zephyr kernel tests, CMSIS `0x40000001`). Remaining suspects: IWDG in
  `kernel.message_queue*` (one aligned data word `0x50003120`, secure alias, no driver), OTG_FS in
  three Embassy crypto tests (512 KB window catches big-number constants; no USB symbols). Treat
  single `data` hits without symbol evidence as noise.
- **Zephyr DT vs. Kconfig.** Many DT nodes are `okay` on this board (I2C2, SPI1, TIM4/PWM, ADC,
  OCTOSPI, RNG, ...), but hello_world only enables the GPIO, UART, EXTI, clock, reset and cache
  drivers, so the other nodes produce no code. The `kconfig_drivers` lists in the TOML record this.
- **Cube is `-O0`.** HAL code is linked per used module only, so symbol evidence is precise for
  Cube; Zephyr uses `-Os` with LTO in some scenarios, which can merge or inline driver symbols.
- **SVD quirks** (fixed in the script, against RM0456 Table 186): IWDG IRQ 27 missing; FDCAN1 lists
  TIM17 (71); EXTI carries FPU (95), LSECSS (125, reserved on U575/585 rev X) and GPU2D (132/133, not
  on U585). Window sizes from RM0456 Table 6 differ from SVD address blocks for PKA (8 KB vs 0xC),
  OTG_FS (512 KB), ADC1/ADC12 (split of one 1 KB window); BKPSRAM (`0x40036400`, 2 KB) is in the RM but
  not in the SVD. The SVD has no core peripherals except DCB/DBGMCU; core blocks come from DDI0553.
- **Secure aliases.** TrustZone is off; secure-alias hits (`(S)` in the per-ELF table) come from HAL
  instance checks (e.g. `IS_AES_ALL_INSTANCE` compares with `AES_NS` and `AES_S`), not from secure accesses.
- **CMSIS CoreValidation** is built for the generic ARMCM33 memory map (corpus/README.md); its SoC
  window hits are coincidental constants. Only its core-block evidence is meaningful.

## Generated tables

<!-- BEGIN GENERATED (legacy/tools/inventory/analyze.py) -->
Acceptance ELFs (6): `zephyr/sample.basic.helloworld`, `stm32cubeu5/GPIO_IOToggle`, `stm32cubeu5/GPIO_EXTI`, `stm32cubeu5/RCC_ClockConfig`, `stm32cubeu5/Templates_LL`, `stm32cubeu5/CRYP_AES_GCM`.
Test corpus ELFs: 102 (cmsis6 4, embassy 18, zephyr 80).

#### Per-ELF address evidence, acceptance firmware

Counts `lit/data/movw/imm/dt` per touched window; `sym` = linked driver symbols naming the family.

| ELF | Windows touched (lit/data/movw/imm/dt) | Driver symbol families (count) |
|---|---|---|
| `zephyr/sample.basic.helloworld` | EXTI 6/0/0/0/1; FLASH 1/0/0/0/0; GPIOA 0/1/0/0/1; GPIOB 0/1/0/0/1; GPIOC 0/1/0/0/1; GPIOD 0/1/0/0/1; GPIOE 0/1/0/0/1; GPIOF 0/1/0/0/1; GPIOG 0/1/0/0/1; GPIOH 0/1/0/0/1; GPIOI 0/1/0/0/1; ICache 1/0/0/0/0; LPUART1 2/0/0/0/0; PWR 6/0/0/0/0; RCC 3/1/0/0/1; UART4 2/1/0/0/1; UART5 2/0/0/0/0; USART1 2/1/0/0/1; USART2 2/0/0/0/0; USART3 2/1/0/0/1; DBGMCU 1/0/0/0/0; SCS base/ICTR/ACTLR 0/0/0/6/0; SCS.NVIC 2/0/0/0/0; SCS.SCB 15/0/0/0/0 | @tick 4, EXTI 6, GPIO 37, ICache 1, LPUART 16, RCC 13, UART 16, USART 16 |
| `stm32cubeu5/GPIO_IOToggle` | EXTI 1/0/0/0/0; FLASH 4/0/0/0/0; GPIOA 0/3/0/0/0; GPIOB 0/5/0/0/0; GPIOC 0/3/0/0/0; GPIOD 0/2/0/0/0; GPIOE 0/3/0/0/0; GPIOH 1/0/0/0/0; ICache 2/0/0/0/0; LPGPIO1 1/0/0/0/0; PWR 7/0/0/0/0; RCC 17/0/0/0/0; SCS.NVIC 1/0/0/0/0; SCS.SCB 4/0/0/0/0; SCS.SysTick 4/0/0/0/0 | GPIO 2, ICache 2, PWR 4, RCC 4 |
| `stm32cubeu5/GPIO_EXTI` | EXTI 2/0/0/0/0; FLASH 4/0/0/0/0; GPIOA 0/3/0/0/0; GPIOB 0/5/0/0/0; GPIOC 1/3/0/0/0; GPIOD 0/2/0/0/0; GPIOE 0/3/0/0/0; GPIOH 0/2/0/0/0; ICache 2/0/0/0/0; LPGPIO1 1/0/0/0/0; PWR 7/0/0/0/0; RCC 18/0/0/0/0; SCS.NVIC 2/0/0/0/0; SCS.SCB 4/0/0/0/0; SCS.SysTick 4/0/0/0/0 | EXTI 3, GPIO 6, ICache 2, PWR 4, RCC 4 |
| `stm32cubeu5/RCC_ClockConfig` | EXTI 2/0/0/0/0; FLASH 4/0/0/0/0; GPIOA 2/3/0/0/0; GPIOB 0/5/0/0/0; GPIOC 0/4/0/0/0; GPIOD 0/2/0/0/0; GPIOE 0/3/0/0/0; GPIOH 0/2/0/0/0; ICache 2/0/0/0/0; LPGPIO1 1/0/0/0/0; PWR 7/0/0/0/0; RCC 21/0/0/0/0; SCS.NVIC 2/0/0/0/0; SCS.SCB 4/0/0/0/0; SCS.SysTick 4/0/0/0/0 | EXTI 5, GPIO 6, ICache 2, PWR 4, RCC 5 |
| `stm32cubeu5/Templates_LL` | FLASH 1/0/0/0/0; ICache 2/0/0/0/0; PWR 6/0/0/0/0; RCC 25/0/0/0/0; SCS.SCB 1/0/0/0/0; SCS.SysTick 1/0/0/0/0 | FLASH 1, ICache 2, PWR 6, RCC 23 |
| `stm32cubeu5/CRYP_AES_GCM` | AES 8/0/0/0/0 (S); EXTI 1/0/0/0/0; FLASH 4/0/0/0/0; GPIOA 0/3/0/0/0; GPIOB 0/5/0/0/0; GPIOC 0/3/0/0/0; GPIOD 0/2/0/0/0; GPIOE 0/3/0/0/0; GPIOH 0/2/0/0/0; ICache 2/0/0/0/0; LPGPIO1 1/0/0/0/0; PWR 7/0/0/0/0; RCC 18/0/0/0/0; SCS.NVIC 1/0/0/0/0; SCS.SCB 4/0/0/0/0; SCS.SysTick 4/0/0/0/0 | AES 5, GPIO 2, ICache 2, PWR 4, RCC 4, SAES 5 |

#### All SVD peripheral instances

`Acc` = acceptance ELFs with address evidence (of 6), `+s` = further acceptance ELFs with symbol evidence only; `Test` = test-corpus ELFs with address evidence (of 102), `+s` likewise. IRQ numbers include the secure-alias lines; size is the RM0456 Table 6 window.

| Peripheral | Base | Size | IRQs | Acc | Test | v1 |
|---|---|---|---|---|---|---|
| TIM2 | 0x40000000 | 0x400 | 45 | 0 | 0 | UNTOUCHED |
| TIM3 | 0x40000400 | 0x400 | 46 | 0 | 0 | UNTOUCHED |
| TIM4 | 0x40000800 | 0x400 | 47 | 0 | 0 | UNTOUCHED |
| TIM5 | 0x40000C00 | 0x400 | 48 | 0 | 18 | STUB |
| TIM6 | 0x40001000 | 0x400 | 49 | 0 | 0 | UNTOUCHED |
| TIM7 | 0x40001400 | 0x400 | 50 | 0 | 0 | UNTOUCHED |
| WWDG | 0x40002C00 | 0x400 | 0 | 0 | 0 | UNTOUCHED |
| IWDG | 0x40003000 | 0x400 | 27 | 0 | 2 | STUB |
| SPI2 | 0x40003800 | 0x400 | 60 | 0 | 0 +2s | STUB |
| USART2 | 0x40004400 | 0x400 | 62 | 1 | 80 +5s | STUB |
| USART3 | 0x40004800 | 0x400 | 63 | 1 | 85 | MODEL |
| UART4 | 0x40004C00 | 0x400 | 64 | 1 | 80 +5s | MODEL |
| UART5 | 0x40005000 | 0x400 | 65 | 1 | 80 +5s | STUB |
| I2C1 | 0x40005400 | 0x400 | 55,56 | 0 | 0 | UNTOUCHED |
| I2C2 | 0x40005800 | 0x400 | 57,58 | 0 | 0 | UNTOUCHED |
| CRS | 0x40006000 | 0x400 | 74 | 0 | 18 | STUB |
| I2C4 | 0x40008400 | 0x400 | 100,101 | 0 | 0 | UNTOUCHED |
| LPTIM2 | 0x40009400 | 0x400 | 68 | 0 | 0 | UNTOUCHED |
| FDCAN1 | 0x4000A400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| FDCAN1_RAM | 0x4000AC00 | 0x400 | 39,40 | 0 | 0 | UNTOUCHED |
| UCPD1 | 0x4000DC00 | 0x400 | 106 | 0 | 0 | UNTOUCHED |
| TIM1 | 0x40012C00 | 0x400 | 41,42,43,44 | 0 | 0 | UNTOUCHED |
| SPI1 | 0x40013000 | 0x400 | 59 | 0 | 2 | STUB |
| TIM8 | 0x40013400 | 0x400 | 51,52,53,54 | 0 | 0 | UNTOUCHED |
| USART1 | 0x40013800 | 0x400 | 61 | 1 | 80 +5s | MODEL |
| TIM15 | 0x40014000 | 0x400 | 69 | 0 | 0 | UNTOUCHED |
| TIM16 | 0x40014400 | 0x400 | 70 | 0 | 0 | UNTOUCHED |
| TIM17 | 0x40014800 | 0x400 | 71 | 0 | 0 | UNTOUCHED |
| SAI1 | 0x40015400 | 0x400 | 90 | 0 | 0 | UNTOUCHED |
| SAI2 | 0x40015800 | 0x400 | 91 | 0 | 0 | UNTOUCHED |
| GPDMA1 | 0x40020000 | 0x1000 | 29,30,31,32,33,34,35,36,80,81,82,83,84,85,86,87 | 0 | 6 | STUB |
| CORDIC | 0x40021000 | 0x400 | 123 | 0 | 1 | STUB |
| FMAC | 0x40021400 | 0x400 | 124 | 0 | 0 | UNTOUCHED |
| FLASH | 0x40022000 | 0x400 | 6,7 | 6 | 98 | MODEL |
| CRC | 0x40023000 | 0x400 | - | 0 | 0 | UNTOUCHED |
| TSC | 0x40024000 | 0x400 | 92 | 0 | 0 | UNTOUCHED |
| MDF1 | 0x40025000 | 0x1000 | 102,103,104,105,121,122 | 0 | 0 | UNTOUCHED |
| RAMCFG | 0x40026000 | 0x1000 | 5 | 0 | 0 | UNTOUCHED |
| DMA2D | 0x4002B000 | 0xC00 | 118 | 0 | 0 | UNTOUCHED |
| ICache | 0x40030400 | 0x400 | 107 | 6 | 80 | MODEL |
| DCACHE | 0x40031400 | 0x400 | 111 | 0 | 0 | UNTOUCHED |
| GTZC1_TZSC | 0x40032400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| GTZC1_TZIC | 0x40032800 | 0x400 | - | 0 | 0 | UNTOUCHED |
| GTZC1_MPCBB1 | 0x40032C00 | 0x400 | 8 | 0 | 0 | UNTOUCHED |
| GTZC1_MPCBB2 | 0x40033000 | 0x400 | - | 0 | 0 | UNTOUCHED |
| GTZC1_MPCBB3 | 0x40033400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| BKPSRAM | 0x40036400 | 0x800 | - | 0 | 0 | UNTOUCHED |
| GPIOA | 0x42020000 | 0x400 | - | 5 | 86 | MODEL |
| GPIOB | 0x42020400 | 0x400 | - | 5 | 80 | MODEL |
| GPIOC | 0x42020800 | 0x400 | - | 5 | 80 | MODEL |
| GPIOD | 0x42020C00 | 0x400 | - | 5 | 84 | MODEL |
| GPIOE | 0x42021000 | 0x400 | - | 5 | 82 | MODEL |
| GPIOF | 0x42021400 | 0x400 | - | 1 | 80 | MODEL |
| GPIOG | 0x42021800 | 0x400 | - | 1 | 80 | MODEL |
| GPIOH | 0x42021C00 | 0x400 | - | 5 | 80 | MODEL |
| GPIOI | 0x42022000 | 0x400 | - | 1 | 80 | MODEL |
| ADC1 | 0x42028000 | 0x300 | 37 | 0 | 1 | STUB |
| ADC12 | 0x42028300 | 0x100 | - | 0 | 1 | STUB |
| DCMI | 0x4202C000 | 0x400 | 119 | 0 | 0 | UNTOUCHED |
| PSSI | 0x4202C400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| OTG_FS | 0x42040000 | 0x80000 | 73 | 0 | 3 | STUB |
| AES | 0x420C0000 | 0x400 | 93 | 1 | 0 | MODEL |
| HASH | 0x420C0400 | 0x400 | 96 | 0 | 2 | STUB |
| RNG | 0x420C0800 | 0x400 | 94 | 0 | 11 | STUB |
| SAES | 0x420C0C00 | 0x400 | 28 | 0 +1s | 2 | STUB |
| PKA | 0x420C2000 | 0x2000 | 97 | 0 | 3 | STUB |
| OCTOSPIM | 0x420C4000 | 0x400 | - | 0 | 0 | UNTOUCHED |
| OTFDEC1 | 0x420C5000 | 0x400 | 108 | 0 | 0 | UNTOUCHED |
| OTFDEC2 | 0x420C5400 | 0x400 | 109 | 0 | 0 | UNTOUCHED |
| SDMMC1 | 0x420C8000 | 0x400 | 78 | 0 | 0 | UNTOUCHED |
| DLYBSD1 | 0x420C8400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| DLYBSD2 | 0x420C8800 | 0x400 | - | 0 | 0 | UNTOUCHED |
| SDMMC2 | 0x420C8C00 | 0x400 | 79 | 0 | 0 | UNTOUCHED |
| DLYBOS1 | 0x420CF000 | 0x400 | - | 0 | 0 | UNTOUCHED |
| DLYBOS2 | 0x420CF400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| FMC | 0x420D0400 | 0x400 | 75 | 0 | 0 | UNTOUCHED |
| OCTOSPI1 | 0x420D1400 | 0x400 | 76 | 0 | 0 | UNTOUCHED |
| OCTOSPI2 | 0x420D2400 | 0x400 | 120 | 0 | 0 | UNTOUCHED |
| SYSCFG | 0x46000400 | 0x400 | - | 0 | 18 | STUB |
| SPI3 | 0x46002000 | 0x400 | 99 | 0 | 0 +2s | STUB |
| LPUART1 | 0x46002400 | 0x400 | 66 | 1 | 80 +5s | STUB |
| I2C3 | 0x46002800 | 0x400 | 88,89 | 0 | 0 | UNTOUCHED |
| LPTIM1 | 0x46004400 | 0x400 | 67 | 0 | 0 | UNTOUCHED |
| LPTIM3 | 0x46004800 | 0x400 | 98 | 0 | 0 | UNTOUCHED |
| LPTIM4 | 0x46004C00 | 0x400 | 110 | 0 | 0 | UNTOUCHED |
| OPAMP | 0x46005000 | 0x400 | - | 0 | 0 | UNTOUCHED |
| COMP | 0x46005400 | 0x400 | 72 | 0 | 0 | UNTOUCHED |
| VREFBUF | 0x46007400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| RTC | 0x46007800 | 0x400 | 2,3 | 0 | 1 | STUB |
| TAMP | 0x46007C00 | 0x400 | 4 | 0 | 0 | UNTOUCHED |
| LPGPIO1 | 0x46020000 | 0x400 | - | 4 | 0 | STUB |
| PWR | 0x46020800 | 0x400 | 77 | 6 | 98 | MODEL |
| RCC | 0x46020C00 | 0x400 | 9,10,125 | 6 | 98 | MODEL |
| ADC4 | 0x46021000 | 0x400 | 113 | 0 | 1 | STUB |
| DAC1 | 0x46021800 | 0x400 | 38 | 0 | 0 | UNTOUCHED |
| EXTI | 0x46022000 | 0x400 | 1,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26 | 5 | 80 | MODEL |
| GTZC2_TZSC | 0x46023000 | 0x400 | - | 0 | 0 | UNTOUCHED |
| GTZC2_TZIC | 0x46023400 | 0x400 | - | 0 | 0 | UNTOUCHED |
| GTZC2_MPCBB4 | 0x46023800 | 0x400 | - | 0 | 0 | UNTOUCHED |
| ADF1 | 0x46024000 | 0x1000 | 112 | 0 | 0 | UNTOUCHED |
| LPDMA1 | 0x46025000 | 0x1000 | 114,115,116,117 | 0 | 6 | STUB |

#### Core-private blocks (PPB)

| Block | Base | Size | Acc | Test |
|---|---|---|---|---|
| ITM | 0xE0000000 | 0x1000 | 0 | 0 |
| DWT | 0xE0001000 | 0x1000 | 0 | 0 |
| FPB | 0xE0002000 | 0x1000 | 0 | 0 |
| SCS base/ICTR/ACTLR | 0xE000E000 | 0x10 | 1 | 79 |
| SCS.SysTick | 0xE000E010 | 0xF0 | 5 | 3 |
| SCS.NVIC | 0xE000E100 | 0xC00 | 5 | 102 |
| SCS.SCB | 0xE000ED00 | 0x90 | 6 | 102 |
| SCS.MPU | 0xE000ED90 | 0x40 | 0 | 3 |
| SCS.SAU | 0xE000EDD0 | 0x20 | 0 | 0 |
| SCS.DCB | 0xE000EDF0 | 0x110 | 0 | 0 |
| SCS.STIR/FPU/ID | 0xE000EF00 | 0x100 | 0 | 5 |
| SCS_NS alias | 0xE002E000 | 0x1000 | 0 | 0 |
| TPIU | 0xE0040000 | 0x1000 | 0 | 0 |
| DBGMCU | 0xE0044000 | 0x1000 | 1 | 98 |
| ROM table | 0xE00FF000 | 0x1000 | 0 | 0 |

#### Test-corpus-only touches

| Peripheral | Test ELFs with address evidence |
|---|---|
| TIM5 | `embassy/adc`, `embassy/cordic`, `embassy/crypto_aes`, `embassy/crypto_ec`, `embassy/crypto_ecdh`, `embassy/crypto_ecdsa`, `embassy/crypto_hash`, `embassy/gpio`, `embassy/hash`, `embassy/rng`, `embassy/rtc`, `embassy/saes`, `embassy/spi`, `embassy/spi_dma`, `embassy/timer`, `embassy/usart`, `embassy/usart_dma`, `embassy/usart_rx_ringbuffered` |
| IWDG | `zephyr/kernel.message_queue`, `zephyr/kernel.message_queue.put_front` |
| CRS | `embassy/adc`, `embassy/cordic`, `embassy/crypto_aes`, `embassy/crypto_ec`, `embassy/crypto_ecdh`, `embassy/crypto_ecdsa`, `embassy/crypto_hash`, `embassy/gpio`, `embassy/hash`, `embassy/rng`, `embassy/rtc`, `embassy/saes`, `embassy/spi`, `embassy/spi_dma`, `embassy/timer`, `embassy/usart`, `embassy/usart_dma`, `embassy/usart_rx_ringbuffered` |
| SPI1 | `embassy/spi`, `embassy/spi_dma` |
| GPDMA1 | `embassy/adc`, `embassy/cordic`, `embassy/spi_dma`, `embassy/usart`, `embassy/usart_dma`, `embassy/usart_rx_ringbuffered` |
| CORDIC | `embassy/cordic` |
| ADC1 | `embassy/adc` |
| ADC12 | `embassy/adc` |
| OTG_FS | `embassy/crypto_ecdh`, `embassy/crypto_ecdsa`, `embassy/saes` |
| HASH | `embassy/crypto_hash`, `embassy/hash` |
| RNG | `embassy/cordic`, `embassy/crypto_aes`, `embassy/crypto_ec`, `embassy/crypto_ecdh`, `embassy/crypto_ecdsa`, `embassy/rng`, `embassy/saes`, `embassy/spi_dma`, `embassy/usart`, `embassy/usart_dma`, `embassy/usart_rx_ringbuffered` |
| SAES | `embassy/crypto_aes`, `embassy/saes` |
| PKA | `embassy/crypto_ec`, `embassy/crypto_ecdh`, `embassy/crypto_ecdsa` |
| SYSCFG | `embassy/adc`, `embassy/cordic`, `embassy/crypto_aes`, `embassy/crypto_ec`, `embassy/crypto_ecdh`, `embassy/crypto_ecdsa`, `embassy/crypto_hash`, `embassy/gpio`, `embassy/hash`, `embassy/rng`, `embassy/rtc`, `embassy/saes`, `embassy/spi`, `embassy/spi_dma`, `embassy/timer`, `embassy/usart`, `embassy/usart_dma`, `embassy/usart_rx_ringbuffered` |
| RTC | `embassy/rtc` |
| ADC4 | `embassy/adc` |
| LPDMA1 | `embassy/adc`, `embassy/cordic`, `embassy/spi_dma`, `embassy/usart`, `embassy/usart_dma`, `embassy/usart_rx_ringbuffered` |
<!-- END GENERATED -->
