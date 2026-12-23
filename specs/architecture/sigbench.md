# `sigbench`'s bench blocks

Crates: `sim-model-bench`
Read first: [benchmarks](benchmarks.md), [signals](signals.md), [the agenda](agenda.md), the kernels
[bench/firmware/sigbench/README.md](../../bench/firmware/sigbench/README.md)

`sigbench` measures signals between the models of one chip: five kernels, K1 `periodic`, K2 `deadline`, K4
`sampling`, K5 `chain`, and K6 `clocks`, and their mix, each the polled form of signal patterns that a study of open
firmware found (`specs/planned/connections/signal-report.md` at `7363a2d4d`). The kernels poll six bench blocks, four
timers, a converter, and a clock block, which two models implement from one specification: a C model that QEMU with
`-icount` and Renode run, and Rust models on sim's bench machine, built on sim's clocks, signals, and agenda. The
competitors agree on every checksum the kernels print, and sim prints the same lines. A window holds the same
instructions on every simulator ([the time base](#the-time-base)), so the wall-time comparison compares like work.

```text
 sigbench firmware ──► a word access in 0x4041_0000 .. 0x4041_8FFF
        │
        ├──► QEMU -icount: qemu-bench-peripherals.c, instant: virtual ns ─┐
        ├──► Renode: BenchPeripherals.cs, instant: ExecutedInstructions ──┤
        │                                                                 ▼
        │             sig_peripherals.c (the C model): instructions x rate = bench cycles
        │                                                                 ▲
        │             bench/sigbench-rates.toml: the rate of the ELF ─────┘
        │
        └──► sim: BenchMachine, a target per block ──► Timer, Converter, ClockBlock (sig.rs)
                                                        │ outputs set
                                                        ▼
                                          waves along the chip's 21 connections; slots in the agenda
```

## Concepts
- **The bench clock:** 160 MHz, a period of 6 250 ps; the time of every block is its cycles since reset.
- **The window:** `0x9000` bytes at `0x4041_0000` (`SIG_PERIPHERALS`, and `sig_regs.h` for the firmware), nine 4 KB
  blocks after `membench`'s window at `0x4040_0000`: the timers `TIM0` to `TIM3` at `+0x0000` to `+0x3000`, the
  converter `ADC` at `+0x6000`, and the clock block `CLK` at `+0x8000`. The offsets `+0x4000`, `+0x5000`, and
  `+0x7000` hold no block.
- **The C model:** `tools/bench/peripherals/sig_peripherals.c` and `.h`, in one library beside `membench`'s
  `bench_peripherals.c`. `sp_read` and `sp_write` take an offset and the instant in instructions, which the model
  turns into bench cycles at its [rate](#the-time-base); each first brings the model up to the instant, then accesses,
  and returns 0, `SP_UNMAPPED` for an offset outside the blocks, or `SP_TIME` for an instant in an earlier bench cycle
  than the previous access's. `sp_rate` sets the rate, and `sp_events` counts the [events](#events).
- **The Rust models:** `Timer`, `Converter`, and `ClockBlock` in `sim-model-bench`'s module `sig`, each a model of
  its own with a 4 KB target on `BenchMachine`.

## The time base
The bench clock is sim's clock of a window (`common.CLOCK_HZ`), and its cycles fix a window's length. sim's cost
table charges a load 2 cycles and a taken branch 3, so sim executes fewer instructions than cycles. A
competitor counts instructions, so its bench clock advances by the ELF's rate, sim's cycles per instruction of that
ELF's window, 1.25 to 1.86. A window then holds sim's instructions on each competitor within 1 %; K1's 1 ms period,
160 000 cycles, is about 95 000 instructions of polling and handling on every simulator.
- **The rates' table,** `bench/sigbench-rates.toml`, holds per ELF its hash, as `bench/numbers.toml` does, and sim's
  cycles and instructions between the triggers, both of the gate's build: a kernel's calls are alike, so its rate
  holds at every scale. `uv run --no-project python -I tools/bench/rates.py --write` writes it, and without `--write`
  compares it.
- **The count:** the example `instructions` of `sim-model-bench` runs the window in runs of one clock period, each one
  instruction, since every cost is a cycle at least.
- **The table stays current** by a benchmark test (`rates.rs`): the table names each `sigbench` ELF of the list and no
  other, each with its hash in `[elfs]` and with the cycles of its stored window. A changed kernel or a changed cost
  fails it until `rates.py --write` runs.
- **The C model** brings an access after n instructions to the bench cycle floor(n × cycles / instructions), held at
  the largest 64-bit value. The rate is 1 to 1 until `sp_rate` sets it, and `sp_reset` keeps it, since QEMU resets the
  machine once after it makes the device.
- **The adapters** pass an ELF's rate (`build.sigbench_rate`) to QEMU's device as the properties `sig-cycles` and
  `sig-instructions`, and to Renode's peripheral as the constructor's parameters `sigCycles` and `sigInstructions`.
  Every other ELF runs without them, at 1 to 1. A reference entry's key holds the rate it ran at.
- **QEMU** at `-icount shift=0`: each instruction is 1 ns of virtual time. The device reads the virtual clock at each
  access, less its value at the device's reset, as instructions. Under `-icount` an I/O access ends its translation
  block, so the clock is exact at it. QEMU `-icount` is the checksum oracle.
- **Renode** at its default block size: the peripheral reads `cpu.ExecutedInstructions` at each access, the count at
  the start of the access's translation block, short of the exact instant by the instructions before the access in
  its block, a few tens, and by up to 1.86 times as many bench cycles. That error changes the work per event by well
  under 1 %, and a kernel prints only values its models fix at their own instants
  ([What a kernel prints](#what-a-kernel-prints)), so its lines equal QEMU's. A kernel whose lines differ on Renode
  prints a value the firmware's timing decides, a defect of the kernel.
- **sim:** the bench machine's core runs at 160 MHz in every kernel; an access's instant is a bench edge.
- **Plain QEMU** sees host time, and Unicorn has no instant without a hook per instruction, so neither runs
  `sigbench` (`reference.simulators_of`). Without `-icount`, QEMU's device answers every access to the window with a
  bus error. `./x bench-reference` checks that once per command, before any run (`reference.sig_guard`): one call of
  K1 built for the AN505 must stop at its first access to the window, with no output.

A kernel's checksum is in the bench clock's units, so the same on every platform and at every rate; the instructions
between two events can differ, never a printed value (`FAILED_APPROACHES.md`, "A per-timer event-count tolerance from
one simulator").

## Behavior the models share
The C model and the Rust models implement these rules; the [hand-worked cases](#hand-worked-cases) check them. Each
block holds only what the five kernels use.

### Time and clocks
- **The bench clock:** 160 MHz; an instant is its cycles since reset, from 0.
- **Each clock is an exact ratio p/q of the bench clock**, ticks per bench cycle, anchored at reset: its count at the
  instant t is floor(t × p / q), so its k-th tick is at ceil(k × q / p). The clocks: the bench clock 1/1; 32.768 kHz
  16/78125 (a tick every 4 882.8125 cycles); 48 MHz 3/10; 120 MHz 3/4.
- **DShot600's bit** is a count of a clock, as firmware writes it: 80 ticks of 48 MHz, exactly 1/600 000 s.
- **A start or a switch keeps a source's grid:** a block started at s counts the ticks of its anchored source after s,
  floor(t × p / q) − floor(s × p / q); a switch selects another anchored source, whose next tick is on its own grid
  (`FAILED_APPROACHES.md`, its entry on a clock mux over helper forms with no anchor).
- **One instant, in order:** a model event at the instant t is visible to an access at t; accesses at one instant act
  in their order; a trigger between blocks acts at its source event's instant.
- **Reset:** every register reads 0, but those the blocks name. An offset inside a block that names no register
  reads 0 and ignores writes; an offset outside the blocks is a bus error.

### The timers
`TIM0` to `TIM3` at +0x0000, +0x1000, +0x2000, +0x3000. Registers: +0x00 `CTRL`, +0x04 `PSC`, +0x08 `ARR` (reset
`0xFFFF_FFFF`), +0x0C `CNT`, +0x10 `SR`, +0x14 `EGR`, +0x18 `CCR`, +0x1C `CAPT`, +0x20 `CAPN`, +0x24 `BURST`, +0x40 to
+0x7C `TABLE[0..15]`.
- `CTRL`: bit 0 `EN`; bits 2:1 `CKSEL`, the source (0 the bench clock, 1 32.768 kHz, 2 48 MHz, 3 the clock block's bus
  clock); bit 3 `TRGEN`, start at the previous timer's update instead of at `EN`; bits 5:4 `CAPSEL` (0 none, 1 each
  match, 2 each edge of the previous timer's output).
- `EN` falling stops the timer, `CNT` holding the count of the source it ran on, also where the same write changes
  `CKSEL`.
- The count rises by one every `PSC`+1 source ticks from the start; at `ARR`+1 an update: `CNT` back to 0, `UIF` set.
  An `ARR` write while `EN` holds 1 takes effect at the next update; while clear, at once. `EGR` bit 0 forces an update
  now without `UIF`, and triggers nothing. Firmware only reads `CNT`.
- A match is `CNT` reaching `CCR` at a tick: `CCIF` set. A `CCR` write at or below `CNT` matches after the next update.
  A `CCR` of 0 never matches.
- A compare write sets `CMPOK` at the third tick of the timer's source after the write (2 to 3 slow cycles on
  32.768 kHz).
- `SR`: bit 0 `UIF`, 1 `CCIF`, 2 `CMPOK`, 8 `OVR`; a read returns them and clears them all; writes do nothing.
- Captures go into a 32-entry FIFO: `CAPT` pops the oldest `CNT` captured (0 when empty), `CAPN` is its count.
- `BURST` n > 0: the timer loads `CCR` from `TABLE[i]` at its start and at each update, `i` from 0, and after n updates
  stops and waits for its next start. Each timer's output is high from each period's start to its match, low after and
  while stopped. `TIM0`'s update is the trigger of `TIM1` and of the converter; `TIM1`'s output is `TIM2`'s input.
- While the clock block's `ENR` bit of a timer is clear, its registers read 0 and ignore writes, and it keeps counting.

### The converter
`ADC` at +0x6000. Registers: +0x00 `CTRL` (bit 0 `EN`; bits 2:1 `MODE`: 0 a `START` write, 1 `TIM0`'s update, 2
back to back; bit 3 `LEVEL`, the input held at `LVL`), +0x04 `START`, +0x08 `DR`, +0x0C `COUNT`, +0x10 `SR`, +0x14
`LVL` (µV).
- A conversion samples the input at its start and pushes its code into a 32-entry ring 3 721 cycles later (42 999
  results /s back to back); the converter drops a start during a conversion and sets `OVR`. `DR` pops (0 when
  empty). When `EN` clears, a conversion in flight still ends into the ring, and no more start.
- The input, unless `LEVEL`: a 64-entry table T in µV, T[j] = 50 000 × j for j < 32 and 50 000 × (64 − j) after, one
  entry per 160 000 cycles, linear between: at τ, j = (τ / 160 000) mod 64 and r = τ mod 160 000, the value is
  T[j] + floor((T[j+1] − T[j]) × r / 160 000), T[64] = T[0]. τ counts from the start of what times the samples:
  `TIM0`'s start in mode 1, the `EN` write otherwise.
- The code: floor(value × 4 096 / 3 300 000), at most 4 095.
- `SR`: bit 0 `EOC` (a code entered the ring), 1 `HALF` (the count reached 16), 2 `FULL` (32), 8 `OVR` (a code into
  a full ring, dropped); a read clears them.

### The clock block
`CLK` at +0x8000. Registers: +0x00 `SRC` (0 48 MHz, 1 120 MHz), +0x04 `DIV`, +0x08 `SR`, +0x0C `ENR` (bit n
`TIMn`'s register interface, reset 0xF).
- The bus clock is every (`DIV`+1)-th tick of the source, counted from reset. A `SRC` or `DIV` write takes effect at
  `TIM3`'s next update, the switch: the bus clock counts the old source's ticks up to the switch's instant and the
  new source's after it, on its grid.
- `SR`: bit 0 `SWF`, set at the switch; bit 1 the source in use; bit 8 `OVR`. A read clears `SWF` and `OVR`.

### Overrun
Each block sets an overrun flag when firmware misses an event: a timer's `UIF` or `CCIF` set again before a read, or a
capture into a full FIFO; a code into a full ring, or a conversion start during one; `SWF` set again before a read, or
an update of a timer on the bus clock while `SWF` holds 1. Each kernel fails its self-check on any `OVR`, on every
platform, sim's included. A rate that misses the budget goes to the human, not into a tolerance
(`FAILED_APPROACHES.md`, "A timer workload that saturates the core").

### Events
An event is a model event the firmware consumes: a wrap (a timer's update, not a forced one), a match, a code, a
capture, a switch. Each model counts them per kind: the C model's `sp_events`, and `BenchMachine::sig_events`, whose
`SigEvents::kinds` lists them in `sp_events`' order. No kernel prints them. A kernel's events are the kinds it
consumes, K1 wraps; K2 matches; K4 codes; K5 captures; K6 switches and wraps. The mix's shares of events come from
QEMU `-icount`: a debug build of the C model prints its counts at a write to `CLK` + 0xFFC, which only the mix's debug
build makes, after its window. Each kernel's events per call are in
[the kernels' README](../../bench/firmware/sigbench/README.md#one-call-of-each-kernel).

## Hand-worked cases
Each starts at reset, the C model at a rate of 1 to 1. `@t W r v` writes v to the register r at the instant t, `@t R r`
reads it. `CTRL` values: 1
`EN` on the bench clock; 3 on 32.768 kHz; 5 on 48 MHz; 7 on the bus clock. `test_sig_peripherals.c` checks each
against the C model, and `sig/tests.rs` against the Rust models.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0, but `TIMn.ARR` `0xFFFF_FFFF`, `CLK.ENR` 0xF |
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
| triggered codes | `@0 W ADC.CTRL 3`, `@0 W TIM0.ARR 7999`, `@0 W TIM0.CTRL 1`, `@11720 R ADC.COUNT`, `@19721 R ADC.COUNT`, `@19721 R ADC.DR` x 2 | 0, 2, 3, 6 |
| back to back | `@0 W ADC.CTRL 5`, `@11162 R ADC.COUNT`, `@11163 R ADC.COUNT`, `@11163 R ADC.DR` x 3 | 2, 3, 0, 1, 2 |
| a held level | `@0 W ADC.LVL 1650000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 2048 |
| a switch | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@50 W CLK.SRC 1`, `@99 R CLK.SR`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 0, 3, 105 (30 ticks at 48 MHz to 100, 75 at 120 MHz after) |
| a gate | `@0 W CLK.ENR 7`, `@0 W TIM3.ARR 5`, `@0 R TIM3.ARR`, `@0 W CLK.ENR 0xF`, `@0 R TIM3.ARR` | 0, `0xFFFF_FFFF` |
| time backwards | `@10 R TIM0.CNT`, `@9 R TIM0.CNT` | 0; `SP_TIME` |
| a divider | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 1`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 1, 45 (30 ticks at 48 MHz to 100, then every second, 15 of 30) |
| a full capture FIFO | `@0 W TIM1.CTRL 0x21`, `@0 W TIM0.ARR 9`, `@0 W TIM0.CCR 5`, `@0 W TIM0.CTRL 1`, `@155 R TIM1.SR`, `@155 R TIM1.CAPN`, `@160 R TIM1.SR`, `@160 R TIM1.CAPN` | 0, 32, `0x100`, 32 (an edge every 5 cycles from 0: the thirty-third at 160) |
| a start during a conversion | `@0 W ADC.CTRL 1`, `@0 W ADC.START 1`, `@100 W ADC.START 1`, `@100 R ADC.SR`, `@3721 R ADC.SR`, `@3721 R ADC.COUNT` | `0x100`, 1, 1 |
| a full ring | `@0 W ADC.CTRL 5`, `@59535 R ADC.SR`, `@59536 R ADC.SR`, `@119071 R ADC.SR`, `@119072 R ADC.SR`, `@122793 R ADC.SR`, `@122793 R ADC.COUNT` | 1, 3, 1, 5, `0x100`, 32 (codes at 3 721 k: the sixteenth at 59 536, the thirty-second at 119 072, the thirty-third dropped) |
| `EN` falling | `@0 W ADC.CTRL 5`, `@100 W ADC.CTRL 0`, `@3720 R ADC.COUNT`, `@3721 R ADC.COUNT`, `@7442 R ADC.COUNT` | 0, 1, 1 |
| the clamp | `@0 W ADC.LVL 3400000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 4095 |
| the falling half | `@0 W ADC.CTRL 1`, `@5122420 W ADC.START 1`, `@5126141 R ADC.DR` | 1984 (τ 32 × 160 000 + 2 420: 1 600 000 + floor(−50 000 × 2 420 / 160 000) = 1 599 243 µV) |
| `SWF` again | `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.SRC 1`, `@150 W CLK.SRC 0`, `@200 R CLK.SR` | `0x101` (switches at 100 and 200) |
| a bus timer's update under `SWF` | `@0 W TIM0.ARR 29`, `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 49`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 0`, `@100 R CLK.SR` | `0x101` (the switch at 50, `TIM0`'s update at 100) |
| a stop on another source | `@0 W TIM0.CTRL 5`, `@100 W TIM0.CTRL 0`, `@200 R TIM0.CNT`, `@300 W TIM0.CTRL 3`, `@14649 W TIM0.CTRL 0`, `@20000 R TIM0.CNT` | 30, 3 (the counts of 48 MHz to 100 and of 32.768 kHz to 14 649) |
| no trigger at a forced update | `@0 W TIM1.CTRL 9`, `@0 W TIM0.CTRL 1`, `@50 W TIM0.EGR 1`, `@60 R TIM1.CNT` | 0 (no trigger) |
| the removed blocks | `@0 R` and `@0 W` offsets in +0x4000, +0x5000, and +0x7000 | each a bus error (`SP_UNMAPPED`) |

The chain: `TIM1` starts at `TIM0`'s update at 1000, 48 MHz count 300; its match at 330 (instant 1100), its update at
380 (1267), the next match at 440 (1467), its update at 460 (1534), where its burst ends. The codes: sample k at
8 000 k is 2 500 k µV, code floor(k × 3.103); back to back, sample k at 3 721 k is 0, 1 162, and 2 325 µV.

## What a kernel prints
A kernel prints only values fixed by the models' own instants: captures, codes, counts at model events. A kernel
checks a value it reads at an instant the firmware picks, and never prints it.
- **K1** prints its wraps and the sum of its periods in ticks; it reads its 64-bit time (value, flag, value) at its own
  instant and checks it against them.
- **K2** prints the captures of its matches, which equal its deadlines, and the order its nodes ran; a deadline is a
  count from the timer's start, and a compare written behind the count (read before the write) fails the self-check.
  It checks `CMPOK`'s delay, 2 to 3 slow cycles.
- **K4** prints the codes of the triggered and back-to-back phases, whose samples lie at fixed counts from their phase's
  start, and of the software phase, which converts a held level.
- **K5** prints the widths of its captures, which equal the table; never an absolute capture, which depends on when
  `TIM2` started.
- **K6** prints its switches and `TIM0`'s wraps between `TIM3`'s updates: a switch happens at `TIM3`'s update, and the
  kernel writes `TIM0`'s new `ARR` before reading `SWF`, so a late write is `CLK`'s `OVR`. The clock block changes
  only its timers' rates, and the core runs at 160 MHz on every platform, so K6's lines don't depend on the core's
  clock.

## The models in sim
- **One block, one model, one target.** Each block is a model with a 4 KB target at its offset from
  `SIG_PERIPHERALS`, since a connection names its producer and consumer by target base and a slot belongs to one
  model. `Chip::MODELS` holds the four timers and the converter; `CLK` acts only in callbacks and reactions and has
  no slot. The offsets with no block hold no target, so the route answers a bus fault there, as `SP_UNMAPPED`.
- **The bench grid.** Every instant a model keeps is a `BenchCycle`, the bench cycles since reset, whose instant is
  its count × 6 250 ps; a model sets a slot only from one, so every instant a model wakes at is a bench edge
  (`on-the-bench-grid`, carried by the type). An access of the 160 MHz core is a bench edge, and `BenchCycle::of`
  takes its instant exactly. A model event at a source's edge takes effect at the bench clock's first edge at or
  after it. A count of a clock at a bench edge is the C model's count: `sim::time`'s `edges_through` equals
  floor(t × p / q) at every bench instant, which `sim`'s exact-clock test checks.
- **The fixed clocks**, the bench clock, 32.768 kHz, 48 MHz, and 120 MHz, are `const` `Clock`s anchored at 0 in `sig`
  (`BENCH`, `KHZ32`, `MHZ48`, `MHZ120`), never signals.
- **A timer** keeps one `Edges` of its source from its start, so `CNT` at `t` is the count less the period's base
  over `PSC`+1. Its next event, the match at `CCR` or the update at `ARR`+1, is the bench edge of its tick, in its
  slot; the wake-up fires the events due and sets the next. A switch of the bus clock reaches a timer on it as a
  `Change<Clock>` (`Timer::on_bus`). `CMPOK` is the one event with no wake-up: only `SR`'s read sees it, so the timer
  keeps up to four instants, each the source's third edge after a compare write, computed at the write with the clock
  then (`FAILED_APPROACHES.md`, "A lazy value converted at read time with the current clock"), and settles them at
  that read.
- **The converter** wakes at each conversion's end, 3 721 bench edges after its start, pushes the code, and starts the
  next one back to back; its input's time τ counts from `TIM0`'s start, the change of its `origin` input (mode 1), or
  the `EN` write.
- **The clock block** holds the bus clock as an `Output<Clock>`: the 48 MHz or 120 MHz source `divided` by `DIV`+1 at
  phase 0, so its edges are every (`DIV`+1)-th source edge from reset. Its switch is its reaction to `TIM3`'s update.
- **The events:** the models count each kind as `sp_events` counts them (`SigEvents`).
- **The core** runs on the bench machine's 160 MHz clock input in every kernel; no connection reaches it.

### The connections
`Chip::CONNECTIONS` holds 21, in the order of their producers' bases; a reaction acts as the C model acts inside the
source event, at its instant.

| Producer's output | Consumer's input | Type | The consumer's reaction |
|---|---|---|---|
| `TIM0`..`TIM2` `update` | `TIM1`..`TIM3` `trigger` | `Pulses` | `EN` and `TRGEN`: a start; with `CAPSEL` 2, in a wake-up at the instant ([Two changes in one wave](#two-changes-in-one-wave)) |
| `TIM0` `update` | `ADC` `trigger` | `Pulses` | `EN` and mode 1: a conversion |
| `TIM0` `start` | `ADC` `origin` | `Pulses` | none: mode 1's τ counts from the input's last change |
| `TIM0`..`TIM2` `output` | `TIM1`..`TIM3` `edge` | `Level` | counting with `CAPSEL` 2: a capture of `CNT` |
| `TIM0`..`TIM3` `bus_update` | `CLK` `bus_updates` | `Pulses` | `SWF` set before the instant: `OVR` |
| `TIM3` `update` | `CLK` `switch` | `Pulses` | a write pending: the switch, `SWF`, the bus clock set |
| `CLK` `bus` | `TIM0`..`TIM3` `bus` | `Clock` | on `CKSEL` 3: the edges after the switch on the new clock, the slot again |
| `CLK` `enr_out[n]` | `TIMn` `gate` | `Level` | none: the timer's callbacks read the input |

A timer pulses `bus_update` at an update only while `CKSEL` is 3.

### Two changes in one wave
A consumer that takes two changes in one wave takes them in the list's order, which `reactions-are-local`
([signals](signals.md#invariants-not-enforced-by-types)) makes invisible only where its reactions commute. The C
model fires one event at a time in a fixed order, so two of its rules hear the order; the Rust models state each so
that its result is the same in either order:
- **`CLK`'s bus update and switch at one instant.** When `TIM3` runs on the bus clock, its update pulses `bus_update`
  and `update` in one wave. The C model checks `OVR` before the switch, and fires `TIM0` to `TIM3` in order at one
  instant, so a bus timer's update sees `SWF` from before the instant. The rule: a bus update at `t` sets `OVR` only
  where `SWF` rose before `t`; `CLK` keeps the instant of its last switch, and a switch at `t` doesn't count.
- **A trigger and an edge at one instant.** A timer with `TRGEN` and `CAPSEL` 2 gets both at the previous timer's
  update: the previous timer's output rises at its period's start, and the same update triggers the start. The C
  model captures before the restart. The rule: an edge at `t` captures the count of the run before a trigger's start
  at `t`, and nothing where the timer stood still. Such a timer takes a trigger by setting its slot to `t`, as a
  reaction may ([`wake-not-before-now`](agenda.md#invariants-not-enforced-by-types)), and starts in that wake-up,
  after the wave: every edge of the wave sees the run before the start, and an access at `t` sees the started run,
  since the bus wakes the due models before a callback. Every other timer starts in the reaction.

### The registers
Every register is a callback, both ways: each `sig` target's view backs no bytes and has one callback range over its
4 KB. The model's fields are the one source of truth: a read computes its value from them at its instant, and the
reset values are the fields' initial values. No wake-up or reaction stores a byte, so none answers a recorded change
for the core to test, and `Bus::<BenchMachine>::READS_CHANGE` stays false. While `ENR`'s bit of a timer is clear, its
`gate` input is low, and its callbacks answer 0 and act on nothing. A byte or a halfword access is a bus fault, as
`membench`'s blocks answer and as QEMU's device takes only words.

## Tests
- **The hand-worked cases:** `test_sig_peripherals.c`, run by `./x test-tools tools/bench`, against the C model,
  `sp_events` after the wrap and chain cases among them; each a unit test in `sig/tests.rs` through a
  `Bus<BenchMachine>` that wakes to each row's instant before its access, as `Core::wake` does. "time backwards" has
  no bus form, since sim's time never runs back; "the removed blocks" is the route's bus fault.
- **The rate:** `test_sig_peripherals.c`, at 7 cycles per 4 instructions: the instants 0, 1, 3, and 4 are the cycles 0,
  1, 5, and 7; `sp_reset` keeps the rate, `sp_rate` refuses a 0, and the model holds a count past 64 bits.
  `tools/bench/test_rates.py`
  checks the rate in an adapter's command and in a reference entry's key, and that `rates.py` passes only the table it
  counted; `rates.rs` of the benchmark tests holds the committed table current.
- **The order-free rules:** each case on `BenchMachine` and on a test chip of the same state, targets, and models
  with the connections in the reverse order (`Swapped`), every read equal.
- **The differential traces:** `tools/bench/peripherals/sig_traces.c` includes the C model and prints seeded traces of
  accesses at bench instants over the kernels' configurations, each read's value and the event counts at the end;
  `tools/bench/test_sig_traces.py` checks that `crates/sim-model-bench/tests/data/sig-traces.txt` is its output, and
  a unit test replays each trace on the Rust models, every read and count compared. The traces leave out the
  [open rules](#limits): the driver writes no `CTRL` that changes `CKSEL` or `TRGEN` while `EN` holds 1, and drops a
  trace in which a trigger restarts a timer at the instant of that timer's own event.
- **The narrow accesses:** a byte and a halfword read and write at each block, each a bus fault.
- **The events:** the benchmark tests' whole runs compare each kernel's events with its events per call.
- **No allocation:** a small Thumb program on a `CortexM<BenchMachine>` that does each kernel's work in a loop, run
  once to warm, then counted at 0. The benchmark binary can't count: it doesn't link the counting allocator.
- **The kernels:** every `sigbench` ELF is an entry of the [benchmark tests](benchmarks.md#the-benchmark-tests), its
  lines of `bench/firmware/sigbench/expected.txt` the oracle the competitors agreed on.

## Invariants not enforced by types
- **`reactions-are-local`** ([signals](signals.md#invariants-not-enforced-by-types)), at the two consumers that take
  two changes in one wave. Exit: a breach makes a wave's result depend on the list's order. Tests: each rule's case
  on `Swapped`.
- **`wake-not-before-now`** ([the agenda](agenda.md#invariants-not-enforced-by-types)): a callback's start, compare,
  or conversion sets its slot after the callback's instant, since each falls a bench edge or more after it; a
  trigger's reaction sets its slot at its instant. Exit: sim's debug assertion in the leaf after each callback.

The type `BenchCycle` carries `on-the-bench-grid`, and an access's instant comes in order by `changes-in-order`
([signals](signals.md#invariants-not-enforced-by-types)); the models add no debug assertion of their own.

## Limits
Two rules no kernel reaches stay open, in both models:
- A `CTRL` write that changes `CKSEL` or `TRGEN` while `EN` holds 1 stops and restarts in one operation in the C model,
  two edges that sim's `Level` delivers as none.
- A trigger that restarts a counting timer at the instant of its own event: the C model drops it by its fixed order
  (converter, `TIM0` to `TIM3`), and sim fires it, since the wake-ups of an instant come before its waves.

The C model and the Rust models are two models of one behavior; the competitors share the C model, so their agreement
checks the adapters and the firmware, and the Rust models are the independent check. A difference goes to the rule
here, not to a test's edit.

The rates leave two gaps:
- **In the mix, only the window holds sim's instructions.** It runs at one rate, its window's average of 1.680, while
  its kernels' own rates are 1.25 to 1.86: on a competitor an event of K4 holds 0.74 of sim's instructions and one of
  K6 1.11, on 3.4 % and 11.8 % of the mix's guest time.
- **A changed cost that moves no cycle of a window** leaves the table's instructions stale, and no test shows it: a
  timer's event ends the window, not the count of polls before it.

## Decisions
- The bench blocks take each access's instant from the guest's time. Why: firmware then does like work per event on
  every platform, so the wall-time comparison is fair. So only QEMU `-icount` and Renode run `sigbench`.
- A competitor's bench clock advances by sim's cycles per instruction of the ELF, not by a cycle per instruction. Why:
  at one cycle each, a competitor executes 1.25 to 1.86 times sim's instructions in a window, and the wall-time
  comparison counts that as sim's speed.
- One rate per ELF, the mix's too. Why: a rate per kernel inside the mix needs a word that the firmware writes to the
  bench blocks, on sim too.
- The count of sim's instructions is an example of its own, not a mode of the runner `bench`. Why: `./x bench-reference`
  times that runner, and its binary is in every key of sim's entries.
- A C model file and a window of their own, beside `membench`'s. Why: nothing of `membench` changes.
- Renode runs `sigbench` at its default block size with the block-start instruction count; QEMU `-icount` is the exact
  oracle. Why: exact instants need block size 1, which slows Renode 1.46 times, and the speed comparison needs only
  like work per event.
- `membench-registers` keeps its access count beside `sigbench`'s guest time. Why: the access count is the behavior
  of `membench`'s test models, not a mechanism of the framework; moving it would change `membench`'s lines and its
  competitors.
- One QEMU device, `bench-peripherals`, over both windows; without `-icount` the `sig` window answers a bus error, and
  `./x bench-reference` checks that once per command, never a tool test. Why: both competitors, QEMU and
  Renode, then have one shape, and no tool test runs a competitor.
- Only kernels whose signals are internal to the chip; K3 `serial` and K5's key matrix wait for the
  [external connections](../planned/external-connections.md). Why: a line between two serial ports and a pin input are
  external connections, a concern of their own.
- No bench machine of its own: `BenchMachine` holds `membench`'s and `sigbench`'s blocks. Why: a separate machine would
  hide a change's cost on the other benchmarks, which the speed check shows on a shared one.
- The core at 160 MHz in every kernel. Why: a core cycle is then a bench cycle, so one rate per ELF turns a
  competitor's instructions into bench cycles; the `clock_input.rs` tests of `sim-model-cortex-m` cover a core clock
  switch's correctness.
- Every register a callback, the fields the one source of truth, in place of mirror bytes. Why: mirror bytes turned
  `READS_CHANGE` on for the shared machine, changing `membench`'s generated code, wrote each fact twice, and left the
  reset bytes out of the view.
- A stop that also changes `CKSEL` holds the count of the source the timer ran on, in both models. Why: the other
  reading mixed the new source's count with the old one's base.
- The fixed clocks as `const`s of `sig`, not signals. Why: they never change, and 12 connections more would carry
  nothing.
- A differential test of seeded traces from a C driver, replayed on the Rust models. Why: the hand-worked cases cover
  each rule once; the traces cover the kernels' configurations, and the committed file keeps the Rust test free of a
  C build.
- The open rules stay open and out of the traces. Why: no kernel reaches them, and Rust models that followed the C
  model's fixed order would hear the order within a wave.
