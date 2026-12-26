# The bench board

Crates: `sim-model-bench`
Read first: [benchmarks](benchmarks.md), [signals](signals.md), [the agenda](agenda.md)

The bench board is the test hardware of the one bench machine, on which every benchmark runs: a window of slots, a
[bench peripheral](bench-peripherals.md) in each that isn't empty, one clock, and the connections between them. The
peripherals belong to the board and not to a benchmark: any benchmark may use any of them, and
[bench-peripherals.md](bench-peripherals.md) has a section for each, with its registers, its rules, and its hand-worked
cases. Two models implement one specification: a C model that the competitors all call, and Rust models on sim's bench
machine. One clock serves the board, the bench clock, on which each access takes its instant from [the guest's
time](#the-guests-time); sim builds it on its clocks, signals, and agenda. The competitors agree on every line the
kernels print, and sim prints the same lines. A window of a benchmark holds the same instructions on every simulator
([the guest's time](#the-guests-time)), so the wall-time comparison compares like work.

```text
 firmware ──► a word access in 0x4040_0000 .. 0x4041_FFFF, 32 slots of 4 KB
     │
     ├──► QEMU -icount: qemu-bench-peripherals.c (instant: virtual ns) ─────────────────┐
     ├──► Renode: BenchPeripherals.cs, P/Invoke (instant: ExecutedInstructions) ────────┤
     │                                                                                  ▼
     │      bench_board.c: instant x rate = bench cycle t ──► events up to t fire ──► the slot's read or write at t
     │                     (the ELF's rate: bench/rates.toml)   next, fire: in time order    │
     │                                                                                       ▼
     │            flag.c  counter.c  fifo.c  port.c (2)  timer.c (4)  converter.c  clock_block.c
     │
     └──► sim: BenchMachine, a target per peripheral ──► BenchFlag, BenchCounter, BenchFifo, BenchPort x 2,
                                                         Timer x 4, Converter, ClockBlock (board.rs)
                                                          │ outputs set
                                                          ▼
                                            waves along the chip's 21 connections; slots in the agenda
```

## Concepts
- **The bench machine:** `sim-model-bench`'s `BenchMachine`: the memories of the CPU-only machine, the dummy windows of
  the STM32U585's peripherals, and the bench window. QEMU and Renode present the window to every benchmark; plain QEMU
  answers it with a bus error, and Unicorn has none ([the guest's time](#the-guests-time)). Flash and SRAM stay each
  board's: the platform layers place them, and no benchmark's output depends on them.
- **The bench window:** 32 slots of 4 KB at the fixed base `0x4040_0000`, to `0x4041_FFFF`, where no platform has
  anything, neither QEMU's `mps2-an505`, Renode's STM32L552, nor sim's bench machine. Each peripheral fills a slot. An
  access to an empty slot is a bus error. A narrower access than a word is a bus error on QEMU and sim, and Renode
  ignores it; no kernel makes either.

  | Slot | Peripheral | Offset from the base |
  |---|---|---|
  | 0 | `BenchFlag` | +0x0000 |
  | 1 | `BenchCounter` | +0x1000 |
  | 2 | `BenchFifo` | +0x2000 |
  | 3, 4 | `BenchPort`, twice | +0x3000, +0x4000 |
  | 5 to 8 | the timers `TIM0` to `TIM3` | +0x5000 to +0x8000 |
  | 9 | the converter, `ADC` | +0x9000 |
  | 10 | the clock block, `CLK` | +0xA000 |
  | 11 to 31 | none | +0xB000 to +0x1F000 |

- **The firmware's view:** `bench/firmware/common/bench_regs.h` names the base as the constant `BENCH_PERIPHERALS` and
  each peripheral as a `volatile` register struct at its slot (`BFLAG`, `BCOUNTER`, `BFIFO`, `BPORT0`, `BPORT1`, `TIM0`
  to `TIM3`, `ADC`, `CLK`). No linker symbol and no adapter carries the base, so a kernel is the same instructions on
  every platform. Each register is a `volatile uint32_t`, so each access in the source is one word `LDR` or `STR`.
- **The bench clock:** 160 MHz, a period of 6 250 ps; the time of the board is its cycles since reset.

## The guest's time
The time of the board is the guest's. The bench clock is sim's clock of a
window (`common.CLOCK_HZ`), and its cycles fix a window's length. sim's cost table charges a load 2 cycles and a taken
branch 3, so sim executes fewer instructions than cycles. A competitor counts instructions, so its bench clock advances
by the ELF's rate, sim's cycles per instruction of that ELF's window, 1.25 to 1.86. A window then holds sim's
instructions on each competitor within 1 %; K1's 1 ms period, 160 000 cycles, is about 95 000 instructions of polling
and handling on every simulator.
- **The rates' table,** `bench/rates.toml`, holds per ELF of `membench-registers` and `sigbench`
  (`build.BENCH_BOARD`) its hash, as `bench/numbers.toml` does, and sim's cycles and instructions between the triggers,
  both of the gate's build: a kernel's calls are alike, so its rate holds at every scale. `uv run --no-project python -I
  tools/bench/rates.py --write` writes it, and without `--write` compares it.
- **The count:** the example `instructions` of `sim-model-bench` runs the window in runs of one clock period, each one
  instruction, since every cost is a cycle at least.
- **The table stays current** by a benchmark test (`rates.rs`): the table names each `membench-registers` and `sigbench`
  ELF of the list and no other, each with its hash in `[elfs]` and with the cycles of its stored window. A changed
  kernel or a changed cost fails it until `rates.py --write` runs.
- **The C model** brings an access after n instructions to the bench cycle floor(n × cycles / instructions), held at
  the largest 64-bit value. The rate is 1 to 1 until `bench_board_rate` sets it, and `bench_board_reset` keeps it, since
  QEMU resets the machine once after it makes the device.
- **The adapters** pass an ELF's rate (`build.bench_rate`) to QEMU's device as the properties `cycles` and
  `instructions`, and to Renode's peripheral as the constructor's parameters of the same names. Every other ELF runs
  without them, at 1 to 1. A reference entry's key holds the rate it ran at.
- **QEMU** at `-icount shift=0`: each instruction is 1 ns of virtual time. The device reads the virtual clock at each
  access, less its value at the device's reset, as instructions. Under `-icount` an I/O access ends its translation
  block, so the clock is exact at it. QEMU `-icount` is the checksum oracle.
- **Renode** at its default block size: the peripheral reads `cpu.ExecutedInstructions` at each access, the count at
  the start of the access's translation block, short of the exact instant by the instructions before the access in
  its block, a few tens, and by up to 1.86 times as many bench cycles. That error changes the work per event by well
  under 1 %, and a kernel prints only values its models fix at their own instants
  ([What a kernel prints](benchmarks.md#what-a-kernel-prints)), so its lines equal QEMU's. A kernel whose lines differ
  on Renode prints a value the firmware's timing decides, a defect of the kernel.
- **sim:** the bench machine's core runs at 160 MHz in every kernel; an access's instant is a bench edge.
- **Plain QEMU** sees host time, and Unicorn has no instant without a hook per instruction, so neither runs
  `membench-registers` or `sigbench` (`reference.simulators_of`). Without `-icount`, QEMU's device answers every access
  to the window with a bus error. `./x bench-reference` checks that once per command, before any run
  (`reference.sig_guard`): one call of K1 built for the AN505 must stop at its first access to the window, with no
  output.

A kernel's checksum is in the bench clock's units, so the same on every platform and at every rate; the instructions
between two events can differ, never a printed value (`FAILED_APPROACHES.md`, "A per-timer event-count tolerance from
one simulator").

## Time and clocks
- **The bench clock:** 160 MHz; an instant is its cycles since reset, from 0.
- **Each clock is an exact ratio p/q of the bench clock**, ticks per bench cycle, anchored at reset: its count at the
  instant t is floor(t × p / q), so its k-th tick is at ceil(k × q / p). The clocks: the bench clock 1/1; 32.768 kHz
  16/78125 (a tick every 4 882.8125 cycles); 48 MHz 3/10; 120 MHz 3/4.
- **DShot600's bit** is a count of a clock, as firmware writes it: 80 ticks of 48 MHz, exactly 1/600 000 s.
- **A start or a switch keeps a source's grid:** a timer started at s counts the ticks of its anchored source after s,
  floor(t × p / q) − floor(s × p / q); a switch selects another anchored source, whose next tick is on its own grid
  (`FAILED_APPROACHES.md`, its entry on a clock mux over helper forms with no anchor).
- **One instant, in order:** a model event at the instant t is visible to an access at t; accesses at one instant act
  in their order; a trigger between peripherals acts at its source event's instant.

## The competitors' model
The C model is `tools/bench/peripherals/bench_board.h` and the files behind it, without dependencies: one state, the
board's, one window, and a file per peripheral.

### Its interface for a host
- `bench_board_create` makes the board at reset; `bench_board_reset` puts it back at reset in place, its time at 0 and
  its rate kept (a simulator's reset of the machine); `bench_board_rate` sets [the rate](#the-guests-time), and refuses
  a 0 with `BENCH_BOARD_RATE`.
- `bench_board_read` and `bench_board_write` take a word's offset from the base and the access's instant in
  instructions. They return 0; `BENCH_BOARD_UNMAPPED` for an offset that isn't a word's or lies in an empty slot; or
  `BENCH_BOARD_TIME` for an instant in an earlier bench cycle than the previous access's, to any slot. A refused access
  changes nothing.
- `bench_board_events` counts the [events](#events) per kind.

### A peripheral of it
A peripheral is a `struct peripheral` of five functions and a state in `struct bench_board`. `bench_board.c` alone turns
an instant into a bench cycle, orders the events, and finds the slot; a peripheral sees bench cycles only.

| Function | Does |
|---|---|
| `reset` | puts the state at reset |
| `read`, `write` | a register's access at the bench cycle t, up to which every event has fired |
| `next` | the cycle of the peripheral's next event |
| `fire` | that event |

- **A peripheral without an event of its own** has no `next` and no `fire`: a value that depends on time is a function
  of t. So are `BenchFlag`'s and `BenchCounter`'s, nothing of `BenchFifo` and `BenchPort` depends on time, and the clock
  block acts inside `TIM3`'s update.
- **The slots** are one table: per slot the peripheral, its state, and its place in the order of events at one instant,
  the converter's before those of `TIM0` to `TIM3`.
- **One kept event:** the board keeps the earliest event. An access compares its cycle with that one, and the board asks
  every `next` again only after each event it fires and after a write to a peripheral that has a `next`. A read moves no
  event, and neither does a write to a peripheral without a `next`, a rule for every peripheral: `test_events.c` checks
  it, on a build that asks after every write (`BENCH_BOARD_CHECK`).
- **What one peripheral does to another** is a function of `bench_board_internal.h`: a trigger or an edge of a timer, a
  trigger or the origin of the converter, the clock block's switch and overrun, the bus clock's count and time, and a
  timer's gate. No peripheral writes the fields of another.
- **Names:** every external name begins `bench_board_`, since the model links into QEMU, which has global names of its
  own.

A peripheral joins the board by its file, its state, and its slot's line in the table, and its file joins `MODEL` of
`tools/tool/qemu.py`, the one list from which QEMU's build, the library, Renode's key, and the C tests take the model.

## The hosts
- **QEMU:** `tools/bench/peripherals/qemu-bench-peripherals.c`, GPL-2.0-or-later as QEMU's files, a `TYPE_DEVICE`
  without a bus named `bench-peripherals`, which `-device bench-peripherals` adds to `mps2-an505` with no board change.
  Its `realize` maps one region over the window; it takes aligned 4-byte accesses only, passes them to the board, and
  puts the board back at reset with the machine. An access the board refuses, and every access without `-icount`, is
  `MEMTX_DECODE_ERROR`: the core takes a BusFault, escalated to HardFault, which the trigger handler reports as a
  failure. `tools/tool/qemu.py` copies the device and the C model into the source's `hw/misc/`, lists them in its
  `meson.build`, and installs into a tree keyed by their hash, `native/qemu-<version>-bench-<hash>`, so a worktree with
  another device builds its own beside it. Without `-device` the binary behaves as the archive's, so the ISA vectors'
  QEMU oracle stays as it was.
- **Renode:** `tools/bench/peripherals/BenchPeripherals.cs`, one `IDoubleWordPeripheral` over the window that holds no
  behavior: its constructor calls `bench_board_create` and `bench_board_rate` through P/Invoke, its `Reset` calls
  `bench_board_reset`, and `ReadDoubleWord` and `WriteDoubleWord` pass their offset and instant to the board. The
  library `libbench_peripherals.so` (`tools/tool/bench_peripherals.py`) holds the C model, built with the host's `cc`
  into a directory keyed by its hash; `tools/bench/sims/renode.py` puts it on the library path, includes the `.cs` in
  each run's `.resc`, adds the peripheral at the base, and hashes the `.cs`, the model, and the library into its key. A
  refused access logs an error and pauses the machine, so the run never reaches `BKPT #0` and fails. Renode ignores a
  narrower access, which never reaches a double-word peripheral.
- **Unicorn:** `tools/bench/unicorn/run.c` maps no bench window: an access there finds no memory and ends the run.

## The models in sim
`sim-model-bench`'s module `board` has a module per peripheral: `BenchFlag`, `BenchCounter`, `BenchFifo`, `BenchPort`,
`Timer`, `Converter`, and `ClockBlock`, each a `MemoryView` with a 4 KB target of `BenchMachine`. They have the C
model's form in sim's terms, and no mechanism of their own:

| Part | C model | sim |
|---|---|---|
| reads and writes at t | `read`, `write` | the peripheral's `MemoryView` |
| the next event | `next`, `fire` | its slot in the agenda, `View::wake_at`, and its wake-up |
| an effect on another | a function between files | an `Output`, a connection, a reaction |

In sim `BenchFlag` and `BenchCounter` count t from the core's cycle ([a count at an
access](signals.md#a-count-at-an-access)). The models' design is in the rustdoc of the private modules `board` and
`machine`.

## Overrun
The timers, the converter, and the clock block each set an overrun flag when firmware misses an event: a timer's `UIF`
or `CCIF` set again before a read, or a capture into a full FIFO; a code into a full ring, or a conversion start during
one; `SWF` set again before a read, or an update of a timer on the bus clock while `SWF` holds 1. Each kernel fails its
self-check on any `OVR`, on every platform, sim's included. A rate that misses the budget goes to the human, not into a
tolerance (`FAILED_APPROACHES.md`, "A timer workload that saturates the core").

## Events
An event is a model event the firmware consumes: a wrap (a timer's update, not a forced one), a match, a code, a
capture, a switch. Each model counts them per kind: the C model's `bench_board_events`, and `BenchMachine::events`,
whose `BoardEvents::kinds` lists them in the C model's order. No kernel prints them. A kernel's events are the kinds it
consumes, K1 wraps; K2 matches; K4 codes; K5 captures; K6 switches and wraps. The mix's shares of events come from QEMU
`-icount`: a debug build of the C model (`BENCH_BOARD_PRINT_EVENTS`) prints its counts at a write to `CLK` + 0xFFC,
which only the mix's debug build makes, after its window. Each kernel's events per call are in [the kernels'
README](../../bench/firmware/sigbench/README.md#one-call-of-each-kernel).

## The connections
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

## Two changes in one wave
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

## The window's hand-worked cases
The cases that belong to no one peripheral, in [the notation of the others](bench-peripherals.md#the-hand-worked-cases);
a register is `FLAG`, `CTR`, `FIFO`, `PORT`, `PORT2`, `TIM0`, `ADC`, or `CLK` and its name, `R16` reads a halfword, and
`+0x...` is an offset from the base. `test_window.c` checks them against the C model, and `board/tests.rs` against the
Rust models.

| Case | Accesses, in order | Reads |
|---|---|---|
| faults and offsets with no register | `@0 R +0xF000`, `@0 R +0x1F000`, `@0 R16 +0x1010`, `@0 R +0x0014`, `@1 W +0x0FFC 5`, `@2 R CTR.UP` | the first three a bus error; 0, 2 |
| the empty slots | `@0 R` and `@0 W` offsets in the slots 15, 16, 18, and 31 | each a bus error (`BENCH_BOARD_UNMAPPED`) |
| one clock for every peripheral | `@0 W FLAG.DELAY 2`, `@1 W FLAG.START 0`, `@2 R PORT.OUT`, `@3 R PORT2.OUT`, `@4 R FLAG.STATUS` | 0, 0, `0xFF01` |
| time that passes without an access | `@0 W FLAG.DELAY 100`, `@10 W FLAG.START 0`, `@109 R FLAG.STATUS`, `@110 R FLAG.STATUS`, `@199 W CTR.RELOAD 9`, `@200 W CTR.CTRL 1`, `@1205 R CTR.VALUE`, `@1205 R CTR.STATUS`, `@1209 R CTR.STATUS`, `@1210 R CTR.STATUS`, `@5000 R CTR.UP` | 0, `0xFF01`, 4, 1, 0, 1, 5000 |
| two accesses at one instant | `@5 W FLAG.START 0`, `@5 R FLAG.STATUS`, `@5 W CTR.RELOAD 2`, `@5 W CTR.CTRL 1`, `@5 R CTR.VALUE`, `@8 R CTR.VALUE`, `@8 R CTR.STATUS` x 2, `@8 R CTR.UP` x 2, `@8 W FIFO.CTRL 0x10`, `@8 R FIFO.RX` x 2 | `0xFF01`, 2, 2, 1, 0, 8, 8, 0, 1 |
| time backwards | `@10 R CTR.UP`, `@9 R` a register of `CTR`, `FLAG`, `FIFO`, and `PORT`, `@10 R CTR.UP` | 10, `BENCH_BOARD_TIME` each, 10 |
| time backwards at a timer | `@10 R TIM0.CNT`, `@9 R TIM0.CNT` | 0; `BENCH_BOARD_TIME` |
| time backwards at another slot | `@10 R CTR.UP`, `@9 R` a register of `TIM0`, `ADC`, and `CLK`, `@12 R TIM0.CNT`, `@11 R` a register of `CTR` and `PORT2`, `@12 R CTR.UP` | 10, `BENCH_BOARD_TIME` each, 0, `BENCH_BOARD_TIME` each, 12 |

The C test takes no `R16` access, since `bench_board_read` has no width and each host refuses a narrower access. The
Rust tests have no form of time backwards, since sim's time never runs back. Beyond the table, the C test checks the end
of the filled slots, unaligned offsets, a write to an empty slot, and `bench_board_reset`.

## Tests
- **The hand-worked cases:** `tools/bench/peripherals/test_*.c`, a file per peripheral, `test_window.c`, `test_rate.c`,
  and `test_events.c`, each compiled with the host's `cc` and run by `tools/bench/test_peripherals.py` in `./x
  test-tools tools/bench`, `bench_board_events` after the wrap, chain, code, and switch cases among them; the same cases
  as unit tests in `sim-model-bench`'s `board/tests/`. A wrong rule in the C model would pass every competitor alike.
- **The rate:** `test_rate.c`, at 7 cycles per 4 instructions: the instants 0, 1, 3, and 4 are the cycles 0, 1, 5, and
  7; `bench_board_reset` keeps the rate, `bench_board_rate` refuses a 0, and the board holds a count past 64 bits.
  `tools/bench/test_rates.py` checks the rate in an adapter's command and in a reference entry's key, and that
  `rates.py` passes only the table it counted; `rates.rs` of the benchmark tests holds the committed table current.
- **The differential traces:** `tools/bench/peripherals/sig_traces.c` includes the C model's files and prints seeded
  traces of accesses at bench instants over the kernels' configurations, each read's value and the event counts at the
  end; `tools/bench/test_sig_traces.py` checks that `crates/sim-model-bench/tests/data/sig-traces.txt` is its output,
  and a unit test replays each trace on the Rust models, every read and count compared. The traces leave out the [open
  rules](#limits): the driver writes no `CTRL` that changes `CKSEL` or `TRGEN` while `EN` holds 1, and drops a trace in
  which a trigger restarts a timer at the instant of that timer's own event.
- **The kernels:** every `membench-registers` and `sigbench` ELF is an entry of the [benchmark
  tests](benchmarks.md#the-benchmark-tests), its lines of `bench/firmware/membench/expected.txt` or of
  `bench/firmware/sigbench/expected.txt` the oracle the competitors agreed on; `tools/bench/test_membench.py`'s
  `MembenchRegistersTest` checks that every kernel of the part has its ELF, the mix's line order, and that a line
  changed by one bit fails.
- **QEMU's tree:** `tools/tool/test_qemu.py` checks that another device or model has another tree, and that the build
  installs into the tree the adapters run.

## Limits
- No interrupt line, no wire, no DMA request, no FIFO source: the bench peripherals store `IE`, `SRC`, `DMAEN`,
  `WIRE`, and `PERIOD`, which act on nothing, and the pins of a `BenchPort` reach no other model. The board they
  belong to is a [planned](../planned/bench-board.md) design.
- An unaligned offset is `BENCH_BOARD_UNMAPPED` in the C model and UNALIGNED in sim, a fault either way; no kernel makes
  one.
- Two rules of the timers that no kernel reaches stay open, in both models:
  - A `CTRL` write that changes `CKSEL` or `TRGEN` while `EN` holds 1 stops and restarts in one operation in the C
    model, two edges that sim's `Level` delivers as none.
  - A trigger that restarts a counting timer at the instant of its own event: the C model drops it by its fixed order
    (converter, `TIM0` to `TIM3`), and sim fires it, since the wake-ups of an instant come before its waves.
- The C model and the Rust models are two models of one behavior; the competitors share the C model, so their agreement
  checks the adapters and the firmware, and the Rust models are the independent check. For `BenchFlag`, `BenchCounter`,
  `BenchFifo`, and `BenchPort`, which the traces don't reach, the hand-worked cases and the checksums are the only
  checks of agreement, the checksums only on what the kernels reach. A difference goes to the rule here, not to a test's
  edit.
- The rates of the bench clock leave two gaps:
  - **In a mix, only the window holds sim's instructions.** `sigbench`'s runs at one rate, its window's average of
    1.680, while its kernels' own rates are 1.25 to 1.86: on a competitor an event of K4 holds 0.74 of sim's
    instructions and one of K6 1.11, on 3.4 % and 11.8 % of the mix's guest time. So does `membench-registers`' mix, at
    1.543 for kernels of 1.32 to 1.69.
  - **A changed cost that moves no cycle of a window** leaves the table's instructions stale, and no test shows it: a
    timer's event ends the window, not the count of polls before it.

## Decisions
- One bench machine with every bench peripheral for every benchmark, in sim and on the competitors, and no list of
  peripherals per benchmark. Why: a peripheral can serve several benchmarks, and a benchmark on a machine of its own
  hides what a change costs the others, which the speed check shows on a shared one; the bench machine's real route over
  many windows is a cost the CPU-only machine hid.
- One window of contiguous slots. Why: a later peripheral moves no other, so it changes no ELF.
- One fixed base, `0x4040_0000`, on every platform, named by a header of constant addresses. Why: every platform has
  room there, so one constant serves all, and no adapter reads an address from the ELF.
- One way to write a bench peripheral, and a file and a module for each. Why: a peripheral more is a file, a module, and
  a slot, with no second dispatch, state, or test harness.
- One C model for every competitor; Renode calls it through P/Invoke, with no C# copy of the behavior. Why: one model
  of the behavior on the competitors, and the Rust models are the independent check.
- One QEMU device, `bench-peripherals`, over the window and the one board, in a tree keyed by the device's and the
  model's hash, built in a throwaway tree; without `-icount` the window answers a bus error, and `./x bench-reference`
  checks that once per command, never a tool test. Why: a kept tree is state that can go stale, and a worktree with
  another device never rebuilds the tree of another worktree in the shared cache; both competitors, QEMU and Renode,
  then have one shape, and no tool test runs a competitor.
- One clock for the board, the guest's time, so `membench-registers` too runs only on sim, QEMU `-icount`, and Renode.
  Why: a peripheral that counts its accesses can't act at an instant of its own, raise an interrupt, or move memory.
- An event at an instant is visible to a core access at that instant. Why: the agenda has it so, and hardware does where
  an access's instant is the edge at which its instruction starts.
- No marker peripheral: the firmware triggers and ends with `BKPT` and reports through `bench_out`. Why: one
  mechanism per concept.
- The board takes each access's instant from the guest's time. Why: firmware then does like work per event on
  every platform, so the wall-time comparison is fair. So only QEMU `-icount` and Renode run `sigbench`, beside sim,
  in `./x bench-reference`.
- A competitor's bench clock advances by sim's cycles per instruction of the ELF, not by a cycle per instruction. Why:
  at one cycle each, a competitor executes 1.25 to 1.86 times sim's instructions in a window, and the wall-time
  comparison counts that as sim's speed.
- One rate per ELF, the mix's too. Why: a rate per kernel inside the mix needs a word that the firmware writes to the
  board, on sim too.
- The count of sim's instructions is an example of its own, not a mode of the runner `bench`. Why: `./x bench-reference`
  times that runner, and its binary is in every key of sim's entries.
- Renode runs `sigbench` at its default block size with the block-start instruction count; QEMU `-icount` is the exact
  oracle. Why: exact instants need block size 1, which slows Renode 1.46 times, and the speed comparison needs only like
  work per event.
- The core at 160 MHz in every kernel. Why: a core cycle is then a bench cycle, so one rate per ELF turns a
  competitor's instructions into bench cycles; the `clock_input.rs` tests of `sim-model-cortex-m` cover a core clock
  switch's correctness.
- A differential test of seeded traces from a C driver, replayed on the Rust models. Why: the hand-worked cases cover
  each rule once; the traces cover the kernels' configurations, and the committed file keeps the Rust test free of a
  C build.
- The open rules stay open and out of the traces. Why: no kernel reaches them, and Rust models that followed the C
  model's fixed order would hear the order within a wave.
