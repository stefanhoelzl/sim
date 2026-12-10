# Feature 2: sigbench on the competitors

Status: design note, drafted by the lead (2026-12-09), its two choices the human's ([Decisions](#decisions)); the
design read's findings folded in ([Changes after the design read](#changes-after-the-design-read)). Milestone:
[connections](README.md). The kernels: [signal-report.md](signal-report.md) ("Benchmarks and kernels", "For feature
2"). Its model is memory-access's feature 6a
([bench-peripherals-competitors.md](../memory-access/bench-peripherals-competitors.md)), whose library, QEMU build, and
Renode peripheral this feature extends, and the list's shape is exceptions' `irqbench`
([irqbench.md](../exceptions/irqbench.md#the-lists-the-scales-and-the-runs)).

Oracle tests: none before this feature. The lines it adds to `bench/firmware/sigbench/expected.txt`, the checksums the
competitors agree on, are feature 7's oracle.

## Goal
`sigbench`, its six kernels and its mix, runs on the competitors with bench models of one C model, as membench's
registers do, and the competitors agree on every checksum. Nothing of sim changes, so the feature runs beside the
exceptions milestone and features 3 to 6 ([process](../../process/README.md), principle 8). Done when:
- the kernels K1 `periodic` to K6 `clocks` and the mix `sigbench` build in both of `tools/bench/build.py`'s builds for
  every target, each an ELF of its own, and pass `common.verdict` against their lines on QEMU `-icount` and Renode,
  run through each adapter's `core.run_adapter` with the commands in the feature's report; plain QEMU and Unicorn have
  no `sigbench` entries ([The time base](#the-time-base));
- their lines are in `bench/firmware/sigbench/expected.txt`, in membench's format, and hold no count of polls;
- the mix's measured shares of events ([Events](#events)) match the report's proportions within 0.5 points;
- 5 runs of each ELF on each competitor that runs it give the same output;
- the loaded segments of every existing ELF are unchanged (`common.elf_hash`), and membench's `expected.txt` too;
- `./x tools` builds the competitors with the extended model, and `./x test-tools tools/bench` and `./x gate` pass.

## Public API
None. The bench models are test hardware of the benchmarks.

## What each item becomes
| Today | Becomes |
|---|---|
| `qemu_tree.MODEL`, `DEVICE` (qemu_tree.py:11-12): membench's model and device; `tree`, `stamp`, and `library_dir` hash them | `MODEL` and `DEVICE` stay; `SIG_MODEL` (`sig_peripherals.c`, `.h`) beside them; `tree` and `stamp` hash the device and both models, `library_dir` both models, each with K5's edge list |
| `add_bench_device` (x:526-534): copies the device and `BENCH_MODEL`, one `meson.build` line | copies the device, both models, and K5's edge list; the line lists the device and both `.c` files |
| `build_bench_peripherals` (x:613-630): compiles `BENCH_MODEL[0]` into `libbench_peripherals.so` | compiles both `.c` files into the one library; its stamp hashes both models |
| `bench_unicorn_stamp` (x:606-610): hashes `BENCH_MODEL` | unchanged: `BENCH_MODEL` stays membench's, so Unicorn's runner, which links only `bench_peripherals.c`, doesn't rebuild |
| `qemu-bench-peripherals.c`: one region of `0xE000` bytes at `0x4040_0000` over `bp_*` | one region of `0x19000` bytes, as Renode's peripheral: an offset from `0x10000` goes to `sp_read` and `sp_write` with the instant ([The time base](#the-time-base)) under `-icount`, and is a bus error without it; below it to `bp_*` as today; the gap `0xE000` to `0xFFFF` stays a bus error |
| `sims/qemu_icount.py`'s `ARGUMENTS` | unchanged: its command keeps plain QEMU's `-device bench-peripherals` |
| `sims/renode.py`'s `MODEL` (:18) and `WINDOW` (:21, `+0xE000`) | `MODEL` adds `SIG_MODEL`; `WINDOW`'s size `+0x19000`, from membench's base over both windows |
| `BenchPeripherals.cs`'s `Size` (`0xE000`), `bp_*` imports | `Size` `0x19000`; an offset from `0x10000` goes to `sp_read` and `sp_write` with the instant ([The time base](#the-time-base)), below it to `bp_*` as today; the gap `0xE000` to `0xFFFF` stays a bus error |
| `tools/bench/unicorn/run.c` | unchanged: no `sigbench` entry runs on Unicorn |
| `build.py`: `IRQBENCH`, the scales | `SIGBENCH`, a dict as `IRQBENCH`: each kernel's prefix and calls per unit, and the mix; a `sigbench` entry in `MEMBENCH_SCALE` and `BENCH_MEMBENCH_SCALE` ([Speed](#speed)) |
| `common.membench_lines`, `verdict` | `SIGBENCH_EXPECTED` read for a `build.SIGBENCH` ELF; `verdict` checks its lines as an `irqbench` ELF's |
| `common.BENCHMARKS`, `reference.py`, `bench.py` | unchanged; feature 7 adds `SIGBENCH` to `BENCHMARKS` and its keys to `reference.py` for QEMU `-icount` and Renode only |
| none | `sig_peripherals.c` and `.h`, `test_sig_peripherals.c`, `bench/firmware/sigbench/` with `sig_regs.h` and `expected.txt` |

**The C model's API**, in `sig_peripherals.h`, on one state, the blocks of
[Behavior the models share](#behavior-the-models-share):
- `struct sp *sp_create(void)`, the state at reset; `void sp_reset(struct sp *)`, back to reset in place.
- `int sp_read(struct sp *, uint32_t offset, uint64_t instant, uint32_t *value)` and
  `int sp_write(struct sp *, uint32_t offset, uint64_t instant, uint32_t value)`: `instant` in bench-clock cycles since
  reset. Each brings the model up to `instant`, then accesses. They return 0, `SP_UNMAPPED` for an offset outside the
  blocks, or `SP_TIME` for an instant before the previous access's; each adapter takes either as a bus error.
- `uint64_t sp_events(const struct sp *, int kind)`: the model's count of one kind of [event](#events), up to its
  last access, for the tool test and the debug build.

**The window:** `0x9000` bytes at `0x4041_0000`, nine 4 KB blocks, after membench's (`0x4040_0000` to `0x4040_DFFF`).
`0x4040_xxxx` is free on `mps2-an505` and Renode's STM32L552 (6a's table); the author confirms `0x4041_0000` to
`0x4041_8FFF` before writing `sig_regs.h`.

## How it works
```text
 sigbench firmware ──► a word access in 0x4041_0000 .. 0x4041_8FFF
        │
        ├──► QEMU -icount: qemu-bench-peripherals.c, instant: virtual ns ┐
        │                                                                ├──► sig_peripherals.c
        └──► Renode: BenchPeripherals.cs, instant: the spike's API ──────┘    in the library
```
- **One C model,** `tools/bench/peripherals/sig_peripherals.c`, beside membench's `bench_peripherals.c`, in the same
  library, the same QEMU device, and the same Renode peripheral: each competitor has one device over both windows.
  Without `-icount`, QEMU's device answers every access to sigbench's window with a bus error, so a sigbench ELF on
  plain QEMU faults at its first access and fails its verdict; membench's window is unaffected.
- **The firmware's view:** `bench/firmware/sigbench/sig_regs.h`, its base a constant, as `bench_regs.h`.
- **Each model's time** is the instant of each access, which the adapter passes in. The model computes every counter,
  flag, capture, and received byte from it and its own state, and schedules no event of the host simulator. Each
  access first brings the model up to its instant ([concept](concept.md#timed-events-and-the-core), the same catch-up
  sim's models do).
- **The kernels** are written by a fresh agent from the report's patterns and kernels, as membench's were; this
  feature's author integrates them. A kernel makes only word accesses to a register, prints its checksum lines by
  [the printing rule](#what-a-kernel-prints), never a count of polls, and checks itself.
- **The lists:** `build.SIGBENCH` stays out of `common.BENCHMARKS` until feature 7, which builds sim's models; its ELFs
  build for every target, Unicorn's included, as `irqbench`'s, and never run there.

## The time base
The guest's time, the human's choice ([Decisions](#decisions)): one guest instruction is one bench cycle on each
competitor, and the bench clock is 160 MHz, sim's clock of a window (`common.CLOCK_HZ`, common.py:16), at about one
cycle per instruction. So the bench clock's cycles and the instruction count are tied alike on every platform, and
firmware does like work per event: a character at 115 200 baud is 1 389 cycles of each bit, so about 13 890
instructions of polling and handling, on each.
- **QEMU** at `-icount shift=0`: each instruction is 1 ns of virtual time. The device reads
  `qemu_clock_get_ns(QEMU_CLOCK_VIRTUAL)` at each access, subtracts its value at the device's reset, and passes the
  difference unchanged as bench cycles. Under `-icount` an I/O access ends its translation block and the clock is exact
  at it (accel/tcg/cputlb.c, icount-common.c).
- **Renode:** at its default block size, the peripheral reads `cpu.ExecutedInstructions` at each access: the count at
  the start of the access's translation block, short of the exact instant by the instructions before the access in its
  block, a few tens ([spike](spikes/renode-instant.md); exact only at `cpu MaximumBlockSize 1`, which slows Renode 1.46
  times, the human's choice against it, [Decisions](#decisions)). That error changes the work per event by well under
  1 %, so Renode stays a fair wall-time competitor; and since a kernel prints only values its models fix at their own
  instants ([What a kernel prints](#what-a-kernel-prints)), its lines equal QEMU's. QEMU `-icount` is exact and is the
  checksum oracle; a kernel whose lines differ on Renode prints a value the firmware's timing decides, a defect of the
  kernel, not of Renode.
- **sim** (feature 7): its bench models run on its own guest clock of 160 MHz.
- **Plain QEMU** sees host time, and Unicorn has no instant without a hook per instruction, so neither runs
  `sigbench`, as Unicorn runs no `irqbench` in `reference.py`.

A kernel's checksum is in the bench clock's units and so the same on every platform; the instructions between two
events differ, never a printed value (`FAILED_APPROACHES.md`, "A per-timer event-count tolerance from one simulator").

## Behavior the models share
The C model and feature 7's Rust models implement these rules; the [hand-worked cases](#hand-worked-cases) check
them. Each block holds only what the six kernels use.

### Time and clocks
- **The bench clock:** 160 MHz; an instant is its cycles since reset, from 0.
- **Each clock is an exact ratio p/q of the bench clock**, ticks per bench cycle, anchored at reset: its count at the
  instant t is floor(t × p / q), so its k-th tick is at ceil(k × q / p). The clocks: the bench clock 1/1; 32.768 kHz
  16/78125 (a tick every 4 882.8125 cycles); 48 MHz 3/10; 120 MHz 3/4.
- **The baud rates and DShot600's bit** are counts of a clock, as firmware writes them: a UART's bit is `BRR` bench
  cycles (115 200 baud: 1 389; 9 600: 16 667; 500 000: 320); DShot600's bit is 80 ticks of 48 MHz, exactly 1/600 000 s.
- **A start or a switch keeps a source's grid:** a block started at s counts the ticks of its anchored source after s,
  floor(t × p / q) − floor(s × p / q); a switch selects another anchored source, whose next tick is on its own grid
  (`FAILED_APPROACHES.md`, "A clock mux over unanchored helper forms").
- **One instant, in order:** a model event at the instant t is visible to an access at t; accesses at one instant act
  in their order; a trigger between blocks acts at its source event's instant.
- **Reset:** every register reads 0, but those the blocks name. An offset inside a block that names no register
  reads 0 and ignores writes.

### The timers
`TIM0` to `TIM3` at +0x0000, +0x1000, +0x2000, +0x3000. Registers: +0x00 `CTRL`, +0x04 `PSC`, +0x08 `ARR` (reset
`0xFFFF_FFFF`), +0x0C `CNT`, +0x10 `SR`, +0x14 `EGR`, +0x18 `CCR`, +0x1C `CAPT`, +0x20 `CAPN`, +0x24 `BURST`, +0x40 to
+0x7C `TABLE[0..15]`.
- `CTRL`: bit 0 `EN`; bits 2:1 `CKSEL`, the source (0 the bench clock, 1 32.768 kHz, 2 48 MHz, 3 the clock block's bus
  clock); bit 3 `TRGEN`, start at the previous timer's update instead of at `EN`; bits 5:4 `CAPSEL` (0 none, 1 each
  match, 2 each edge of the previous timer's output).
- The count rises by one every `PSC`+1 source ticks from the start; at `ARR`+1 an update: `CNT` back to 0, `UIF` set.
  An `ARR` write while `EN` is set takes effect at the next update; while clear, at once. `EGR` bit 0 forces an update
  now without `UIF`, and triggers nothing. `CNT` is read-only.
- A match is `CNT` reaching `CCR` at a tick: `CCIF` set. A `CCR` write at or below `CNT` matches after the next update.
  A `CCR` of 0 never matches.
- A compare write sets `CMPOK` at the third tick of the timer's source after the write (2 to 3 slow cycles on
  32.768 kHz).
- `SR`: bit 0 `UIF`, 1 `CCIF`, 2 `CMPOK`, 8 `OVR`; a read returns them and clears them all; writes do nothing.
- Captures go into a 32-entry FIFO: `CAPT` pops the oldest `CNT` captured (0 when empty), `CAPN` is its count.
- `BURST` n > 0: the timer loads `CCR` from `TABLE[i]` at its start and at each update, i from 0, and after n updates
  stops and waits for its next start. Each timer's output is high from each period's start to its match, low after and
  while stopped. `TIM0`'s update is the trigger of `TIM1` and of the converter; `TIM1`'s output is `TIM2`'s input.
- While the clock block's `ENR` bit of a timer is clear, its registers read 0 and ignore writes, and it keeps counting.

### The UARTs
`UART0` at +0x4000, `UART1` at +0x5000; `UART0`'s transmit line is `UART1`'s receive line, and the other way round;
a line is high at reset. Registers: +0x00 `CR` (bit 0 `EN`, bit 1 `PCE`, even parity), +0x04 `BRR` (below 16 acts as
16), +0x08 `TDR`, +0x0C `RDR`, +0x10 `SR` (reset 0x3), +0x14 `RXCNT`, +0x18 `TXCNT`.
- A frame: a start bit 0, 8 data bits LSB first, the parity bit with `PCE`, a stop bit 1, each `BRR` cycles. A `TDR`
  write pushes into a 16-entry transmit FIFO; an idle transmitter starts a frame at the write's instant, a busy one at
  the end of the previous stop bit. `BRR` and `CR` writes act on the frames started after them.
- The receiver, hunting, takes a falling edge at e and samples the line at e + floor(`BRR` × (2i + 1) / 2) for each
  bit i; a start sample of 1 ends the frame unreceived. At the stop sample the frame enters the 16-entry receive FIFO
  with `FE` (bit 8) if the stop sample is 0 and `PE` (bit 9) if the parity differs; then it hunts for a falling edge
  after the stop sample. `RDR` pops (0 when empty).
- `SR`: bit 0 `TXE` (the transmit FIFO not full), bit 1 `TC` (that FIFO empty and the transmitter idle), bit 2 `IDLE`,
  set once the line has been high for one frame of the receiver (10 or 11 × `BRR`) after a frame was received, bit 8
  `OVR`; a read clears `IDLE` and `OVR`.

### The converter
`ADC` at +0x6000. Registers: +0x00 `CTRL` (bit 0 `EN`; bits 2:1 `MODE`: 0 a `START` write, 1 `TIM0`'s update, 2
back to back; bit 3 `LEVEL`, the input held at `LVL`), +0x04 `START`, +0x08 `DR`, +0x0C `COUNT`, +0x10 `SR`, +0x14
`LVL` (µV).
- A conversion samples the input at its start and pushes its code into a 32-entry ring 3 721 cycles later (42 999
  results /s back to back); a start during a conversion is dropped and sets `OVR`. `DR` pops (0 when empty). When
  `EN` clears, a conversion in flight still ends into the ring, and no more start.
- The input, unless `LEVEL`: a 64-entry table T in µV, T[j] = 50 000 × j for j < 32 and 50 000 × (64 − j) after, one
  entry per 160 000 cycles, linear between: at τ, j = (τ / 160 000) mod 64 and r = τ mod 160 000, the value is
  T[j] + floor((T[j+1] − T[j]) × r / 160 000), T[64] = T[0]. τ counts from the start of what times the samples:
  `TIM0`'s start in mode 1, the `EN` write otherwise.
- The code: floor(value × 4 096 / 3 300 000), at most 4 095.
- `SR`: bit 0 `EOC` (a code entered the ring), 1 `HALF` (the count reached 16), 2 `FULL` (32), 8 `OVR` (a code into
  a full ring, dropped); a read clears them.

### The matrix
`MX` at +0x7000, 4 rows by 6 columns. Registers: +0x00 `CTRL` (`EN`), +0x04 `ROW`, +0x08 `COL`, +0x0C `SCANS`.
- At each `TIM3` update after `EN`, the scan n (`SCANS`), the matrix applies every entry of its edge list with a scan
  index up to n and latches the keys down. `COL` reads the latched columns of `ROW`'s keys, bits 5:0. `EN` rising
  restarts `SCANS`, the keys, and the edge list at its start.
- The edge list is `bench/firmware/sigbench/sig_edges.h`, written from the report's K5, which the C model and the
  kernel both include; its first entries are row 1, column 3 down at scan 2 and up at scan 4.

### The clock block
`CLK` at +0x8000. Registers: +0x00 `SRC` (0 48 MHz, 1 120 MHz), +0x04 `DIV`, +0x08 `SR`, +0x0C `ENR` (bit n
`TIMn`'s register interface, reset 0xF).
- The bus clock is every (`DIV`+1)-th tick of the source, counted from reset. A `SRC` or `DIV` write takes effect at
  `TIM3`'s next update, the switch: the bus clock counts the old source's ticks up to the switch's instant and the
  new source's after it, on its grid.
- `SR`: bit 0 `SWF`, set at the switch; bit 1 the source in use; bit 8 `OVR`. A read clears `SWF` and `OVR`.

### Overrun
Each block sets an overrun flag when firmware misses an event: a timer's `UIF` or `CCIF` set again before a read, or a
capture into a full FIFO; a UART frame into a full receive FIFO, or a `TDR` write into a full transmit FIFO; a code into
a full ring, or a conversion start during one; `SWF` set again before a read, or an update of a timer on the bus clock
while `SWF` is set. Each kernel fails its self-check on any `OVR`, on every platform, sim's included. A rate that misses
the budget so goes to the human, not into a tolerance (`FAILED_APPROACHES.md`, "A timer workload that saturates the
core").

### Events
An event of the mix is a model event the firmware consumes: a wrap (a timer's update), a match, a byte (a frame
received), a code, a capture, a switch. Each model counts them per kind (`sp_events`); no kernel prints them. The mix's
shares come from QEMU `-icount`: a debug build of the C model prints its counts at a write to `CLK` + 0xFFC, which only
a debug build of the mix's ELF makes after its window, as 6a's once-check did. A kernel's events are the kinds it
consumes: K1 wraps; K2 matches; K3 bytes; K4 codes; K5 captures and `TIM3`'s wraps; K6 switches and wraps.

## Hand-worked cases
Each starts at reset. `@t W r v` writes v to the register r at the instant t, `@t R r` reads it; rows of one case share
the setup of the row above where they say so. `CTRL` values: 1 `EN` on the bench clock; 3 on 32.768 kHz; 5 on 48 MHz;
7 on the bus clock.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0, but `TIMn.ARR` `0xFFFF_FFFF`, `UARTn.SR` 3, `CLK.ENR` 0xF |
| a wrap | `@0 W TIM0.ARR 99`, `@0 W TIM0.CTRL 1`, `@99 R TIM0.CNT`, `@100 R TIM0.CNT`, `@100 R TIM0.SR`, `@101 R TIM0.SR` | 99, 0, 1, 0 |
| an overrun | as a wrap, then `@200 R TIM0.SR` without the reads at 100 | `0x101` |
| a forced update | `@0 W TIM0.ARR 99`, `@0 W TIM0.CTRL 1`, `@50 W TIM0.ARR 9`, `@50 W TIM0.EGR 1`, `@59 R TIM0.CNT`, `@60 R TIM0.CNT`, `@60 R TIM0.SR` | 9, 0, 1 |
| 32.768 kHz | `@1000 W TIM3.CTRL 3`, `@4882 R TIM3.CNT`, `@4883 R TIM3.CNT`, `@14649 R TIM3.CNT` | 0, 1, 3 |
| `CMPOK` | `@1000 W TIM3.CTRL 3`, `@1000 W TIM3.CCR 5`, `@14648 R TIM3.SR`, `@14649 R TIM3.SR`, `@24415 R TIM3.SR` | 0, 4, 2 |
| 48 MHz, `PSC` 2 | `@0 W TIM1.PSC 2`, `@0 W TIM1.CTRL 5`, `@9 R TIM1.CNT`, `@10 R TIM1.CNT`, `@30 R TIM1.CNT` | 0, 1, 3 |
| a start between ticks | `@5 W TIM1.CTRL 5`, `@6 R TIM1.CNT`, `@7 R TIM1.CNT`, `@10 R TIM1.CNT` | 0, 1, 2 |
| a compare moved earlier | `@0 W TIM0.CTRL 0x11`, `@0 W TIM0.CCR 500`, `@10 W TIM0.CCR 300`, `@300 R TIM0.SR`, `@300 R TIM0.CAPN`, `@300 R TIM0.CAPT` | 6 (`CMPOK` and `CCIF`), 1, 300 |
| a compare moved later | `@0 W TIM0.CTRL 1`, `@0 W TIM0.CCR 300`, `@100 W TIM0.CCR 500`, `@300 R TIM0.SR`, `@500 R TIM0.SR` | 4, 2 |
| a compare behind the count | `@0 W TIM0.ARR 999`, `@0 W TIM0.CTRL 1`, `@310 W TIM0.CCR 200`, `@400 R TIM0.SR`, `@1200 R TIM0.SR` | 4, 3 |
| the chain | `@0 W TIM2.CTRL 0x25`, `@0 W TIM1.ARR 79`, `@0 W TIM1.TABLE[0] 30`, `@0 W TIM1.TABLE[1] 60`, `@0 W TIM1.BURST 2`, `@0 W TIM1.CTRL 0xD`, `@0 W TIM0.ARR 999`, `@0 W TIM0.CTRL 1`, `@1600 R TIM2.CAPN`, `@1600 R TIM2.CAPT` x 4 | 4; 300, 330, 380, 440 (edges at 1000, 1100, 1267, 1467) |
| a byte at a matching baud | `@0 W UART0.BRR 1389`, `@0 W UART1.BRR 1389`, `@0 W UART0.CR 1`, `@0 W UART1.CR 1`, `@1000 W UART0.TDR 0x55`, `@14194 R UART1.RXCNT`, `@14195 R UART1.RXCNT`, `@14195 R UART1.RDR`, `@27390 R UART1.SR`, `@27391 R UART1.SR` | 0, 1, `0x55`, 3, 7 |
| a byte at a faster receiver | as above with `UART1.BRR 320` and `TDR 0x00`: `@4039 R UART1.RXCNT`, `@4040 R UART1.RXCNT`, `@4040 R UART1.RDR`, `@16700 R UART1.SR`, `@16701 R UART1.SR` | 0, 1, `0x100`, 3, 7 |
| a full receive FIFO | both `BRR` 16 and `EN`, `@0 W UART0.TDR` 17 times, `@2712 R UART1.SR`, `@2712 R UART1.RXCNT` | `0x103`, 16 |
| triggered codes | `@0 W ADC.CTRL 3`, `@0 W TIM0.ARR 7999`, `@0 W TIM0.CTRL 1`, `@11720 R ADC.COUNT`, `@19721 R ADC.COUNT`, `@19721 R ADC.DR` x 2 | 0, 2, 3, 6 |
| back to back | `@0 W ADC.CTRL 5`, `@11162 R ADC.COUNT`, `@11163 R ADC.COUNT`, `@11163 R ADC.DR` x 3 | 2, 3, 0, 1, 2 |
| a held level | `@0 W ADC.LVL 1650000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 2048 |
| the matrix | `@0 W MX.CTRL 1`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W MX.ROW 1`, `@199 R MX.COL`, `@200 R MX.COL`, `@400 R MX.COL`, `@400 R MX.SCANS` | 0, 8, 0, 4 |
| a switch | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@50 W CLK.SRC 1`, `@99 R CLK.SR`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 0, 3, 105 (30 ticks at 48 MHz to 100, 75 at 120 MHz after) |
| a gate | `@0 W CLK.ENR 7`, `@0 W TIM3.ARR 5`, `@0 R TIM3.ARR`, `@0 W CLK.ENR 0xF`, `@0 R TIM3.ARR` | 0, `0xFFFF_FFFF` |
| time backwards | `@10 R TIM0.CNT`, `@9 R TIM0.CNT` | 0; `SP_TIME` |
| a divider | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 1`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 1, 45 (30 ticks at 48 MHz to 100, then every second, 15 of 30) |
| a parity error | both `BRR` 1389, `@0 W UART0.CR 1`, `@0 W UART1.CR 3`, `@1000 W UART0.TDR 0x00`, `@15583 R UART1.RXCNT`, `@15584 R UART1.RXCNT`, `@15584 R UART1.RDR` | 0, 1, `0x200` (the parity sample is the stop bit's 1, the stop sample the idle line's) |
| a full capture FIFO | `@0 W TIM1.CTRL 0x21`, `@0 W TIM0.ARR 9`, `@0 W TIM0.CCR 5`, `@0 W TIM0.CTRL 1`, `@155 R TIM1.SR`, `@155 R TIM1.CAPN`, `@160 R TIM1.SR`, `@160 R TIM1.CAPN` | 0, 32, `0x100`, 32 (an edge every 5 cycles from 0: the 33rd at 160) |
| a full transmit FIFO | `@0 W UART0.BRR 16`, `@0 W UART0.CR 1`, `@0 W UART0.TDR` 17 times, `@0 R UART0.SR`, `@0 W UART0.TDR 0`, `@0 R UART0.SR`, `@0 R UART0.TXCNT` | 0, `0x100`, 16 |
| a start during a conversion | `@0 W ADC.CTRL 1`, `@0 W ADC.START 1`, `@100 W ADC.START 1`, `@100 R ADC.SR`, `@3721 R ADC.SR`, `@3721 R ADC.COUNT` | `0x100`, 1, 1 |
| a full ring | `@0 W ADC.CTRL 5`, `@59535 R ADC.SR`, `@59536 R ADC.SR`, `@119071 R ADC.SR`, `@119072 R ADC.SR`, `@122793 R ADC.SR`, `@122793 R ADC.COUNT` | 1, 3, 1, 5, `0x100`, 32 (codes at 3 721 k: the 16th at 59 536, the 32nd at 119 072, the 33rd dropped) |
| `EN` falling | `@0 W ADC.CTRL 5`, `@100 W ADC.CTRL 0`, `@3720 R ADC.COUNT`, `@3721 R ADC.COUNT`, `@7442 R ADC.COUNT` | 0, 1, 1 |
| the clamp | `@0 W ADC.LVL 3400000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 4095 |
| the falling half | `@0 W ADC.CTRL 1`, `@5122420 W ADC.START 1`, `@5126141 R ADC.DR` | 1984 (τ 32 × 160 000 + 2 420: 1 600 000 + floor(−50 000 × 2 420 / 160 000) = 1 599 243 µV) |
| `SWF` again | `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.SRC 1`, `@150 W CLK.SRC 0`, `@200 R CLK.SR` | `0x101` (switches at 100 and 200) |
| a bus timer's update under `SWF` | `@0 W TIM0.ARR 29`, `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 49`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 0`, `@100 R CLK.SR` | `0x101` (the switch at 50, `TIM0`'s update at 100) |
| a start sample of 1 | `@0 W UART0.BRR 16`, `@0 W UART1.BRR 100`, both `CR` 1, `@1000 W UART0.TDR 0xFF`, `@3000 R UART1.RXCNT` | 0 (the start sample at 1 050 sees the line high again) |
| `BRR` below 16 | both `BRR` 1 and `CR` 1, `@0 W UART0.TDR 0x55`, `@151 R UART1.RXCNT`, `@152 R UART1.RXCNT`, `@152 R UART1.RDR` | 0, 1, `0x55` |
| writes during a frame | both `BRR` 16 and `CR` 1, `@0 W UART0.TDR 0x00`, `@10 W UART0.BRR 1000`, `@10 W UART0.CR 3`, `@10 W UART1.BRR 1000`, `@152 R UART1.RXCNT`, `@152 R UART1.RDR`, `@160 R UART0.SR`, `@5000 R UART1.RXCNT` | 1, 0, 3, 0 |
| no trigger at a forced update | `@0 W TIM1.CTRL 9`, `@0 W TIM0.CTRL 1`, `@50 W TIM0.EGR 1`, `@60 R TIM1.CNT` | 0 (no trigger) |
| the matrix again | as the matrix, then `@450 W MX.CTRL 0`, `@450 W MX.CTRL 1`, `@450 R MX.SCANS`, `@600 R MX.COL` | 0, 8 (scan 2 at 600) |

The chain: `TIM1` starts at `TIM0`'s update at 1000, 48 MHz count 300; its match at 330 (instant 1100), its update at
380 (1267), the next match at 440 (1467), its update at 460 (1534), where its burst ends. The codes: sample k at
8 000 k is 2 500 k µV, code floor(k × 3.103); back to back, sample k at 3 721 k is 0, 1 162, and 2 325 µV.

## What a kernel prints
A kernel prints only values fixed by the model's own instants: captures, codes, received bytes, error counts of
frames, counts at model events. A value read at an instant the firmware picks is checked, never printed.
- **K1** prints its wraps and the sum of its periods in ticks; its 64-bit time (value, flag, value) is read at its own
  instant, and checked against them.
- **K2** prints the captures of its matches, which equal its deadlines, and the order its nodes ran; a deadline is a
  count from the timer's start, and a compare written behind the count (read before the write) fails the self-check.
  `CMPOK`'s delay is checked, 2 to 3 slow cycles.
- **K3** prints the received bytes and the frames, framing errors, and parity errors of each mismatched burst. It
  writes a mismatched burst, at most 16 bytes, into the transmit FIFO at once and checks `TXCNT` equals its length
  minus one after the last write, so the frames run back to back whatever the write instants; it starts each burst
  after the receiver's `IDLE`, so the receiver hunts from a high line.
- **K4** prints the codes of the triggered and back-to-back phases, whose samples are fixed counts from their phase's
  start, and of the software phase, which converts a held level.
- **K5** prints the widths of its captures, which equal the table, and the keys seen, latched at scans; never an
  absolute capture, which depends on when `TIM2` started.
- **K6** prints its switches and `TIM0`'s wraps between `TIM3`'s updates: a switch happens at `TIM3`'s update, and the
  kernel writes `TIM0`'s new `ARR` before reading `SWF`, so a late write is `CLK`'s `OVR`.

**Once**, in the feature's report: QEMU `-icount shift=1`, where each instruction is 2 bench cycles, gives lines
identical to `shift=0`'s for every ELF.

## K6 on the competitors
Sim changes the core's clock with the clock block; a competitor can't. On a competitor the clock block changes only its
timers' rates. K6's lines are counts at the clock block's and the timers' events, which don't depend on the core's
clock, so every platform prints the same lines; in sim, the core's clock change adds the cost the kernel exists to
measure, and the core does fewer instructions per event at 48 MHz than at 160 MHz.

## Tool tests
- `test_sig_peripherals.c`, as `test_bench_peripherals.c`, compiled with the host's `cc` and run by
  `./x test-tools tools/bench`: the [hand-worked cases](#hand-worked-cases) against `sp_create`, `sp_read`, and
  `sp_write`, and `sp_events` after the wrap, chain, and byte cases.
- In `test_membench.py`, as `irqbench`'s: `SIGBENCH` is derived by name and kept out of `BENCHMARKS`; every kernel has
  its ELF; `membench_lines` reads `SIGBENCH_EXPECTED` for a `sigbench` ELF; a run with one wrong line fails its verdict.
- QEMU's `bench-peripherals` device answers a sigbench access without `-icount` with a bus error: one call of K1 built
  for the an505 faults on plain QEMU (stops `1f`) and passes its verdict on QEMU `-icount`.
- The sig model and K5's edge list key QEMU's tree and the library, the device QEMU's tree only.

## Tests that decide "done"
- Each `sigbench` ELF passes `common.verdict` on QEMU `-icount` and Renode in the competitor build, through
  `core.run_adapter`; five runs of each give byte-identical output.
- The mix's shares of events, from the debug build on QEMU `-icount`, within 0.5 points of the proportions.
- The once-check of `shift=1`, and each line changed by one bit fails its verdict, in the report.
- `common.elf_hash` of each existing ELF in both builds on every target, before and after: unchanged.
- `./x test-tools tools/bench` and `./x gate` pass.

## Speed
An estimate, not a measurement: a polling kernel makes about one register access per 5 instructions. 6a measured
0.6 to 0.8 µs per access on Renode and 0.2 to 0.35 µs on QEMU `-icount`, so 1 s of guest time, 160 M instructions and
about 32 M accesses, takes about 23 s on Renode and 6 to 11 s on QEMU `-icount`; reading `ExecutedInstructions`
adds about 0.2 µs per access on Renode ([spike](spikes/renode-instant.md)), so about 30 s. The scales, an entry
`sigbench` in `MEMBENCH_SCALE` and `BENCH_MEMBENCH_SCALE`: the competitor build sizes each kernel to about 1 s of guest
time (100 of K1's 10 ms periods, about 200 of K6's switches, about 11 000 of K3's bytes at 115 200 baud) and the mix to
one sequence, about 3.9 s, which its shares need (the kernels' README, choice 7, the lead's decision), so Renode takes
about 30 s per kernel and 2 minutes for the mix, under the 600 s of a run (`core.RUN_TIMEOUT`, core.py:13; build.py's
`COMMAND_TIMEOUT` is the same 600 s for a build command). The gate's build sizes each kernel to about 4 M cycles, as
membench's; no gate run takes it before feature 7. Nothing of sim's speed changes. Measured
([report](sigbench-competitors-report.md#the-windows)): Renode 10 s to 44 s per kernel and 55 s for the mix.

## Risks
- **Renode's block-start count** isn't yet shown to be the same in every run, nor its jitter of a few tens of
  cycles to leave every overrun flag clear at the fastest rates (K4's 43 000 results /s, K5's DShot600); the author
  checks both in 5 runs per kernel, and a kernel that fails goes to the human.
- **Both competitors share one C model,** so their agreement checks the adapters and the firmware, not the behavior;
  sim's Rust models of feature 7 are the independent check. A rule misread alike in both passes.
- **A trigger's instant:** this note's models act at the source event's instant. The concept agrees: a revision
  reaches a reacting consumer at its instant, and a consumer's latency is the consumer's own model
  ([concept](concept.md#how-the-hardware-carries-a-signal)); the cycle per stage holds only for a consumer that samples
  at its own edges. Feature 7's bench models react at the instant, as these do.
- The window at `0x4041_0000` may hold something on one platform; the author checks the memory maps first.
- Every QEMU and Renode entry of `./x bench-reference` runs again once, since the binary, the library, and the keys
  change.

## Mechanisms added, each with what it replaces
- A bench model with time from its adapter, beside membench's access count; nothing is replaced.
- `build.SIGBENCH`, `common.SIGBENCH_EXPECTED`, and sigbench's window of the `bench-peripherals` device: none
  replaced.

## What it deletes
Nothing.

## Changes after the design read
The design read's eleven findings (2026-12-09), folded in:
1. Renode's instant per access: a spike, [renode-instant.md](spikes/renode-instant.md), found it exact only at block
   size 1, which slows Renode; the human chose the default block size and the block-start count
   ([The time base](#the-time-base)).
2. One guest instruction is one bench cycle on each competitor, QEMU at `-icount shift=0`, sim at 160 MHz; the bench
   clock's cycles and the instruction count are tied alike ([The time base](#the-time-base)).
3. The list follows `irqbench`'s shape: `build.SIGBENCH` out of `BENCHMARKS` until feature 7, its own `expected.txt`,
   `common.verdict` and `core.run_adapter`; no plain QEMU or Unicorn entries.
4. [What each item becomes](#what-each-item-becomes): every item that knows one C model today, the C API with its
   instant, and the window's size.
5. [Behavior the models share](#behavior-the-models-share): per block, registers, offsets, reset state, time, the
   clocks as exact ratios of a 160 MHz bench clock, the floor rule, switches between anchored sources; and
   [Hand-worked cases](#hand-worked-cases).
6. [The printing rule](#what-a-kernel-prints), per kernel, and the once-check at another shift.
7. The cycle budget's paragraph and risk become the [overrun flags](#overrun), on which every kernel fails.
8. The mix's [events](#events), and how they are counted.
9. [Speed](#speed), an estimate.
10. The tool tests: no test of the window; list, verdict, and the device's answer without `-icount` (since the
    human's decision of one device, a bus error, no longer a refusal to start).
11. The shared C model's [risk](#risks).

The design read's question of membench-registers' time base, whether its access count moves to the guest's time too,
went to the human; this note leaves membench as it is.

## Decisions
The human's, 2026-12-09:
- The bench models take each access's instant from the guest's time, so `sigbench` runs on QEMU `-icount` and
  Renode only. Why: firmware then does like work per event on every platform, so the wall-time comparison is fair.
- A C model file and a window of their own, beside membench's. Why: nothing of membench changes.
- Renode runs `sigbench` at its default block size with the block-start instruction count, in the checksum
  agreement and the wall-time target; QEMU `-icount` is the exact oracle. Why: exact instants need block size 1, which
  slows Renode 1.46 times, and the speed comparison needs only like work per event.
- `membench-registers` keeps its access count, beside `sigbench`'s guest time. Why: the access count is the behavior
  of membench's test models, not a mechanism of the framework, which keeps one time; moving it would change
  membench's `polls:` lines and its competitors.
- One QEMU device, `bench-peripherals`, with both windows; without `-icount` the sig window answers a bus error. Why:
  QEMU and Renode have one shape, and QEMU `-icount`'s arguments stay as they are. (2026-12-09, during the feature.)
