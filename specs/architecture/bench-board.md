# The bench board

Crates: `sim-model-bench`
Read first: [benchmarks](benchmarks.md), [signals](signals.md), [the agenda](agenda.md), the kernels
[bench/firmware/sigbench/README.md](../../bench/firmware/sigbench/README.md)

The bench board is the test hardware of the one bench machine, on which every benchmark runs: `membench`'s five bench
peripherals, `BenchFlag`, `BenchCounter`, `BenchFifo`, and two `BenchPort`s, whose registers the six kernels of
[`membench-registers`](benchmarks.md#membench) and their mix use to poll a flag, read a time base, re-read a status
register, move items through a FIFO, stream set and clear writes, and reprogram a port, and `sigbench`'s six bench
blocks, four timers, a converter, and a clock block, whose signals the [`sigbench` kernels](benchmarks.md#sigbench)
poll. Each holds exactly the register behavior those patterns need, at a fixed base on every platform. Two models
implement one specification: a C model that the competitors all call, and Rust models on sim's bench machine. The bench
peripherals' clock is their own count of accesses, so every simulator makes the same polls; the bench blocks take each
access's instant from the guest's time, built in sim on its clocks, signals, and agenda. The competitors agree on every
line the kernels print, and sim prints the same lines. A window holds the same instructions on every simulator
([the guest's time](#the-guests-time)), so the wall-time comparison compares like work.

```text
 firmware ──► a word access in 0x4040_0000 .. 0x4040_DFFF (membench) or 0x4041_0000 .. 0x4041_8FFF
     │
     ├──► QEMU, QEMU -icount: qemu-bench-peripherals.c (sigbench: -icount, instant: virtual ns) ──┐
     ├──► Renode: BenchPeripherals.cs, P/Invoke (sigbench: instant: ExecutedInstructions) ────────┤
     ├──► Unicorn (membench alone): run.c, one uc_mmio_map ───────────────────────────────────────┤
     │                                                                                            ▼
     │            bench_peripherals.c: bp_read, bp_write; sig_peripherals.c: sp_read, sp_write
     │            (sigbench: instructions x rate = bench cycles; the rate of the ELF: bench/sigbench-rates.toml)
     │
     └──► sim: BenchMachine, a target per block ─┬─► BlockView ──► BenchFlag, BenchCounter,
                                                 │ (AccessCount)    BenchFifo, BenchPort x 2
                                                 └─► Timer, Converter, ClockBlock (sig.rs)
                                                      │ outputs set
                                                      ▼
                                        waves along the chip's 21 connections; slots in the agenda
```

## Concepts
- **The bench machine:** `sim-model-bench`'s `BenchMachine`: the memories of the CPU-only machine, the dummy windows of
  the STM32U585's peripherals, `membench`'s bench blocks from `0x4040_0000`, and `sigbench`'s from `0x4041_0000`. QEMU,
  QEMU with `-icount`, and Renode present one bench window over both, `0x4040_0000` to `0x4041_8FFF`, to every
  benchmark; Unicorn presents `membench`'s half alone, since no ELF it runs reaches `sigbench`'s. Flash and SRAM stay
  each board's: the platform layers place them, and no benchmark's output depends on them.
- **`membench`'s window:** `0xE000` bytes at the fixed base `0x4040_0000`, where no platform has anything, neither
  QEMU's `mps2-an505`, Renode's STM32L552, Unicorn's runner, nor sim's bench machine. The blocks sit at 4 KB offsets
  from the base: `BenchFlag` +0x1000, `BenchCounter` +0x2000, `BenchFifo` +0x3000, `BenchPort` +0x4000, and the second
  `BenchPort` +0xD000. The other offsets hold no block.
- **`sigbench`'s window:** `0x9000` bytes at `0x4041_0000` (`SIG_PERIPHERALS`, and `sig_regs.h` for the firmware), nine
  4 KB blocks after `membench`'s window: the timers `TIM0` to `TIM3` at `+0x0000` to `+0x3000`, the converter `ADC` at
  `+0x6000`, and the clock block `CLK` at `+0x8000`. The offsets `+0x4000`, `+0x5000`, and `+0x7000` hold no block.
- **The firmware's view:** `bench/firmware/membench/bench_regs.h` names the base as the constant `BENCH_PERIPHERALS`
  and each block as a `volatile` register struct at its offset (`BFLAG`, `BCOUNTER`, `BFIFO`, `BPORT0`, `BPORT1`).
  No linker symbol and no adapter carries the base, so a kernel is the same instructions on every platform. Each
  register is a `volatile uint32_t`, so each access in the source is one word `LDR` or `STR`.
- **The clock, `PCLK`:** the count of the accesses to the five bench peripherals since reset. An access happens at the
  count t of the accesses before it; then the count rises by one.
- **The bench clock:** 160 MHz, a period of 6 250 ps; the time of every bench block is its cycles since reset.
- **The C models:** `tools/bench/peripherals/bench_peripherals.c` and `.h`, without dependencies. One state holds the
  five blocks and the count: `bp_create` makes it at reset, `bp_reset` puts it back at reset in place (a simulator's
  reset of the machine), and `bp_create_at` makes it with the count at a value, the test seam. `bp_read` and
  `bp_write` take a word's offset from the base and return 0, or `BP_UNMAPPED` for an offset that's not a word's or
  lies outside the five blocks, which takes no count. `tools/bench/peripherals/sig_peripherals.c` and `.h` are in one
  library beside it. `sp_read` and `sp_write` take an offset and the instant in instructions, which the model turns
  into bench cycles at its [rate](#the-guests-time); each first brings the model up to the instant, then accesses, and
  returns 0, `SP_UNMAPPED` for an offset outside the blocks, or `SP_TIME` for an instant in an earlier bench cycle than
  the previous access's. `sp_rate` sets the rate, and `sp_events` counts the [events](#events).
- **The Rust models:** `BenchFlag`, `BenchCounter`, `BenchFifo`, and `BenchPort` in `sim-model-bench`'s module
  `peripherals`, held with their `AccessCount` in one `BenchPeripherals`; `Timer`, `Converter`, and `ClockBlock` in
  its module `sig`, each a model of its own. Each block is a 4 KB target of `BenchMachine`. Their design is in the
  rustdoc of the private modules `peripherals`, `sig`, and `machine`.

## The competitors
- **QEMU:** `tools/bench/peripherals/qemu-bench-peripherals.c`, GPL-2.0-or-later as QEMU's files, a `TYPE_DEVICE`
  without a bus named `bench-peripherals`, which `-device bench-peripherals` adds to `mps2-an505` with no board
  change. Its `realize` maps one region from the base over both windows, `membench`'s and `sigbench`'s; it takes
  aligned 4-byte accesses only. An offset `bp_read` or `bp_write` refuses, and the gap between the windows, is
  `MEMTX_DECODE_ERROR`: the core takes a BusFault, escalated to HardFault, which the trigger handler reports as a
  failure. `tools/tool/qemu.py` copies the device and both C models into the source's `hw/misc/`, lists them in its
  `meson.build`, and installs into a tree keyed by their hash, `native/qemu-<version>-bench-<hash>`, so a worktree with
  another device builds its own beside it. Without `-device` the binary behaves as the archive's, so the ISA vectors'
  QEMU oracle stays as it was.
- **Renode:** `tools/bench/peripherals/BenchPeripherals.cs`, one `IDoubleWordPeripheral` over both windows that holds
  no behavior: its constructor calls `bp_create` through P/Invoke, its `Reset` calls `bp_reset`, and `ReadDoubleWord`
  and `WriteDoubleWord` pass their offset to `bp_read` and `bp_write`. The library `libbench_peripherals.so`
  (`tools/tool/bench_peripherals.py`) holds both C models, built with the host's `cc` into a directory keyed by their
  hash; `tools/bench/sims/renode.py` puts it on the library path, includes the `.cs` in each run's `.resc`, adds the
  peripheral at the base, and hashes the `.cs`, the models, and the library into its key. A refused offset logs an
  error and pauses the machine, so the run never reaches `BKPT #0` and fails. Renode ignores a narrower access, which
  never reaches a double-word peripheral.
- **Unicorn:** `tools/bench/unicorn/run.c` maps the window with one `uc_mmio_map` into the C model. An access the
  model refuses, or one narrower than a word, stops the run with a line that names the address. The runner's stamp
  hashes `run.c` and the C model.

## `membench`'s bench peripherals
The C model and the Rust models keep these rules; the [hand-worked cases](#the-bench-peripherals-hand-worked-cases)
check them. Each block holds only what a kernel uses.

### The access count
The bench peripherals' time is their access count on every platform, Unicorn included, and in sim. No model reads a
simulator's clock, the guest's or the host's, and none schedules an event; a value that depends on time is a function
of the count. So QEMU with and without `-icount`, Renode, Unicorn, and sim see the same register values at the same
accesses, every kernel's wait makes the same number of reads, and a polls line ([`membench`](benchmarks.md#membench))
has one exact value. The count advances only on accesses to the five blocks: each poll of a wait is one, so every
wait ends.

`sigbench`'s blocks take their instants from the guest's time instead ([the guest's time](#the-guests-time)); the two
windows share the QEMU device and Renode's peripheral, never a clock.

### The window and the clock
- A register is a 32-bit word. An offset inside a block that names no register reads 0, ignores a write, and counts.
- An offset outside the five blocks is a bus error and doesn't count. A narrower access is a bus error on QEMU,
  Unicorn, and sim, and doesn't count; Renode ignores it. No kernel makes either.
- Every register resets to 0, `UP` and the count included, and the `RX` sequence starts at its first item, 0.
- One clock for the five: each word access happens at the count t of the accesses before it, then the count rises by
  one. Every rule below reads its time as t.

### `BenchFlag` (+0x1000)
Registers: +0x00 `CTRL`, +0x04 `START`, +0x08 `DELAY`, +0x0C `STATUS`, +0x10 `DATA`.
- `CTRL` keeps bit 0 (`IE`, which acts on nothing), `DATA` 32 bits, `DELAY` bits 24:0; `START` reads 0.
- `STATUS`: bit 0 `F` and bits 15:8 `AUX`, eight flags that set with `F`. A `START` at t clears all nine and sets them
  for every access at t + `DELAY` or later, the `DELAY` of that moment: a read at exactly t + `DELAY` sees them set,
  and `DELAY` 0 sets them at the `START` itself. A `START` while they're pending moves the moment.
- A write to `STATUS` clears the written bits already set (W1C); a bit not yet set stays pending.

### `BenchCounter` (+0x2000)
Registers: +0x00 `CTRL`, +0x04 `RELOAD`, +0x08 `VALUE`, +0x0C `STATUS`, +0x10 `UP`.
- `CTRL` keeps bits 1:0: bit 0 `EN`, bit 1 `IE`, which acts on nothing.
- A restart happens at a write of `RELOAD` and at a `CTRL` write that sets `EN` from clear; a restart at w sets
  `VALUE` to `RELOAD` and clears `WRAP`.
- While `EN`, a read at t sees n = t - w steps since the restart: `VALUE` is `RELOAD` - (n mod (`RELOAD` + 1)), and a
  reload happens at each n that's a multiple of `RELOAD` + 1 greater than 0.
- A `CTRL` write that clears `EN` holds `VALUE`, and `WRAP`, at their values then; any other `CTRL` write leaves the
  counting alone.
- `STATUS` bit 0 `WRAP` reads 1 when a reload happened since the restart or since the last `STATUS` read that returned
  it set, however many; that read clears it.
- `UP` is t modulo 2^32.

### `BenchFifo` (+0x3000)
Registers: +0x00 `CTRL`, +0x04 `PERIOD`, +0x08 `RX`, +0x0C `STATUS`, +0x10 `TX`.
- `CTRL` keeps bits 4:0 and `PERIOD` 32 bits; only bit 4 `READY` acts. `CTRL` stores `SRC`, `IE`, `DMAEN`, and
  `WIRE`, bits 3:0, which act on nothing.
- While `READY` is 1, each `RX` read returns the next item of a 32-bit counting sequence and advances it, and
  `STATUS` reads `0x101` (`NE`, the level 1); while it's clear, `RX` and `STATUS` read 0 and the sequence stays. A
  write of `READY` neither restarts nor advances the sequence.
- The block ignores a write to `TX`, since there is no wire, and a write to `STATUS` too, since `OVR` never sets.

### `BenchPort` (+0x4000, the second +0xD000)
Registers: +0x00 `OUT`, +0x04 `SETCLR`, +0x08 to +0x1C `CFG0` to `CFG5`.
- `OUT` keeps bits 15:0, the pins; `SETCLR` sets the pins of its bits 15:0, then clears those of its bits 31:16, so a
  clear wins, and reads 0; `CFG0` to `CFG5` store 32 bits each.
- The two ports are apart: a write to one changes nothing of the other.

### The bench peripherals' hand-worked cases
Each starts at reset. `W r v` writes v to the register r, `R r` reads it, `R16` reads a halfword; a register is `Flag`,
`Ctr`, `Fifo`, `Port`, or `Port2` (the second `BenchPort`) and its name, and `+0x...` is an offset from the base. Each
access that counts takes the next t, from 0; one that faults takes none. A read's expected value is at its t.
`tools/bench/peripherals/test_bench_peripherals.c` checks each against the C model, and
`sim-model-bench`'s `peripherals/tests.rs` against the Rust models through the blocks' targets.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `R` each register of the five blocks | 0 each, but `Ctr.UP`, which reads its t |
| `F` at `START` plus `DELAY` | `W Flag.DELAY 3`, `W Flag.START 0`, `R Flag.STATUS` x 3 | t2 0, t3 0, t4 `0xFF01` |
| `DELAY` 0 | `W Flag.START 0`, `R Flag.STATUS` | t1 `0xFF01` |
| a W1C before `F` sets | `W Flag.DELAY 3`, `W Flag.START 0`, `W Flag.STATUS 1`, `R Flag.STATUS` x 2 | t3 0, t4 `0xFF01` |
| a W1C after `F` sets | `W Flag.START 0`, `W Flag.STATUS 0x101`, `R Flag.STATUS` | t2 `0xFE00` |
| a `START` while pending | `W Flag.DELAY 2`, `W Flag.START 0` x 2, `R Flag.STATUS` x 2 | t3 0, t4 `0xFF01` |
| `BenchFlag`'s bits | `W Flag.CTRL 0xFFFF_FFFF`, `R Flag.CTRL`, `W Flag.DELAY 0xFFFF_FFFF`, `R Flag.DELAY`, `W Flag.DATA 0x1234_5678`, `R Flag.DATA`, `R Flag.START` | t1 1, t3 `0x01FF_FFFF`, t5 `0x1234_5678`, t6 0 |
| a reload, `WRAP` read once | `W Ctr.RELOAD 2`, `W Ctr.CTRL 1`, `R Ctr.VALUE` x 3, `R Ctr.STATUS` x 2 | t2 1, t3 0, t4 2, t5 1, t6 0 |
| two reloads, one `WRAP` read | `W Ctr.RELOAD 1`, `W Ctr.CTRL 1`, `R Ctr.VALUE` x 3, `R Ctr.STATUS` x 2 | t2 0, t3 1, t4 0, t5 1, t6 0 |
| a `RELOAD` write restarts and clears `WRAP` | `W Ctr.RELOAD 1`, `W Ctr.CTRL 1`, `R Ctr.VALUE` x 2, `W Ctr.RELOAD 5`, `R Ctr.STATUS`, `R Ctr.VALUE` | t2 0, t3 1, t5 0, t6 3 |
| `EN` held, set, and other `CTRL` writes | `W Ctr.RELOAD 5`, `W Ctr.CTRL 1`, `R Ctr.VALUE`, `W Ctr.CTRL 3`, `R Ctr.VALUE`, `W Ctr.CTRL 0`, `R Ctr.VALUE` x 2, `W Ctr.CTRL 1`, `R Ctr.VALUE`, `R Ctr.CTRL` | t2 4, t4 2, t6 1, t7 1, t9 4, t10 1 |
| `UP` modulo 2^32 | from the count 2^32 - 1: `R Ctr.UP` x 2 | t 2^32 - 1 `0xFFFF_FFFF`, t 2^32 0 |
| `READY` and the sequence | `R Fifo.RX`, `R Fifo.STATUS`, `W Fifo.CTRL 0x10`, `R Fifo.STATUS`, `R Fifo.RX` x 2, `W Fifo.CTRL 0x10`, `R Fifo.RX`, `W Fifo.CTRL 0`, `R Fifo.RX`, `R Fifo.STATUS`, `W Fifo.CTRL 0x10`, `R Fifo.RX` | t0 0, t1 0, t3 `0x101`, t4 0, t5 1, t7 2, t9 0, t10 0, t12 3 |
| `BenchFifo`'s bits | `W Fifo.CTRL 0xFFFF_FFFF`, `R Fifo.CTRL`, `W Fifo.PERIOD 0xFFFF_FFFF`, `R Fifo.PERIOD`, `W Fifo.TX 7`, `W Fifo.STATUS 0xFFFF_FFFF`, `R Fifo.STATUS`, `R Fifo.RX` | t1 `0x1F`, t3 `0xFFFF_FFFF`, t6 `0x101`, t7 0 |
| `BenchPort` | `W Port.OUT 0xFFFF_00F0`, `R Port.OUT`, `W Port.SETCLR 0x0001_0003`, `R Port.OUT`, `R Port.SETCLR`, `W Port.CFG5 0xFFFF_FFFF`, `R Port.CFG5`, `R Port2.OUT` | t1 `0xF0`, t3 `0xF2`, t4 0, t6 `0xFFFF_FFFF`, t7 0 |
| faults and offsets with no register | `R +0x0000`, `R +0x5000`, `R16 +0x2010`, `R +0x1014`, `W +0x1FFC 5`, `R Ctr.UP` | the first three a bus error; t0 0, t2 2 |
| one count for the five | `W Flag.DELAY 2`, `W Flag.START 0`, `R Port.OUT`, `R Port2.OUT`, `R Flag.STATUS` | t2 0, t3 0, t4 `0xFF01` |

The C model's test takes no `R16` access, since `bp_read` has no width and each adapter refuses a narrower access, and
starts the `UP` case at the count 2^32 - 1 through `bp_create_at`. Beyond the table, the C test checks the window's
end, unaligned offsets, a write to a gap, and `bp_reset`.

## `sigbench`'s bench blocks
The C model and the Rust models implement these rules; the [hand-worked cases](#the-bench-blocks-hand-worked-cases)
check them. Each block holds only what the five kernels use.

### The guest's time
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
  ([What a kernel prints](benchmarks.md#what-a-kernel-prints)), so its lines equal QEMU's. A kernel whose lines differ
  on Renode prints a value the firmware's timing decides, a defect of the kernel.
- **sim:** the bench machine's core runs at 160 MHz in every kernel; an access's instant is a bench edge.
- **Plain QEMU** sees host time, and Unicorn has no instant without a hook per instruction, so neither runs
  `sigbench` (`reference.simulators_of`). Without `-icount`, QEMU's device answers every access to the window with a
  bus error. `./x bench-reference` checks that once per command, before any run (`reference.sig_guard`): one call of
  K1 built for the AN505 must stop at its first access to the window, with no output.

A kernel's checksum is in the bench clock's units, so the same on every platform and at every rate; the instructions
between two events can differ, never a printed value (`FAILED_APPROACHES.md`, "A per-timer event-count tolerance from
one simulator").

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

### The bench blocks' hand-worked cases
Each starts at reset, the C model at a rate of 1 to 1. `@t W r v` writes v to the register r at the instant t, `@t R r`
reads it. `CTRL` values: 1 `EN` on the bench clock; 3 on 32.768 kHz; 5 on 48 MHz; 7 on the bus clock.
`test_sig_peripherals.c` checks each against the C model, and `sig/tests.rs` against the Rust models.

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

## Tests
- **`membench`'s hand-worked cases:** `test_bench_peripherals.c`, compiled with the host's `cc` and run by
  `tools/bench/test_peripherals.py` in `./x test-tools tools/bench`; the same cases as unit tests in
  `peripherals/tests.rs`. A wrong rule in the C model would pass every competitor alike.
- **`sigbench`'s hand-worked cases:** `test_sig_peripherals.c`, run by `./x test-tools tools/bench`, against the C
  model, `sp_events` after the wrap and chain cases among them; each a unit test in `sig/tests.rs`.
- **The rate:** `test_sig_peripherals.c`, at 7 cycles per 4 instructions: the instants 0, 1, 3, and 4 are the cycles 0,
  1, 5, and 7; `sp_reset` keeps the rate, `sp_rate` refuses a 0, and the model holds a count past 64 bits.
  `tools/bench/test_rates.py` checks the rate in an adapter's command and in a reference entry's key, and that
  `rates.py` passes only the table it counted; `rates.rs` of the benchmark tests holds the committed table current.
- **The differential traces:** `tools/bench/peripherals/sig_traces.c` includes the C model and prints seeded traces of
  accesses at bench instants over the kernels' configurations, each read's value and the event counts at the end;
  `tools/bench/test_sig_traces.py` checks that `crates/sim-model-bench/tests/data/sig-traces.txt` is its output, and
  a unit test replays each trace on the Rust models, every read and count compared. The traces leave out the
  [open rules](#limits): the driver writes no `CTRL` that changes `CKSEL` or `TRGEN` while `EN` holds 1, and drops a
  trace in which a trigger restarts a timer at the instant of that timer's own event.
- **The kernels:** every `membench-registers` and `sigbench` ELF is an entry of the
  [benchmark tests](benchmarks.md#the-benchmark-tests), its lines of `bench/firmware/membench/expected.txt`, polls
  lines included, or of `bench/firmware/sigbench/expected.txt` the oracle the competitors agreed on;
  `tools/bench/test_membench.py`'s `MembenchRegistersTest` checks that every kernel of the part has its ELF, the
  mix's line order, and that a line changed by one bit fails.
- **QEMU's tree:** `tools/tool/test_qemu.py` checks that another device or model has another tree, and that the build
  installs into the tree the adapters run.

## Limits
- No interrupt line, no wire, no DMA request, no FIFO source: the bench peripherals store `IE`, `SRC`, `DMAEN`,
  `WIRE`, and `PERIOD`, which act on nothing, and the pins of a `BenchPort` reach no other model. The board they
  belong to is a [planned](../planned/bench-board.md) design.
- An unaligned offset is `BP_UNMAPPED` in the C model and UNALIGNED in sim, a fault either way; no kernel makes one.
- Two rules of the bench blocks no kernel reaches stay open, in both models:
  - A `CTRL` write that changes `CKSEL` or `TRGEN` while `EN` holds 1 stops and restarts in one operation in the C
    model, two edges that sim's `Level` delivers as none.
  - A trigger that restarts a counting timer at the instant of its own event: the C model drops it by its fixed order
    (converter, `TIM0` to `TIM3`), and sim fires it, since the wake-ups of an instant come before its waves.
- The C models and the Rust models are two models of one behavior; the competitors share the C models, so their
  agreement checks the adapters and the firmware, and the Rust models are the independent check. For the bench
  peripherals, the hand-worked cases, the checksums, and the polls lines are their only checks of agreement, the last
  two only on what the kernels reach. A difference goes to the rule here, not to a test's edit.
- The rates of the bench blocks' clock leave two gaps:
  - **In the mix, only the window holds sim's instructions.** It runs at one rate, its window's average of 1.680,
    while its kernels' own rates are 1.25 to 1.86: on a competitor an event of K4 holds 0.74 of sim's instructions and
    one of K6 1.11, on 3.4 % and 11.8 % of the mix's guest time.
  - **A changed cost that moves no cycle of a window** leaves the table's instructions stale, and no test shows it: a
    timer's event ends the window, not the count of polls before it.

## Decisions
- One bench machine for every benchmark, in sim and on the competitors: `BenchMachine` holds `membench`'s and
  `sigbench`'s blocks. Why: a benchmark on a machine of its own hides what a change costs the others, which the speed
  check shows on a shared one; the bench machine's real route over many windows is a cost the CPU-only machine hid.
- Unicorn's bench window is `membench`'s half alone. Why: no ELF Unicorn runs reaches `0x4041_0000`, and a test of the
  mapping would run a competitor in the tool tests.
- One fixed base, `0x4040_0000`, on every platform, named by a header of constant addresses. Why: every platform has
  room there, so one constant serves all, and no adapter reads an address from the ELF.
- One C model for every competitor; Renode calls it through P/Invoke, with no C# copy of the behavior. Why: one model
  of the behavior on the competitors, and the Rust models are the independent check.
- One QEMU device, `bench-peripherals`, over `membench`'s and `sigbench`'s windows, in a tree keyed by the device's and
  the models' hash, built in a throwaway tree; without `-icount` the `sig` window answers a bus error, and
  `./x bench-reference` checks that once per command, never a tool test. Why: a kept tree is state that can go stale,
  and a worktree with another device never rebuilds the tree of another worktree in the shared cache; both
  competitors, QEMU and Renode, then have one shape, and no tool test runs a competitor.
- Time is the access count, one `PCLK` cycle per access to any of the five bench peripherals, in every model. Why:
  every simulator then makes the same polls, so a polls line has one exact value and neither the verdict nor the
  benchmark test changes for it; it settles time on Unicorn, which has no instant.
- One count for the five, and it advances only on their accesses. Why: every kernel's wait consists of such
  accesses, so every wait ends.
- No marker peripheral: the firmware triggers and ends with `BKPT` and reports through `bench_out`. Why: one
  mechanism per concept.
- `BenchFifo` stores its bits but `READY` without behavior. Why: no behavior without a kernel that reaches it.
- The bench blocks take each access's instant from the guest's time. Why: firmware then does like work per event on
  every platform, so the wall-time comparison is fair. So only QEMU `-icount` and Renode run `sigbench`, beside sim,
  in `./x bench-reference`.
- A competitor's bench clock advances by sim's cycles per instruction of the ELF, not by a cycle per instruction. Why:
  at one cycle each, a competitor executes 1.25 to 1.86 times sim's instructions in a window, and the wall-time
  comparison counts that as sim's speed.
- One rate per ELF, the mix's too. Why: a rate per kernel inside the mix needs a word that the firmware writes to the
  bench blocks, on sim too.
- The count of sim's instructions is an example of its own, not a mode of the runner `bench`. Why: `./x bench-reference`
  times that runner, and its binary is in every key of sim's entries.
- A C model file and a window of their own for the bench blocks, beside `membench`'s. Why: nothing of `membench`
  changes.
- Renode runs `sigbench` at its default block size with the block-start instruction count; QEMU `-icount` is the exact
  oracle. Why: exact instants need block size 1, which slows Renode 1.46 times, and the speed comparison needs only
  like work per event.
- `membench-registers` keeps its access count beside `sigbench`'s guest time. Why: the access count is the behavior
  of `membench`'s test models, not a mechanism of the framework; moving it would change `membench`'s lines and its
  competitors.
- The core at 160 MHz in every kernel. Why: a core cycle is then a bench cycle, so one rate per ELF turns a
  competitor's instructions into bench cycles; the `clock_input.rs` tests of `sim-model-cortex-m` cover a core clock
  switch's correctness.
- A stop that also changes `CKSEL` holds the count of the source the timer ran on, in both models. Why: the other
  reading mixed the new source's count with the old one's base.
- A differential test of seeded traces from a C driver, replayed on the Rust models. Why: the hand-worked cases cover
  each rule once; the traces cover the kernels' configurations, and the committed file keeps the Rust test free of a
  C build.
- The open rules stay open and out of the traces. Why: no kernel reaches them, and Rust models that followed the C
  model's fixed order would hear the order within a wave.
