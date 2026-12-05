# The bench board, its bench peripherals, and the bench firmware

Status: planning. The behavior here is independent of any model API. Spikes are throwaway, so each spike builds these
peripherals in the form of the mechanism it measures; the firmware, the runner, and this behavior are what stays. The
patterns came from ../benchmarks.md; for this milestone, from [firmware-profile.md](firmware-profile.md).

## In the memory-access milestone
Feature 6 of the [memory-access milestone](README.md) builds the models without interrupts, DMA, caches, or the MPU,
for `membench-registers` ([workloads.md](workloads.md)): `BenchFlag`, `BenchCounter`, `BenchFifo` without its
wires, and two instances of `BenchPort`. The decisions are in
[bench-peripherals-competitors.md](bench-peripherals-competitors.md#decisions).
- No `BenchMarker`: the membench firmware ends and triggers with `BKPT` and reports through `bench_out`.
- The peripherals sit at one fixed base, `0x4040_0000`, on every platform, where no board has anything: each at its
  offset below from it (`BenchFlag` at `0x4040_1000`), and the second `BenchPort` at `0x4040_D000`. The firmware
  names the base in `bench_regs.h`. In the simulator's bench machine each block is a target of its own, five targets
  of 4 KB among the dummy windows of the U585's peripherals (feature 13, [route.md](route.md#the-bench-machine)).
- `PCLK` is the bench peripherals' own count of accesses, one cycle per access to any of them, `AccessCount` in sim's
  models ([bench-peripherals.md](bench-peripherals.md)); the peripheral `BenchClock` isn't built.
- The five blocks share one state in sim, `BenchPeripherals`, as in the competitors' C model; an access in a gap
  between them is a route miss, a bus fault, and doesn't count.
- `BenchFifo` gets bit 4 `READY` of `CTRL`: while set, `RX` always has the next item of the counting sequence and
  `STATUS.NE` reads 1, with no time involved.

### The behavior the models share
The rules both implementations keep, the competitors' C model and sim's models of 6b, fixed by
[bench-peripherals-competitors.md](bench-peripherals-competitors.md#behavior-the-models-share); its
[hand-worked cases](bench-peripherals-competitors.md#hand-worked-cases) are both models' tests.
- A register is a 32-bit word; an offset inside a block that names no register reads 0, ignores a write, and counts
  as an access. An offset outside the five blocks is a bus error on every emulator and in sim, and isn't counted
  ([Interfaces](bench-peripherals-competitors.md#interfaces)). A narrower access is a bus fault on QEMU, on Unicorn
  (the runner ends the run with an error), and in sim; Renode ignores it. No kernel makes one, and it doesn't count
  as an access.
- Every register resets to 0: `DELAY` 0, `RELOAD` 0, `VALUE` 0 and held, every flag clear, the clock and `UP` 0, the
  `RX` sequence at its first item, 0, as the spike's.
- Time: one clock for the five peripherals, counted in `PCLK` cycles. Each word access to any of them happens at the
  count t of the accesses before it since reset, then the count rises by one. Every rule below reads its time as t.
- `BenchFlag`: `CTRL` keeps bit 0, `DATA` 32 bits, `DELAY` bits 24:0; `START` reads 0. A `START` at t clears `F` and
  `AUX` and sets all nine for every access at t + `DELAY` or later, the `DELAY` of that moment; a read at exactly
  t + `DELAY` sees them set, and `DELAY` 0 sets them at the `START` itself. A `START` while they are pending moves
  the moment. A W1C write to `STATUS` clears the written bits that are set; a bit not yet set stays pending.
- `BenchCounter`: `CTRL` keeps bits 1:0. A restart happens at a write of `RELOAD` and at a `CTRL` write that sets
  `EN` while it was clear; a restart at w sets `VALUE` to `RELOAD` and clears `WRAP`. While `EN`, a read at t sees
  n = t - w steps since the restart: `VALUE` is `RELOAD` - (n mod (`RELOAD` + 1)), and a reload happens at each n that
  is a multiple of `RELOAD` + 1 above 0. A `CTRL` write that clears `EN` holds `VALUE` at its value then; any other
  `CTRL` write leaves the counting alone. `WRAP` reads 1 when a reload happened since the restart or since the last
  `STATUS` read that returned it set, however many; that read clears it. `UP` is t modulo 2^32.
- `BenchFifo`: `CTRL` keeps bits 4:0 and `PERIOD` 32 bits; only `READY` acts. While set, each `RX` read returns the
  next item of a 32-bit counting sequence and advances it, and `STATUS` reads `0x101` (`NE`, level 1); while clear,
  `RX` and `STATUS` read 0 and the sequence stays. A write of `READY` neither restarts nor advances the sequence. `TX`
  is ignored, since there is no wire, and a write to `STATUS` too, since `OVR` never sets. `SRC`, `IE`, `DMAEN`, and
  `WIRE` are stored and act on nothing ([Decisions](bench-peripherals-competitors.md#decisions)).
- `BenchPort`: `OUT` keeps bits 15:0; `SETCLR` sets, then clears, so a clear wins; `CFG0` to `CFG5` store 32 bits.
  `SETCLR` reads 0.

## 1. The board
A Cortex-M33 core (the same core model as the STM32U585, with its NVIC, SysTick, MPU, and DWT), memories, and the
bench peripherals. A second SoC (RISC-V) gets the same board with its own core.

```text
 core (Cortex-M33: NVIC, SysTick, MPU, DWT)
   │ C path (code)                    │ S path (data)
   ▼                                  ▼
 BenchCache ──► flash 512 KB        SRAM 256 KB, peripherals, BenchExtMem window
   │            (BenchMemCtl wait states)
   └──────────► BenchExtMem (XIP)
                                    BenchDma ──► SRAM, peripherals (no cache, no MPU)
```

| Region | Base | Size | Notes |
|---|---|---|---|
| flash | `0x0800_0000` | 512 KB | wait states from `BenchMemCtl.FLASH_WS`, through `BenchCache` when it is on |
| SRAM | `0x2000_0000` | 256 KB | wait states from `BenchMemCtl.SRAM_WS` |
| peripherals | `0x4000_0000` | 4 KB each | in the order of section 2 |
| external memory window | `0x9000_0000` | 16 MB | `BenchExtMem`, through `BenchCache` for fetches and reads when it is on |

Clocks: `BenchClock` drives the core clock (`CCLK`, 160 MHz at reset) and the peripheral clock (`PCLK`). Every bench
peripheral's time runs on `PCLK` unless it says otherwise.

Masters: the core (C path through the cache, S path direct) and `BenchDma` (no cache, no MPU, as the facts say
for DMA on real chips).

## 2. The bench peripherals
All registers are 32-bit, word access, little-endian. "W1C" clears the written ones; "RC" clears on read; "acts"
means the write starts behavior beyond storing.

### `BenchMarker` (0x4000_0000)
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `PHASE` | write, acts | ends the current phase and starts phase n (the runner records the execution thread's count at the write) |
| 0x04 | `CHECK` | write, acts | the phase's self-check value; the runner compares it with the expected value of the phase |
| 0x08 | `EXIT` | write, acts | ends the run with the written status |

### `BenchFlag` (0x4000_1000), patterns A, C, J
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write | bit 0 `IE`: interrupt enable |
| 0x04 | `START` | write, acts | `STATUS.F` clears now and sets `DELAY` `PCLK` cycles later |
| 0x08 | `DELAY` | read/write | delay in `PCLK` cycles, 1 to 2^24 |
| 0x0C | `STATUS` | read, W1C | bit 0 `F`; bits 8-15 `AUX`, eight more flags that set with `F` (for the eight-reads handler of pattern C) |
| 0x10 | `DATA` | read/write | plain storage (the write after a poll, pattern A) |

Interrupt line: `IE` AND `F`, a level.

### `BenchCounter` (0x4000_2000), pattern B
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write | bit 0 `EN`: counts while set |
| 0x04 | `RELOAD` | read/write | counts down from `RELOAD` to 0, then reloads |
| 0x08 | `VALUE` | read | the current count, a function of time since the last write of `RELOAD` or `EN` |
| 0x0C | `STATUS` | read, RC | bit 0 `WRAP`: set at the reload, cleared by a read that returns it set |
| 0x10 | `UP` | read | a free-running 32-bit up-counter on `PCLK` |

Interrupt line: `WRAP`, when `CTRL` bit 1 `IE` is set.

### `BenchFifo` (0x4000_3000), patterns D, J, H (ring), W (wire)
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write | bit 0 `SRC`: the internal source produces one item per `PERIOD` `PCLK` cycles; bit 1 `IE`; bit 2 `DMAEN`: a DMA request while not empty; bit 3 `WIRE`: items come from the input wire instead of the source; bit 4 `READY`: `RX` always has the next item of the counting sequence |
| 0x04 | `PERIOD` | read/write | the source's period in `PCLK` cycles |
| 0x08 | `RX` | read, acts | pops the oldest item; reads 0 when empty |
| 0x0C | `STATUS` | read | bit 0 `NE` (not empty); bit 1 `OVR`, W1C, set when an item arrives at a full FIFO; bits 8-11 the level |
| 0x10 | `TX` | write, acts | sends the item on the output wire one `PERIOD` later |

An 8-item FIFO. The source produces a counting sequence, so a phase checks what it received. Interrupt line: `IE`
AND `NE`, a level. Output wire: the items sent through `TX`; input wire: what another `BenchFifo` sends.

### `BenchPort` (0x4000_4000), pattern E
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `OUT` | read/write, acts | the 16 output pins |
| 0x04 | `SETCLR` | write, acts | bits 0-15 set pins, bits 16-31 clear them; reads 0 |
| 0x08 to 0x1C | `CFG0` to `CFG5` | read/write | plain storage (pattern E') |

The output pins are outputs of the model; a pin attachment can record them (the self-check counts edges).

### `BenchDma` (0x4000_5000), patterns F, H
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
one beat. In list mode, at the end of a block the channel loads `SRC`, `DST`, `COUNT`, and `NEXT` from the
descriptor at `NEXT` and writes `DONE` with the block number into the descriptor's fifth word. Interrupt line per
channel: `IE` AND (`DONE` OR `HALF` OR `ERR`).

### `BenchRam` (0x4000_6000 registers, 0x4000_7000 window), pattern L
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write | bit 0 `EN`; bit 1 `IE` |
| 0x04 | `PERIOD` | read/write | the engine's frame period in `PCLK` cycles |
| 0x08 | `STATUS` | read, W1C | bit 0 `RXF`: a frame arrived; bit 1 `TXE`: the TX slot was taken |

The window is 4 KB of RAM that the CPU reads and writes like memory. Every `PERIOD`, while `EN` is set, the engine
takes the 16-word TX frame at window offset 0 (if the CPU marked it full in its first word), writes a 16-word RX
frame derived from it at offset 0x100, and sets `RXF` and `TXE`.

### `BenchExtMem` (0x4000_8000 registers, window at 0x9000_0000), patterns K, M
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `LATENCY` | read/write | read latency of the window in `CCLK` cycles per access |
| 0x04 | `BUSY` | write, acts | the window stalls every access for the written number of `CCLK` cycles |

The window holds a fixed image (the build places the XIP code and the read data there). Writes to the window are
ignored.

### `BenchEdge` (0x4000_9000), pattern I
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `CTRL` | read/write | bit 0 `IE`; bit 1 falling edge, bit 2 rising edge |
| 0x04 | `STATUS` | read, W1C | bit 0 `EDGE` |
| 0x08 | `COUNT` | read | edges seen |

Input pin: wired to `BenchPort` pin 0, or to the `BenchCounter` wrap output (a pulse train at a programmed rate).

### `BenchClock` (0x4000_A000), workload `config`
| Offset | Register | Access | Behavior |
|---|---|---|---|
| 0x00 | `SEL` | read/write, acts | 0: `PCLK` = 80 MHz; 1: `PCLK` = 16 MHz; switches at the next `PCLK` edge; counters keep their elapsed cycles |

### `BenchMemCtl` and `BenchCache` (0x4000_B000, 0x4000_C000), workload `memory`
| Register | Access | Behavior |
|---|---|---|
| `BenchMemCtl.FLASH_WS` | read/write | wait states per flash line (16 bytes) |
| `BenchMemCtl.SRAM_WS` | read/write | wait states per SRAM access |
| `BenchCache.CTRL` | read/write, acts | bit 0 `EN`; bit 1 `INV` invalidates all lines, then clears |
| `BenchCache.HITS`, `MISSES` | read | counters (a self-check that the phase hit the cache) |

An 8 KB, 2-way cache with 16-byte lines on the C path: a hit costs 0 wait states, a miss costs the target's latency
for the line.

## 3. The bench firmware
C on a platform layer `bench_plat.h` (the register addresses and IRQ numbers of the board), so a second board
changes only the platform layer. Each image runs its phases in order; each phase has a warm-up, a measured part, and a
self-check written to `BenchMarker.CHECK`.

| Image | Phases (in order) |
|---|---|
| `reads` | A const, A ptr (`BenchFlag` poll after `START`, then a `DATA` write); B const, B ptr (`VALUE`, `STATUS`, `VALUE`, then `UP`; and the same on SysTick); D (`BenchFifo` source on, poll `NE`, pop `RX`); K byte, K word (loads from the `BenchExtMem` window) |
| `writes` | E (`SETCLR` as an 8-bit TFT bus: data, strobe low, strobe high); E' (a loop over `CFG0`-`CFG5`) |
| `interrupts` | T (`BenchCounter` wrap at 100 kHz, short ISR, WFI between); C (the same, the ISR reads `BenchFlag.STATUS` eight times and clears it); T3 (three sources at 100, 40, and 16 kHz, a rate check); G (20 kHz ISR: status, `UP`, three `CFG` writes as compare values, a W1C); I (`BenchEdge` from the counter's pulse train); J (`BenchFifo` level interrupt, one pop per entry) |
| `dma` | H mem (1 024-word blocks SRAM to SRAM, `DONE` interrupt, WFI); H periph (counter-requested beats from a RAM table to `SETCLR`); H ring (`BenchFifo` source into a circular buffer, firmware reads `COUNT`); F (16-byte transfers to `BenchFifo.TX`, each reprogrammed); F list (a ring of 8 descriptors, the CPU polls the status words in RAM); L (frames through `BenchRam`) |
| `memory` | a compute kernel (CoreMark's list, matrix, and state parts) from flash with `FLASH_WS` = 4 and the cache on; the same with the cache off; from SRAM; from the `BenchExtMem` window through the cache; data loads at run-time addresses over a buffer that crosses the SRAM's end into a guard |
| `config` | two unprivileged threads with their own MPU regions, switched by PendSV from a 10 kHz `BenchCounter` interrupt; a `BenchClock` switch every 1 000 `FIFO` items while the counter and the FIFO run |

## 4. Open points
- BB-Q1: the bench board needs a cache model for the `memory` workload. It is a framework mechanism (a cache is
  middleware on the access path), so `BenchCache` is built as the access-path axis decides caches, not as a mock.
- BB-Q2: the `config` workload uses the core's own MPU, not a bench peripheral; it measures the core's path.
