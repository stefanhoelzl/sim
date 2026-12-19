# The bench board: the bench peripherals not built, and their firmware

Status: planning. The behavior here is independent of any model API. Spikes are throwaway, so each spike builds these
peripherals in the form of the mechanism it measures; the firmware, the runner, and this behavior are what stays. The
patterns come from the benchmark list ([benchmarks.md](benchmarks.md)) and from the memory study
(`specs/planned/memory-access/study/report.md` at `53b89502d`).

The built part is in [`membench`'s bench peripherals](../architecture/bench-board.md#membenchs-bench-peripherals):
`BenchFlag`, `BenchCounter`, `BenchFifo` with `READY` and without its wires, and two `BenchPort`s, at their offsets from
the fixed base `0x4040_0000`, with no interrupt line, their clock the count of the accesses to them. This file holds the
rest of the board: the interrupt lines, wires, and clock of those peripherals, the peripherals not built, and the images
that use them. The [dma milestone](dma/README.md) takes `BenchDma` and the [`dma` image](#the-bench-firmware).

## The board
A Cortex-M33 core (the same core model as the STM32U585, with its NVIC, SysTick, MPU, and DWT), the bench machine's
memories, and the bench peripherals. A second SoC (RISC-V) gets the same board with its own core.

```text
 core (Cortex-M33: NVIC, SysTick, MPU, DWT)
   │ C path (code)                    │ S path (data)
   ▼                                  ▼
 BenchCache ──► flash               SRAM, peripherals, BenchExtMem window
   │            (BenchMemCtl wait states)
   └──────────► BenchExtMem (XIP)
                                    BenchDma ──► SRAM, peripherals (no cache, no MPU)
```

| Region | Base | Notes |
|---|---|---|
| flash | `0x0800_0000` | the bench machine's; wait states from `BenchMemCtl.FLASH_WS`, through `BenchCache` when it is on |
| SRAM | `0x2000_0000` | the bench machine's; wait states from `BenchMemCtl.SRAM_WS` |
| bench peripherals | `0x4040_0000` | 4 KB each, at the offsets of [the bench peripherals](#the-bench-peripherals) |
| external memory window | `0x9000_0000` | 16 MB, `BenchExtMem`, through `BenchCache` for fetches and reads when it is on |

Clocks: `BenchClock` drives the core clock (`CCLK`, 160 MHz at reset) and the peripheral clock (`PCLK`), in place of
the built peripherals' access count. Every bench peripheral's time runs on `PCLK` unless it says otherwise.

Masters: the core (C path through the cache, S path direct) and `BenchDma` (no cache, no MPU, as the facts say for DMA
on real chips).

The boxes: the core is the Cortex-M33 model; `BenchCache` the cache on the C path; flash and SRAM the bench machine's
memories; `BenchMemCtl` their wait states; `BenchExtMem` the external memory and its window; `BenchDma` the second
master.

## The bench peripherals
All registers are 32-bit, word access, little-endian. "W1C" clears the written ones; "RC" clears on read; "acts"
means the write starts behavior beyond storing. Offsets are from `0x4040_0000`.

### What the built peripherals add
- **`BenchFlag`** (+0x1000, patterns A, C, J): `CTRL` bit 0 `IE`; interrupt line `IE` AND `F`, a level.
- **`BenchCounter`** (+0x2000, pattern B): interrupt line `WRAP`, when `CTRL` bit 1 `IE` is set; `UP` and the counting
  on `PCLK`.
- **`BenchFifo`** (+0x3000, patterns D, J, H (ring), W (wire)): an 8-item FIFO. `CTRL` bit 0 `SRC`: the internal
  source produces one item of the counting sequence per `PERIOD` `PCLK` cycles; bit 1 `IE`; bit 2 `DMAEN`: a DMA
  request while not empty; bit 3 `WIRE`: items come from the input wire instead of the source. `STATUS` bit 1 `OVR`,
  W1C, set when an item arrives at a full FIFO; bits 11:8 the level. `TX` sends the item on the output wire one
  `PERIOD` later. Interrupt line: `IE` AND `NE`, a level. Output wire: the items sent through `TX`; input wire: what
  another `BenchFifo` sends.
- **`BenchPort`** (+0x4000, the second +0xD000, pattern E): the output pins are outputs of the model; a pin attachment
  can record them (the self-check counts edges).

### `BenchMarker` (+0x0000)
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `PHASE` | write, acts | ends the current phase and starts phase n (the runner records the execution thread's count at the write) |
| 0x04 | `CHECK` | write, acts | the phase's self-check value; the runner compares it with the expected value of the phase |
| 0x08 | `EXIT` | write, acts | ends the run with the written status |

The built benchmarks trigger and end with `BKPT` and report through `bench_out` instead
([benchmarks](../architecture/benchmarks.md#the-benchmark-firmware)); `BenchMarker` is the phases' mechanism of the
images below.

### `BenchDma` (+0x5000), patterns F, H
Two channels, each at 0x20 x n:
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write, acts | bit 0 `EN` starts the channel; bit 1 `IE`; bits 4-5 the request (0 software, 1 `BenchFifo` not-empty, 2 `BenchCounter` wrap, 3 `BenchEdge`); bit 8 `CIRC`; bit 9 `LIST` |
| 0x04 | `SRC` | read/write | source address; advances by 4 per beat when `CTRL` bit 10 is set |
| 0x08 | `DST` | read/write | destination address; advances by 4 per beat when `CTRL` bit 11 is set |
| 0x0C | `COUNT` | read/write | beats left; a read returns the progress at that instant |
| 0x10 | `STATUS` | read, W1C | bit 0 `DONE`; bit 1 `HALF`; bit 2 `ERR` |
| 0x14 | `NEXT` | read/write | in list mode, the address of the next descriptor in RAM |

A beat reads one word at `SRC` and writes it at `DST`, one beat per 4 `PCLK` cycles, as one more master on the bus:
a beat to a peripheral has that peripheral's side effects. With a request other than software, one request moves
one beat. In list mode, at the end of a block the channel loads `SRC`, `DST`, `COUNT`, and `NEXT` from the descriptor
at `NEXT` and writes `DONE` with the block number into the descriptor's fifth word. Interrupt line per channel: `IE`
AND (`DONE` OR `HALF` OR `ERR`).

### `BenchRam` (+0x6000 registers, +0x7000 window), pattern L
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write | bit 0 `EN`; bit 1 `IE` |
| 0x04 | `PERIOD` | read/write | the engine's frame period in `PCLK` cycles |
| 0x08 | `STATUS` | read, W1C | bit 0 `RXF`: a frame arrived; bit 1 `TXE`: the TX slot was taken |

The window is 4 KB of RAM that the CPU reads and writes like memory. Every `PERIOD`, while `EN` is set, the engine
takes the 16-word TX frame at window offset 0 (if the CPU marked it full in its first word), writes a 16-word RX frame
derived from it at offset 0x100, and sets `RXF` and `TXE`.

### `BenchExtMem` (+0x8000 registers, window at `0x9000_0000`), patterns K, M
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `LATENCY` | read/write | read latency of the window in `CCLK` cycles per access |
| 0x04 | `BUSY` | write, acts | the window stalls every access for the written number of `CCLK` cycles |

The window holds a fixed image (the build places the XIP code and the read data there). Writes to the window are
ignored.

### `BenchEdge` (+0x9000), pattern I
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write | bit 0 `IE`; bit 1 falling edge, bit 2 rising edge |
| 0x04 | `STATUS` | read, W1C | bit 0 `EDGE` |
| 0x08 | `COUNT` | read | edges seen |

Input pin: wired to `BenchPort` pin 0, or to the `BenchCounter` wrap output (a pulse train at a programmed rate).

### `BenchClock` (+0xA000), workload `config`
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `SEL` | read/write, acts | 0: `PCLK` = 80 MHz; 1: `PCLK` = 16 MHz; switches at the next `PCLK` edge; counters keep their elapsed cycles |

### `BenchMemCtl` and `BenchCache` (+0xB000, +0xC000), workload `memory`
| Register | Access | Behavior |
|---|---|---|
| `BenchMemCtl.FLASH_WS` | read/write | wait states per flash line (16 bytes) |
| `BenchMemCtl.SRAM_WS` | read/write | wait states per SRAM access |
| `BenchCache.CTRL` | read/write, acts | bit 0 `EN`; bit 1 `INV` invalidates all lines, then clears |
| `BenchCache.HITS`, `MISSES` | read | counters (a self-check that the phase hit the cache) |

An 8 KB, 2-way cache with 16-byte lines on the C path: a hit costs 0 wait states, a miss costs the target's latency
for the line.

## The bench firmware
C on a platform layer (the register addresses and IRQ numbers of the board), so a second board changes only the
platform layer; `membench`'s `bench_regs.h` is its built part, the window's base and the built blocks. Each image runs
its phases in order; each phase has a warm-up, a measured part, and a self-check written to `BenchMarker.CHECK`.

| Image | Phases (in order) |
|---|---|
| `reads` | A const, A ptr (`BenchFlag` poll after `START`, then a `DATA` write); B const, B ptr (`VALUE`, `STATUS`, `VALUE`, then `UP`; and the same on SysTick); D (`BenchFifo` source on, poll `NE`, pop `RX`); K byte, K word (loads from the `BenchExtMem` window) |
| `writes` | E (`SETCLR` as an 8-bit TFT bus: data, strobe low, strobe high); E' (a loop over `CFG0`-`CFG5`) |
| `interrupts` | T (`BenchCounter` wrap at 100 kHz, short ISR, WFI between); C (the same, the ISR reads `BenchFlag.STATUS` eight times and clears it); T3 (three sources at 100, 40, and 16 kHz, a rate check); G (20 kHz ISR: status, `UP`, three `CFG` writes as compare values, a W1C); I (`BenchEdge` from the counter's pulse train); J (`BenchFifo` level interrupt, one pop per entry) |
| `dma` | H mem (1 024-word blocks SRAM to SRAM, `DONE` interrupt, WFI); H periph (counter-requested beats from a RAM table to `SETCLR`); H ring (`BenchFifo` source into a circular buffer, firmware reads `COUNT`); F (16-byte transfers to `BenchFifo.TX`, each reprogrammed); F list (a ring of 8 descriptors, the CPU polls the status words in RAM); L (frames through `BenchRam`) |
| `memory` | a compute kernel (CoreMark's list, matrix, and state parts) from flash with `FLASH_WS` = 4 and the cache on; the same with the cache off; from SRAM; from the `BenchExtMem` window through the cache; data loads at run-time addresses over a buffer that crosses the SRAM's end into a guard |
| `config` | two unprivileged threads with their own MPU regions, switched by PendSV from a 10 kHz `BenchCounter` interrupt; a `BenchClock` switch every 1 000 `FIFO` items while the counter and the FIFO run |

## Open points
- BB-Q1: the bench board needs a cache model for the `memory` workload. It is a framework mechanism (a cache is
  middleware on the access path), so `BenchCache` is built as the access-path axis decides caches, not as a mock.
- BB-Q2: the `config` workload uses the core's own MPU, not a bench peripheral; it measures the core's path.
