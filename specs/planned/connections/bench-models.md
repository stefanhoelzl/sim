# Feature 7: the bench models of sigbench in sim

Status: design note, drafted by the lead (2026-12-14), the human's answers folded in the same day
([Decisions](#decisions)), not yet read; one choice is open ([For the human](#for-the-human)). Milestone:
[connections](README.md), its last feature. Concept:
[signals](concept.md#signals), [timed events and the core](concept.md#timed-events-and-the-core). It builds on
feature 2b's firmware and C model ([sigbench-competitors.md](sigbench-competitors.md)) and on features 3 to 5
([clocks.md](clocks.md), [signals.md](signals.md), [agenda.md](agenda.md)), at 57d86d8f3. Its model is memory-access's
feature 6b ([bench-peripherals.md](../memory-access/bench-peripherals.md)), which built membench's bench models in sim
against 6a's C model.

Oracle tests: 58d6d1de1 `bench/firmware/sigbench/expected.txt` and the C model's
[hand-worked cases](sigbench-competitors.md#hand-worked-cases) (`tools/bench/peripherals/test_sig_peripherals.c`);
57d86d8f3 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs` `crates/sim-model-cortex-m/tests/benchmarks/`
`crates/sim-model-bench/tests/benchmarks/` `bench/firmware/coremark-port/expected.txt`
`bench/firmware/membench/expected.txt` `bench/firmware/irqbench/expected.txt`.

## Goal
`sigbench`'s blocks become Rust models on sim's bench machine, beside membench's blocks, built on the framework's
clocks, signals, and agenda, and behaving as feature 2's C model, which is the competitors' model and the spec. The
core runs on the 160 MHz bench clock in every kernel ([Decisions](#decisions), 3). Its five kernels and its
mix run in `./x bench` and against QEMU `-icount` and Renode in `./x bench-reference`. The milestone's mechanisms meet
their first users here, so the costs that features 3 to 5 left to this feature are measured on the kernels. Done when:
- every `sigbench` ELF of the gate's build prints its lines of `expected.txt` unedited, with `r0` 1, in the benchmark
  tests with its stored cycles, and a run split anywhere ends as one run;
- K1 `periodic`, K2 `deadline`, K4 `sampling`, K5 `chain`, K6 `clocks`, and the mix `sigbench` are in
  `common.BENCHMARKS`, in `./x bench`, and in `bench/numbers.toml`; the 59 existing entries stay within 2 %,
  `membench-registers`' windows on the shared bench machine among them ([Speed](#speed));
- K6 runs once more in a test with the core on the clock block's bus clock and prints its lines
  ([Decisions](#decisions), 3);
- sim is faster in wall time than QEMU `-icount` and Renode on each of the six ELFs, by `./x bench-reference` on a
  quiet machine ([Speed](#speed)), or, where the author's machine can't be quiet, the measurement's plan is in the
  report and the merge waits for it;
- the costs of [Speed](#speed) are measured on the kernels and reported;
- `./x mutants --base 3b95b5d71` runs, the milestone's first commit; its survivors go to the diff read;
- `./x gate` passes.

Out: the NVIC and interrupt-driven kernels (`A-irqbench-kernels`); the external connections; any change to the
firmware, the C model, or the competitors.

## How it works
```text
 firmware ──► word access at a ──► route ──► TIM0..TIM3, ADC, CLK: a target each
                                                 │ callback: fields, mirror bytes, wake_at
                                                 ▼
                                   outputs set ──► waves along the 21 connections
 CortexM::run_until ──► Core::wake: the due models of TIM0..TIM3 and ADC wake, then the core runs
```
- **One block, one model, one target.** `TIM0` to `TIM3`, the converter `ADC`, and the clock block `CLK` are each a
  model of their own with a 4 KB target at its offset from `0x4041_0000`, since a connection names its producer and
  consumer by target base and a slot belongs to one model. The four timers and the converter have slots; `CLK` acts
  only in callbacks and reactions and has none. The offsets `+0x4000`, `+0x5000`, and `+0x7000` hold no target, so the
  route answers a bus fault there, as the C model's `SP_UNMAPPED`.
- **The bench grid.** The spec's time is the bench clock's cycles, 160 MHz, a period of 6 250 ps exactly; a clock's
  k-th tick is at `ceil(k q / p)` cycles ([Time and clocks](sigbench-competitors.md#time-and-clocks)). So every
  instant a model acts at is an edge of the bench clock: an access of the 160 MHz core is one, and a model event at a
  source's edge `x` takes effect at the bench clock's first edge at or after `x`, one `first_at_or_after` and one
  `edge` of `sim::time` at denominator 1. A count of a clock at a bench edge is the C model's count, which clocks.md's
  bench rule test proves ([How a clock is exact](clocks.md#how-a-clock-is-exact)). Where an event's source isn't the
  bench clock and another model counts a third clock at it, the exact edge and the bench edge differ; the bench edge
  is the spec's.
- **A timer** keeps one `Edges` of its source from its start, so `CNT` at `t` is the count of `t` less the period's
  base over `PSC`+1, as `tim_cnt`. Its next event, the match at `CCR` or the update at `ARR`+1, is `Edges::at` of its
  tick, put on the bench grid, in its slot; the wake-up fires it and sets the next. A switch of the bus clock reaches a
  timer on it as a `Change<Clock>`, which `Edges::change` takes before the slot is set again. `CMPOK` is the one event
  with no wake-up: only `SR`'s read callback sees it, so the timer keeps up to four instants and settles them at that
  read, as `tim_cmpok`; its instant is the source's third edge after the write, computed at the write with the clock
  then ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A lazy value converted at read time with the current
  clock").
- **The converter** wakes at each conversion's end, 3 721 bench edges after its start, pushes the code, and starts the
  next one back to back; its input's time `τ` counts bench edges from `TIM0`'s start (mode 1) or the `EN` write.
- **The clock block** holds the bus clock as an `Output<Clock>`: the 48 MHz or 120 MHz source `divided` by `DIV`+1 at
  phase 0, so its edges are every (`DIV`+1)-th source edge from reset. Its switch is its reaction to `TIM3`'s update.
- **Each event counts**, per kind, as `sp_events` does (wraps, matches, captures, codes, switches), so that a test
  compares them with feature 2b's events per call and [Speed](#speed) divides by them.

### The connections
`Chip::CONNECTIONS`, in the order of their producers' bases; a reaction acts as the C model acts inside the source
event, at its instant.

| Producer's output | Consumer's input | Type | The consumer's reaction |
|---|---|---|---|
| `TIM0`..`TIM2` `update` | `TIM1`..`TIM3` `trigger` | `Pulses` | `EN` and `TRGEN`: start (`tim_fire`, :273) |
| `TIM0` `update` | `ADC` `trigger` | `Pulses` | `EN` and mode 1: start a conversion |
| `TIM0` `start` | `ADC` `origin` | `Pulses` | mode 1's `τ` from the change's instant (:210) |
| `TIM0`..`TIM2` `output` | `TIM1`..`TIM3` `edge` | `Level` | counting with `CAPSEL` 2: capture `CNT` (`tim_output`, :187) |
| `TIM0`..`TIM3` `bus_update` | `CLK` `bus_updates` | `Pulses` | `SWF` set: `OVR` (:264) |
| `TIM3` `update` | `CLK` `switch` | `Pulses` | a write pending: the switch, `SWF`, the bus clock set (:275) |
| `CLK` `bus` | `TIM0`..`TIM3` `bus` | `Clock` | on `CKSEL` 3: `Edges::change`, the slot again |
| `CLK` `enr[n]` | `TIMn` `gate` | `Level` | the mirror bytes cleared or restored ([The registers](#the-registers)) |

That is 21 connections; the C lines cited are `sig_peripherals.c`'s. A timer pulses `bus_update` at an update only while
`CKSEL` is 3. `TIM3`'s `bus_update` comes before its `update` in the list, since `CLK` takes both in one wave and the
C model checks `OVR` before the switch; the order of one consumer's reactions within a wave is the model's own matter
([signals.md](signals.md#decisions), 2). The fixed clocks, the bench clock, 32.768 kHz, and 48 MHz, are `const`
`Clock`s anchored at 0 in the timers' module, never signals ([Decisions](#decisions), 4). The core's clock is the
CPU-only machine's 160 MHz input, as on every test machine; no connection reaches the core ([Decisions](#decisions),
3).

### The timed events
| Kernel | Event | Built from |
|---|---|---|
| K1 | `TIM0`'s update on the bus clock every 1 ms, then 10 ms after a forced update | `Edges::at`, the slot; `EGR` resets the base |
| K2 | `TIM0`'s matches at 20 MHz, `TIM3`'s on 32.768 kHz; `CMPOK` | `Edges::at`; a `CCR` write that moves the slot earlier ends the run; `CMPOK` at `SR`'s read |
| K4 | a conversion 3 721 cycles after its start; `TIM0`'s update starts one | the converter's slot; `Pulses` into its reaction |
| K5 | `TIM1` started by `TIM0`'s update, its burst's matches and updates; `TIM2`'s capture per edge | `Pulses` and `Level` reactions; `Edges::at` on 48 MHz |
| K6 | `CLK`'s switch at `TIM3`'s update; `TIM0` on the bus clock across it | `Pulses` into `CLK`; `Clock` into the timers; `Edges::change` |

### The registers
Every write runs a callback, since `ENR` gates a timer's writes and most writes act. A read runs one where it changes
state or computes from the instant: `CNT`, `SR`, and `CAPT` of a timer; `DR` and `SR` of the converter; `SR` of the
clock block; and every offset past a block's registers, which reads 0. The other registers are plain bytes of the
target's view, which each operation that changes them stores, so a poll reads them with no callback, as the concept
asks ([Decisions](concept.md#decisions), 2026-12-13): `CTRL`, `PSC`, `ARR`, `CCR`, `CAPN`, `BURST`, and `TABLE` of a
timer; `CTRL`, `COUNT`, and `LVL` of the converter; `SRC`, `DIV`, and `ENR` of the clock block. A wake-up or a reaction
that changes one stores it at its instant, before any access at that instant reads it
([agenda.md](agenda.md#how-it-works)). While `ENR`'s bit of a timer is clear, its `gate` reaction stores 0 over its
plain bytes and its callbacks answer 0 and act on nothing; when the bit sets, the reaction stores them back from the
model's fields. K4's `COUNT` and K5's `CAPN` are the polls this saves ([Decisions](#decisions), 4).

## The chip
`BenchMachine` gains the six blocks at `0x4041_0000`, above membench's five, which end at `0x4040_DFFF`
(`peripherals.rs:23-30`), so that membench's and sigbench's windows run on one machine ([Decisions](#decisions), 1).
Its state gains the sig models' fields beside `BenchPeripherals`; its description, sorted by base, gains the six
targets after membench's blocks; `Chip::MODELS` holds the four timers and the converter, and `Chip::CONNECTIONS` the
21. With a model, the chip sets `Bus::ENDS_RUNS` (`memory.rs:2112`). The CPU-only machine and the dummies
(`machine.rs:43`, `Target<BenchMachine>`) stay as they are.

### What membench's callbacks pay
The draft's +12 % to +18 % on `membench-registers` was the spike's measurement, whose chip gave each of membench's five
blocks a model with a slot that never falls due ([The chip with a slot](spikes/agenda-end-bit.md#the-chip-with-a-slot)),
so that every register access took the watched leaf. In the built code, a target's leaf is watched only where the chip
ends runs and the target has a model, has connections, or consumes one (`Leaf::WATCHED`, `memory.rs:1552-1556`);
`Pick` (`memory.rs:1663-1691`) gives every other target `read_plain` and `write_plain` (`memory.rs:1716`, `:1772`),
the leaf of a chip with no model. Membench's blocks have no model and no connection, so their callbacks keep that
leaf: no load of `Agenda::moved` before the callback, no fold of the end after it, and no instant computed for the
leaf. That is feature 5's "a callback on a target with no slot unchanged" ([agenda.md](agenda.md#decisions), 19).

Two costs of the shared machine lie outside the leaf, and each of membench's register accesses pays them:
- **The record's emptying.** On a chip with connections, `Bus::FRESH` empties the record at the start of every bus
  access (`memory.rs:2307-2319`), so that an access that faults before a delivery records nothing: a store of 16 bytes
  in `Bus::parts`, every target's. The spike's chip had no connections and kept the record, one of the three choices
  that held its plain windows within 2 %. Not measured.
- **The end bit.** With `Bus::ENDS_RUNS`, the engine's helpers test the end bit of an answer that carries a change
  (`sim-engine/src/native.rs:721`, `:826`, `:833`; `code.rs:242`, `:245`), a test and a branch. The spike measured
  the chip-wide costs of a chip that ends runs, this among them, at +1.9 % at most on the plain windows.

Estimate: about 4 host instructions per register access, over the 76 that a register write costs in the window of
`membench-registers-writes` ([agenda.md](agenda.md#decisions), 19), about +5 %, over the 2 %. The author measures both
first, on `membench-registers`' windows, before the sig models are built ([Risks](#risks)); a miss is a design finding
for the human, never a reason to split the machine ([For the human](#for-the-human)).

### The runners
6b's [The runners](../memory-access/bench-peripherals.md#the-runners) stay: `build.machine` (build.py:83) answers
`"bench"` for `build.SIGBENCH`, so that the bench machine's examples `bench-machine` and `bench-machine-profile`, its
`RUNNERS` entry in `tools/bench/sims/sim.py` (:10), and `[workspace.metadata.gate.speed.bench]` run sigbench too.
`common.BENCHMARKS` (common.py:14) gains `build.SIGBENCH` last; `reference.simulators_of` (reference.py:48) gives
`sigbench` sim, QEMU `-icount`, and Renode only, since plain QEMU and Unicorn have no instant
([The time base](sigbench-competitors.md#the-time-base)).

### K6 with the core on the bus clock
A test, out of `./x bench`, runs K6 on a test chip of the crate's tests whose state is `BenchMachine`, with its
targets and models, its 21 connections, and one more: `CLK` `bus` into the core, a connection whose `TO` is none
(`memory.rs:1210`); its `CortexMChip::CLOCK` is an `Input<Clock>` of the state that only this connection feeds.
It prints K6's lines of `expected.txt` unedited with `r0` 1, since K6's lines are counts at the clock block's and the timers' events
([K6 on the competitors](sigbench-competitors.md#k6-on-the-competitors)), and it measures a core clock switch: the
run that the change ends and the access's instant at denominator 3 ([clocks.md](clocks.md#decisions)). That cost is
measured here, not in the windows ([Decisions](#decisions), 3).

## Public API
None. The bench models are test hardware of the benchmarks, as 6b's.

## Crate interfaces
- `sim-model-bench`: `BenchMachine`'s public items stay; its private fields gain the sig models. Crate-private: the
  module `sig` with `Timer`, `Converter`, and `ClockBlock`, plain types each `Default` at reset, whose register
  functions take the access's instant, and their `MemoryView`s; the connection types; `SIG_PERIPHERALS`,
  `0x4041_0000`, the one place in Rust that names the window and its offsets.
- The tools of [The runners](#the-runners); nothing in `sim`, `sim-engine`, or `sim-model-cortex-m` changes, unless
  the human takes the choice of [For the human](#for-the-human).

## Invariants not enforced by types
- **`on-the-bench-grid`:** every instant a sig model sets its slot to is a bench clock edge. Exit: a debug assertion
  in each wake-up and callback that sets the slot; the differential test.
- **`mirrors-are-fields`:** a plain register byte equals its field, or 0 while gated. Exit: a debug check after each
  operation in the unit tests' build; the differential test reads every register.
- **`instants-in-order`:** a model's operations come at instants at or after its last, as the C model's `SP_TIME`
  rejects an earlier one; the core's now never runs back. Exit: a debug assertion in each callback; in a release
  build, `Input::take` (`signal.rs:205`) and `Edges::count` would take changes out of order.
- **`reaction-order-in-clk`:** `CLK` takes `bus_update` before `update` of one wave. Exit: the case "a bus timer's
  update under `SWF`" with `TIM3` on the bus clock.

## Tests that decide done
- **Oracle:** each `sigbench` ELF of the gate's build in `crates/sim-model-bench/tests/benchmarks/`, its lines of
  `expected.txt` unedited and `r0` 1, its cycles stored; the slicing test of 6b for each, split every 10 000 cycles and
  at seeded deadlines, equal in output, `state()`, `soc()`, and `cycles()`.
- **K6 with the core on the bus clock** ([The chip](#k6-with-the-core-on-the-bus-clock)): its lines unedited, `r0`
  1, and the instant of each switch of the core's clock, from `CLK`'s switch event.
- **The hand-worked cases**, each a unit test in `src/sig/tests.rs`, through a `Bus<BenchMachine>` that wakes to each
  row's instant before its access, as `Core::wake` does, at `c × 6 250` ps for the row's cycle `c`, each read against
  the C model's value. "time backwards" has no bus form, since sim's time never runs back: its test is the debug
  panic of `instants-in-order`. "the removed blocks" is the route's bus fault.
- **The events:** one call of each kernel's ELF gives feature 2b's events per call
  ([The mix's shares](sigbench-competitors-report.md#feature-2b)): 9 wraps; 21 matches; 117 codes; 96 captures; 4
  switches, 21 wraps of `TIM0`, and 4 of `TIM3`.
- **Differential, against the C model** ([Decisions](#decisions), 4): seeded traces of accesses at bench
  instants over the kernels' configurations, each read's value from the C model, committed as text under
  `crates/sim-model-bench/tests/data/`; a C driver beside `test_sig_peripherals.c` regenerates them in
  `./x test-tools tools/bench`, which fails on a difference, and a unit test replays each on the Rust models, every read
  and the event counts compared. The traces leave out the open rules ([Risks](#risks)).
- **No allocation** in a warmed run of each kernel, as `sim-model-cortex-m`'s `allocations.rs` counts.
- Every new region at 100 % coverage; the 59 benchmarks and their oracle files pass unedited.

### Tests that change
Feature 2's, drafted by the author uncommitted, for the human's approval: `tools/bench/test_membench.py:246-264`, which
keeps `SIGBENCH` out of `common.BENCHMARKS`, then checks that it is in, after `IRQBENCH`; and its docstring. The change
follows from sigbench joining `./x bench`, on any machine.

## Speed
- **The 59 benchmarks.** Those of the CPU-only machine run as they do. `membench-registers`' windows run on the shared
  bench machine and pay [What membench's callbacks pay](#what-membenchs-callbacks-pay), estimated about +5 %; the gate's
  speed check against `bench/numbers.toml` shows it. **Target:** within 2 %, the generated code's count equal; a miss
  is a design finding for the human ([Decisions](#decisions), 1). **The plan:** the shared machine with the six
  targets, the models, and the connections, every slot empty, measured first, before the models' behavior.
- **sigbench against the competitors.** **Target:** sim faster in wall time than each competitor on each ELF, as
  `irqbench`'s ([The target](../exceptions/irqbench.md#the-target)); no number fixed in advance. Feature 2b measured
  QEMU `-icount` at 3.4 s to 8.0 s per kernel and 18 s for the mix, Renode at 13 s to 26 s and 69 s, on a loaded
  machine. **Estimate:** sim ran `membench-registers`' competitor window, 100.9 M cycles, in 47 ms; at about one
  register access in five instructions, a kernel's 115 M to 160 M cycles take 0.1 s to 0.3 s, ten times under QEMU
  `-icount`. **The plan:** `./x bench-reference --simulator sim,qemu-icount,renode --benchmark` the six, on a quiet
  machine under `core.Monitor`'s gates; a machine that can't be quiet makes the gates refuse, and the lead runs it when
  the human confirms a quiet one, before the merge.
- **The deferred costs**, in callgrind host instructions on each kernel's window of the gate's build, each beside its
  earlier measurement, with its count from the models' event counters and the run loop:
  - a change per consumer, changed and unchanged (toy chip 130 and 52; [signals-report.md](signals-report.md));
  - a slot set, with five models (111 with six; [agenda-report.md](agenda-report.md)), and a wake-up (68);
  - the check per callback against the budget of 20 ([agenda.md](agenda.md#decisions), 19), counted in the leaf's
    listing as the spike did, and the callbacks per kernel;
  - a run ended early (718) and the stepping version's first stops, per kernel;
  - `Edges::at` (50), `Edges::change` (220), and `Edges::count`, whose division `K1` and `K6` pay per `CNT` read on
    48 MHz ([Risks](#risks));
  - an access's instant at denominator 1, which every callback now computes (16, [clocks-report.md](clocks-report.md));
  - the record's emptying and the end bit per access of membench's blocks
    ([What membench's callbacks pay](#what-membenchs-callbacks-pay)).
- **A core clock switch**, in the test of [K6 with the core on the bus clock](#k6-with-the-core-on-the-bus-clock)
  only: the run the change ends and the instant at denominator 3, beside clocks.md's measurement.
- **What it reports:** each ELF's window, generated and Rust, in `bench/numbers.toml`; the table of costs above; the
  wall times against the competitors; host instructions per event per kernel, the milestone's per wake-up, per change,
  and per callback's check ([Targets](README.md#targets)).

## Risks
- `memory.rs:2307-2319`: on the shared machine, every bus access empties the record, membench's register accesses
  among them, a cost the spike's chip didn't have; with the end bit's test, estimated about +5 % on
  `membench-registers`' windows, over the 2 %
  ([What membench's callbacks pay](#what-membenchs-callbacks-pay)). Feature 5's watched-leaf check doesn't reach
  them: it is paid only by targets with a model or a connection. The author measures it first, as
  [Speed](#speed) plans; a miss goes to the human ([For the human](#for-the-human)).
- `time.rs:344-361`: `Edges::count` (`signal.rs:328-336`) calls `edges_through`, a `u128` division at 48 MHz's
  denominator 3, on every `CNT` read; K1's 64-bit time reads poll `CNT` of `TIM0` and `TIM1` on the 48 MHz bus clock.
  The author measures it; a reciprocal path in `edges_through` changes `sim::time` and goes to the human.
- The gate's mix is one sequence, 627 M cycles: in `./x bench` under callgrind it takes minutes
  ([Decisions](#decisions), 4). The benchmark tests run it in the release profile in a few seconds.
- Open rules, which no kernel reaches and the spec leaves open: a `CTRL` write that changes `CKSEL` or `TRGEN` while
  `EN` is set stops and restarts in one operation (`sig_peripherals.c:328`), two edges that sim's `Level` delivers as
  none; and a trigger that restarts a counting timer at the instant of its own event, which the C model drops by its
  fixed order (converter, `TIM0` to `TIM3`, `:542-562`) and sim fires, since the wake-ups of an instant come before its
  waves. They stay open, and the traces leave them out ([Decisions](#decisions), 4).
- A plain register answers a byte or a halfword read, where 6b's models answer a bus fault; no kernel makes one.
- `view.rs:247`: a callback never sets its own slot at or before its instant (`wake-not-before-now`); a start, a
  compare, and a conversion all fall after it on the bench grid, which the debug build checks.
- Each start of a timer or a conversion during a run that moves the head earlier ends the run (718), and its first
  in a block pays the stepping version's first stop, 9 455 to 29 960 host instructions
  ([agenda.md](agenda.md#risks)); a kernel call starts a few blocks.
- The C model and the Rust models are two models of one behavior: the hand-worked cases, the traces, the events, and
  the checksums check that they agree; a difference goes to the spec's rule, not to a test's edit.

## Mechanisms added, each with what it replaces
- The sig models on `BenchMachine`: none; the CPU-only machine stays, and the bench machine keeps membench's blocks.
- The K6 test chip with the core on the bus clock, in the crate's tests: none.
- The traces and their C driver: none.

## What it deletes
Nothing of code. The lines that keep `sigbench` out of `./x bench` change: `build.py:104-110`'s comment,
[sigbench-competitors.md](sigbench-competitors.md#how-it-works)'s "until feature 7", and the test of
[Tests that change](#tests-that-change).

## For the human
1. **The record's emptying, where membench's windows miss 2 %.** Recommended: the author measures the shared machine
   first ([Speed](#speed)); where `membench-registers`' windows stay within 2 %, nothing changes. Where they miss,
   the choice is the human's: limit the emptying to the accesses of targets that deliver or are watched, as a chip
   with no connection keeps the record (`memory.rs:2307-2319`), a change of `sim` whose cost is that a faulted access
   of a plain target may see an earlier access's record and change the code needlessly, as the spike's chip accepted
   ([The chip with a slot](spikes/agenda-end-bit.md#the-chip-with-a-slot)); or accept the rise in
   `bench/numbers.toml`.

## Decisions
The human's, 2026-12-14, on the drafted note:
1. **No new bench machine:** `BenchMachine` gains the sig blocks at `0x4041_0000` beside membench's blocks, and
   membench's and sigbench's windows run on the one machine; the 2 % target holds for membench's windows on it, and a
   miss is a design finding for the human, never a reason to split the machine. Why: a separate machine would hide
   the change's cost on the other benchmarks, which the gate's speed check against `bench/numbers.toml` shows on a
   shared one.
2. **The draft's +12 % to +18 % reconciled with feature 5's "a callback on a target with no slot unchanged":** it was
   the spike's chip, whose membench blocks each had a model; in the built code, membench's blocks keep the plain leaf,
   and what they pay is the record's emptying and the end bit, measured first
   ([What membench's callbacks pay](#what-membenchs-callbacks-pay)). Why: the estimate rested on a chip the design
   doesn't build.
3. **The core on the 160 MHz bench clock in every kernel**, and a separate test that runs K6 with the core on the
   clock block's switching bus clock for correctness, where a core clock switch's cost is measured, not in the
   windows. Why: one guest instruction per bench cycle on every competitor (the human's decision of 2026-12-09), so
   that the wall-time comparison compares like work. This replaces, for sim's windows, the last sentence of feature
   2's [K6 on the competitors](sigbench-competitors.md#k6-on-the-competitors) and `clocks.c`'s header line that the
   clock block feeds the core.
4. **The rest as drafted:** plain mirror bytes for `COUNT`, `CAPN`, and the configuration registers, the gate storing
   them back; the fixed clocks as `const`s of the module; the differential test, seeded traces from a C driver in
   `./x test-tools` and a Rust replay; the mix in `./x bench`, its callgrind minutes measured and reported; the two
   open rules of the C model recorded open and kept out of the traces. Why: each as the draft argued it; the
   alternatives were every access a callback, `CLK`'s outputs as 12 connections more, the hand-worked cases alone,
   the mix out of `./x bench`, and Rust models that follow the C model's fixed order.
