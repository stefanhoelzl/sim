# Spike: the address windows of Cortex-M class chips

Status: the survey the human asked for (2026-12-15) on [feature 8's](../page-table.md) page-size rule, run the same day
on 45 chips' SVD files; nothing in the simulator changed. Its scripts are in [window-survey/](window-survey/), and its
data stays outside the repository. Milestone: [connections](../README.md).

## Question
How large are the address windows of Cortex-M class chips, and where are their edges: which page size does each chip's
route need, how many 1 KB pages hold a window edge that is no multiple of 1 KB, and does the core model hold the system
control space (SCS) as a window of the chip's description?

## Short answer
- **A page size derived per chip is 1 KB on every chip that has a real decoded block below 1 KB**, once the private
  peripheral bus (PPB) is left out: STM32, Nordic, NXP Kinetis and i.MX RT, Microchip SAM3, SAM4, and SAME70, Renesas
  RA, Infineon XMC, and the rest. It is larger only on chips of 4 KB to 16 KB slots (TM4C, EFR32 Series 2, RP2040,
  RP2350, LPC43xx, PSoC 6), where it saves address space, not memory.
- **The pages a window edge splits are few:** at 1 KB, 0 to 27 per chip, the most on Renesas RA6M5 (27), Infineon
  XMC4700 (26), and RA4M1 (24); 2 on the STM32U585 as its SVD splits ADC12, 0 as the reference manual decodes it.
- **Their grain, the largest power of two dividing a page's edges, reaches 4 bytes** (Kinetis, i.MX RT, XMC4700,
  Spansion FM3, STM32F072's COMP); the RA parts' 2-byte edges are SVD register offsets, below the bus's access grain.
- **The SCS reaches no chip's table:** the core model holds no SCS window today, and backlog `A-nvic-scb-systick` puts
  the NVIC, the SCB, and SysTick on a PPB bus the core owns, over which the chip's description refuses a target.
- **Answer:** a fixed 1 KB page on every chip, with a sub-table for each page a window edge splits, its grain the
  page's own. The human took it ([page-table.md](../page-table.md#decisions)).

## Method
- **Data:** [cmsis-svd-data](https://github.com/cmsis-svd/cmsis-svd-data) at commit
  `c65f8551e57c770344d229dcaa0bf838fa29aff4`, a sparse clone of the 45 files that
  [files.txt](window-survey/files.txt) lists, one per family or part, parsed with defusedxml as untrusted data. Not in
  the repository: NXP LPC55S69 and GigaDevice's Arm parts (GD32VF103, a RISC-V part of the GD32F1 map, stands in;
  Artery AT32F403A is the same map); PSoC 6 only as Cypress psoc63.
- **A window** is a peripheral's base and the extent of its address blocks, from the least offset to the greatest end,
  `derivedFrom` inheriting the blocks, `dim` expanded, exact duplicates merged
  ([survey.py](window-survey/survey.py)).
- **Raw and decoded:** an SVD size is often the register span, not the decoded block. The decoded estimate reads a
  size of `0x...FF` as an end address, clamps an overlap with the next window, and rounds the end up to the start's
  alignment, at most 64 KB, where that doesn't cross the next window ([sweep.py](window-survey/sweep.py)).
- **No PPB:** windows from `0xE000_0000` to `0xE00F_FFFF` are left out ([The core's PPB](#the-cores-ppb)).
- **A fine page** is a page that holds a window edge that is no multiple of the page; each needs one sub-table. Its
  grain is the largest power of two dividing the edges inside it ([grains.py](window-survey/grains.py)). SVD files
  hold no memories; flash and SRAM edges are multiples of 1 KB on every chip here, so they change no row.

## Numbers
Key rows of the 45; [Commands](#commands) prints the whole table. The natural page is the largest power of two that
divides every window's start and end; fine pages and the finest grain are of the decoded windows at a 1 KB page.
Every column leaves the PPB out.

| Family | Chip | Windows | Natural page, raw | Natural page, decoded | Fine pages at 1 KB / 4 KB | Finest grain |
|---|---|---:|---:|---:|---:|---:|
| STM32 F0 | STM32F030 | 31 | 1 KB | 1 KB | 0 / 12 | none |
| STM32 F4 | STM32F407 | 91 | 1 byte | 256 bytes | 8 / 25 | 256 bytes |
| STM32 L4 | STM32L4x6 | 85 | 1 byte | 16 bytes | 4 / 23 | 16 bytes |
| STM32 U5 | STM32U585 | 202 | 4 bytes | 256 bytes | 2 / 76 | 256 bytes |
| Nordic | nRF5340 app | 97 | 256 bytes | 256 bytes | 2 / 2 | 256 bytes |
| RPi | RP2040 | 35 | 32 bytes | 16 KB | 0 / 0 | none |
| NXP i.MX RT | MIMXRT1062 | 113 | 2 bytes | 4 bytes | 2 / 2 | 4 bytes |
| NXP Kinetis | MK64F12 | 73 | 1 byte | 4 bytes | 4 / 4 | 4 bytes |
| Microchip SAMD | ATSAMD21G18A | 34 | 8 bytes | 1 KB | 0 / 8 | none |
| Microchip SAM3 | ATSAM3X8E | 38 | 8 bytes | 16 bytes | 5 / 2 | 16 bytes |
| TI Tiva | TM4C123GH6PM | 58 | 4 KB | 4 KB | 0 / 0 | none |
| SiLabs S2 | EFR32MG24 | 129 | 4 KB | 16 KB | 0 / 0 | none |
| Renesas RA6 | R7FA6M5BH | 97 | 1 byte | 2 bytes | 27 / 20 | 2 bytes |
| Infineon XMC4 | XMC4700 | 140 | 1 byte | 4 bytes | 26 / 19 | 4 bytes |
| Spansion FM3 | MB9BF56xx | 83 | 1 byte | 4 bytes | 15 / 9 | 4 bytes |

With the PPB's windows counted, the raw natural page is 1 byte on 24 of the 45 chips, STM32U585 and STM32F030
among them. At 4 KB the STM32 parts need 12 to 76 sub-tables, SAMD21 and SAME54 8 to 11, MSP432 7, and EFM32
Series 1 8 to 14: those families are 1 KB-granular.

## Real blocks below 1 KB, and register spans
- **STM32:** on the U5 none: ADC12's common registers at `0x4202_8300` lie in the reference manual's one block
  `0x4202_8000` to `0x4202_83FF`. F0, F1, F4, and H7's small windows are register spans or SVD offsets (F1's BKP at
  `0x4000_6C04`, H7's SDMMC `0x3FD` and ETH `0xBDF`). Real: on L4, L4+, and G0, SYSCFG `0x4001_0000` (`0x30`), VREFBUF
  `0x4001_0030` (`0x1D0`), and COMP `0x4001_0200` (`0x200`) share one 1 KB page as separate ranges.
- **Nordic:** GPIO P0 and P1, two instances in one 4 KB peripheral page: nRF52840 P0 `0x5000_0000`, P1
  `0x5000_0300`; nRF5340 and nRF9160 P0 `0x4084_2500` and P1 `0x4084_2800`, `0x300` each. Every other window is 4 KB.
- **NXP Kinetis and i.MX RT:** 4 KB slots on Kinetis, 16 KB on the i.MX RT's AIPS; most SVD sizes are register spans
  (a UART's `0x17`). Real: CMP0 to CMP2 8 bytes apart in one slot, the fast GPIO ports `0x40` apart, i.MX USB1 and
  USB2 `0x200` apart, the ANADIG group at `0x400D_8000`.
- **Microchip SAM3X, SAM4S, SAME70:** the system controller, RSTC, SUPC, RTT, WDT, RTC, and GPBR, 16 bytes apart at
  `0x400E_1A00` on SAM3X (`0x400E_1400` on SAM4S, `0x400E_1800` on SAME70); PMC, EFC, and the PIOs at 512-byte steps.
  SAMD21, SAME54, and SAML: 1 KB APB slots.
- **Renesas RA:** modules at `0x100` and `0x200` steps: IIC0 to IIC2 at `0x4009_F000` `0x100` apart, AGT0 to AGT5 at
  `0x400E_8000` `0x100` apart, RTC `0x4008_3000` and IWDT `0x4008_3200`, WDT `0x4008_3400` and CAC `0x4008_3600`,
  PORT0 to PORTB at `0x4008_0000` `0x20` apart, the DMAC channels `0x40` apart.
- **Infineon XMC:** SCU sub-blocks on 16-byte edges, CCU4 and CCU8 slices and the PORTn `0x100` apart, USIC channels
  `0x200`, GPDMA channels `0x58` apart. PSoC 6: 4 KB.
- **TI, SiLabs:** TM4C 4 KB; MSP432 1 KB slots, its smaller SVD sizes register spans. SiLabs Series 1 1 KB, Series 2
  4 KB.
- **Others:** Toshiba TX03 ports `0x100` apart; Spansion FM3 many edges of 4 to 16 bytes; Nuvoton NUC100 timer pairs
  `0x20` apart; Alif HWSEM 16 bytes apart. RP2040 and RP2350: 16 KB slots and up, their SVD sizes register spans.

### The worst shapes, page by page
The decoded windows of four chips' fine pages at 1 KB ([grains.py](window-survey/grains.py) with the chips named), the
shapes the route's sub-table tests take ([page-table.md](../page-table.md#tests-that-decide-done)):

| Chip | Page | Grain | Windows, base and size |
|---|---|---:|---|
| R7FA6M5BH | `0x4008_0000` | 32 bytes | PORT0 to PORTB `0x4008_0000` + `0x20` n, `0x20` each (raw `0xC` or `0x10`, grain 4 bytes) |
| R7FA6M5BH | `0x4008_3000`, `0x4008_3400` | 512 bytes | RTC `0x4008_3000`, IWDT `0x4008_3200`, WDT `0x4008_3400`, CAC `0x4008_3600`, `0x200` each |
| R7FA6M5BH | `0x400E_8000`, `0x400E_8400` | 256 bytes | AGT0 to AGT5 `0x400E_8000` + `0x100` n, `0x100` each |
| ATSAM3X8E | `0x400E_1800` | 16 bytes | RSTC `0x400E_1A00` `0x10`, SUPC `0x400E_1A10` `0x20`, RTT `0x400E_1A30` `0x10`, WDT `0x400E_1A50` `0x10`, RTC `0x400E_1A60` `0x30`, GPBR `0x400E_1A90` `0x20` |
| nRF5340 app | `0x4084_2400`, `0x4084_2800` | 256 bytes | P0_NS `0x4084_2500` `0x300`, P1_NS `0x4084_2800` `0x300` (raw; decoded, P1 reaches `0x4084_2C00` and only the first page is fine) |
| STM32L4x6 | `0x4001_0000` | 16 bytes | SYSCFG `0x4001_0000` `0x30`, VREFBUF `0x4001_0030` `0x1D0`, COMP `0x4001_0200` `0x200` |

## The core's PPB
The core model (`crates/sim-model-cortex-m/`) holds no SCS window. Backlog `A-nvic-scb-systick`
([soc-boot.md](../../../backlog/soc-boot.md#topic-core-exceptions)) puts the NVIC, the SCB, and SysTick on a PPB bus
that the core owns, and "the chip's description refuses a target over the PPB". The U585's inventory lists ITM, DWT,
and FPB (4 KB each), the SCS in eight windows (ICTR `0x10`, SysTick `0xF0`, NVIC `0xC00`, SCB `0x90`, MPU `0x40`,
SAU `0x20`, DCB `0x110`, STIR, FPU, and ID `0x100`), the non-secure alias at `0xE002_E000`, the TPIU at `0xE004_0000`,
and DBGMCU at `0xE004_4000`. Under the backlog's plan none of the SCS's windows reaches the chip's page table, so the
SCS is no example of the route's sub-tables.

## Answer
A fixed 1 KB page on every chip, with a sub-table for each page that more than one window shares or a window edge
splits, and a sub-table's grain the largest power of two dividing that page's edges, at least the access grain of
4 bytes. Why:
- With the PPB out, a page derived per chip, at least 1 KB, is 1 KB on every chip with a real block below 1 KB: the
  same table as the fixed page there.
- It is larger only on chips of 4 KB to 16 KB slots, where a top table of 2 MB or 512 KB of address space replaces
  8 MB. That is address space, not memory: the mapping is backed only where the build writes, which scales with the
  windows' extent (1 MB of flash is 2 KB of entries at 1 KB, 512 bytes at 4 KB). The lookup is the same shift and load.
- A rule that lets a few small windows keep a larger page needs a threshold that the data doesn't give: at 4 KB, nRF,
  i.MX RT, Kinetis, SAM3, SAM4, SAME70, LPC176x, and Alif need 2 to 4 sub-tables, but STM32, SAMD, SAME5x, MSP432, and
  EFM32 Series 1 need 7 to 76.
- The worst chip at a fixed 1 KB page has 27 sub-tables; at 256 two-byte entries each, at most 14 KB.

## Commands
From the tree's root; the clone, an untrusted download, goes to `target/window-survey/`, and the scripts take its path
as an argument:

```text
O=target/window-survey; S=specs/planned/connections/spikes/window-survey
git clone --filter=blob:none --no-checkout https://github.com/cmsis-svd/cmsis-svd-data $O/svd-data
git -C $O/svd-data sparse-checkout set --no-cone $(cut -d'|' -f3 $S/files.txt)
git -C $O/svd-data checkout c65f8551e57c770344d229dcaa0bf838fa29aff4
uv run --no-project --with defusedxml python -I $S/survey.py $O/svd-data $S/files.txt $O/survey.json
uv run --no-project python -I $S/sweep.py $O/survey.json $O/sweep.json
uv run --no-project python -I $S/table.py $O/survey.json $O/sweep.json > $O/table.md
uv run --no-project python -I $S/grains.py $O/survey.json
uv run --no-project python -I $S/grains.py $O/survey.json R7FA6M5BH,ATSAM3X8E,"nRF5340 app",STM32L4x6
```

`survey.json` holds every window of every chip; `table.md` is the full table of the 45, with the raw and decoded
natural pages, the windows with an edge below 1 KB, each chip's worst window, and the fine pages at 1 KB and 4 KB.
