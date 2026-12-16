# Feature 7: the bench models of sigbench in sim

Status: design note, drafted by the lead (2026-12-14), the human's answers folded in the same day
([Decisions](#decisions)), the design read and the human's answers to it folded the same day
([Changes after the design read](#changes-after-the-design-read)); rewritten by the lead after feature 6c for the one
bench machine and the one test list ([Changes after feature 6c](#changes-after-feature-6c)), ready for a second look by
the lead; its last choices the human's ([Decisions](#decisions)). Milestone: [connections](README.md), its last
feature. Concept: [signals](concept.md#signals), [timed events and the core](concept.md#timed-events-and-the-core). It
builds on feature 2b's firmware and C model ([sigbench-competitors.md](sigbench-competitors.md)), on features 3 to 5
([clocks.md](clocks.md), [signals.md](signals.md), [agenda.md](agenda.md)), and on feature 6c's one bench machine and
one test pattern ([one-bench.md](one-bench.md)), at c1b1c9a04. Its model is memory-access's feature 6b
([bench-peripherals.md](../memory-access/bench-peripherals.md)), which built membench's bench models in sim against
6a's C model.

Oracle tests: 52f1676ee `bench/firmware/sigbench/expected.txt` and the C model's
[hand-worked cases](sigbench-competitors.md#hand-worked-cases) (`tools/bench/peripherals/test_sig_peripherals.c`);
c1b1c9a04 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/embench-port/expected.txt`
`bench/firmware/membench/expected.txt` `bench/firmware/irqbench/expected.txt`.

## Goal
`sigbench`'s blocks become Rust models on sim's bench machine, beside membench's blocks, built on the framework's
clocks, signals, and agenda, and behaving as feature 2's C model, which is the competitors' model and the spec. The
core runs on the 160 MHz bench clock in every kernel ([Decisions](#decisions), 3). Its five kernels and its
mix run in `./x bench` and against QEMU `-icount` and Renode in `./x bench-reference`. The milestone's mechanisms meet
their first users here, so the costs that features 3 to 5 left to this feature are measured on the kernels. Done when:
- every `sigbench` ELF of the gate's build passes the one test pattern's four checks as an entry of its list
  ([one-bench.md](one-bench.md#one-test-pattern); [Decisions](#decisions), 7): its lines of `expected.txt` unedited,
  `r0` 1, its stored cycles, with the fast path on and off, and split into slices, ending as one run;
- K1 `periodic`, K2 `deadline`, K4 `sampling`, K5 `chain`, K6 `clocks`, and the mix `sigbench` are in
  `common.BENCHMARKS`, in `./x bench`, and in `bench/numbers.toml`; the 59 existing entries, all on the machine with
  the sig models, stay within 2 % of `main`'s file but `membench-code`'s, whose rise the human accepted in 6c with its
  route question open ([Speed](#speed));
- sim is faster in wall time than QEMU `-icount` and Renode on each of the six ELFs, by `./x bench-reference` on a
  quiet machine ([Speed](#speed)), or, where the author's machine can't be quiet, the measurement's plan is in the
  report and the merge waits for it;
- the costs of [Speed](#speed) are measured on the kernels and reported, a core clock switch's among them;
- `./x mutants --base b03eb41d7` runs, the milestone's first commit; its survivors go to the diff read;
- `./x gate` passes.

Out: the NVIC and interrupt-driven kernels (`A-irqbench-kernels`); the external connections; a run of K6 with the
core on the clock block's bus clock, and any crate interface for it ([Decisions](#decisions), 6); any change to the
firmware, the C model, or the competitors. So `clocks.c`'s header line, that the clock block feeds the core, stays as
the record of the item it ports, true of the competitors' table and not of sim's chip.

## How it works
```text
 firmware ──► word access at a ──► route ──► TIM0..TIM3, ADC, CLK: a target each, no bytes
                                                 │ callback: fields, wake_at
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
  k-th tick is at `ceil(k q / p)` cycles ([Time and clocks](sigbench-competitors.md#time-and-clocks)). The models
  keep every instant as a `BenchCycle`, a newtype of the bench cycles since reset, whose instant is its count ×
  6 250 ps; a slot is set only from one, so every instant a model wakes at is a bench edge by its type
  (`on-the-bench-grid`). An access of the 160 MHz core is a bench edge, and `BenchCycle::of` takes its instant
  exactly. A model event at a source's edge `x` takes effect at the bench clock's first edge at or after `x`, one
  `first_at_or_after` and one `edge` of `sim::time` at denominator 1. A count of a clock at a bench edge is the C
  model's count, which clocks.md's bench rule test proves ([How a clock is exact](clocks.md#how-a-clock-is-exact)).
  Where an event's source isn't the bench clock and another model counts a third clock at it, the exact edge and the
  bench edge differ; the bench edge is the spec's.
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
| `TIM0`..`TIM2` `update` | `TIM1`..`TIM3` `trigger` | `Pulses` | `EN` and `TRGEN`: start (`tim_fire`, :273); with `CAPSEL` 2, in a wake-up at the instant ([Two changes in one wave](#two-changes-in-one-wave)) |
| `TIM0` `update` | `ADC` `trigger` | `Pulses` | `EN` and mode 1: start a conversion |
| `TIM0` `start` | `ADC` `origin` | `Pulses` | mode 1's `τ` from the change's instant (:210) |
| `TIM0`..`TIM2` `output` | `TIM1`..`TIM3` `edge` | `Level` | counting with `CAPSEL` 2: capture `CNT` (`tim_output`, :187) |
| `TIM0`..`TIM3` `bus_update` | `CLK` `bus_updates` | `Pulses` | `SWF` set before the instant: `OVR` (:264) |
| `TIM3` `update` | `CLK` `switch` | `Pulses` | a write pending: the switch, `SWF`, the bus clock set (:275) |
| `CLK` `bus` | `TIM0`..`TIM3` `bus` | `Clock` | on `CKSEL` 3: `Edges::change`, the slot again |
| `CLK` `enr[n]` | `TIMn` `gate` | `Level` | none: the timer's callbacks read the input ([The registers](#the-registers)) |

That is 21 connections; the C lines cited are `sig_peripherals.c`'s. A timer pulses `bus_update` at an update only while
`CKSEL` is 3. The fixed clocks, the bench clock, 32.768 kHz, and 48 MHz, are `const` `Clock`s anchored at 0 in the
timers' module, never signals ([Decisions](#decisions), 4). The core's clock is the bench machine's 160 MHz input,
as on every test machine; no connection reaches the core ([Decisions](#decisions), 3 and 6).

### Two changes in one wave
A consumer that takes two changes in one wave takes them in the list's order, which `reactions-are-local`
([signals.md](signals.md#invariants-not-enforced-by-types)) makes invisible only where its reactions commute. The C
model fires one event at a time in a fixed order, so two of its rules hear the order; the Rust models state each so
that its result is the same in either order:
- **`CLK`'s bus update and switch at one instant.** When `TIM3` runs on the bus clock, its update pulses
  `bus_update` and `update` in one wave. The C model checks `OVR` (:264) before the switch (:275), and at one instant
  fires `TIM0` to `TIM3` in order (`earliest`, :542-552), so a bus timer's update sees `SWF` from before the
  instant. The rule: a bus update at `t` sets `OVR` only where `SWF` was set before `t`; `CLK` keeps the instant of its
  last switch, and a switch at `t` doesn't count.
- **A trigger and an edge at one instant.** A timer with `TRGEN` and `CAPSEL` 2 gets both at the previous timer's
  update: the previous timer's output rises at its period's start, and the same update triggers the start. The C model
  captures (:269, through `tim_output`) before the restart (:273). The rule: an edge at `t` captures the count of the
  run before a trigger's start at `t`, and nothing where the timer was stopped. A timer with `TRGEN` and `CAPSEL` 2
  takes a trigger by setting its slot to `t`, as agenda.md lets a reaction do (`wake-not-before-now`), and starts in
  that wake-up, after the wave: every edge of the wave sees the run before the start, in either order, and an access
  at `t` sees the started run, since the bus wakes the due models before a callback, as the C model's later access
  does. Every other timer starts in the reaction; no kernel sets both bits, so the kernels pay no wake-up for it.

Each rule's test runs its case on `BenchMachine` and on a test chip with the same state, targets, and models and the
list swapped, every read equal ([Tests that decide done](#tests-that-decide-done)).

### The timed events
| Kernel | Event | Built from |
|---|---|---|
| K1 | `TIM0`'s update on the bus clock every 1 ms, then 10 ms after a forced update | `Edges::at`, the slot; `EGR` resets the base |
| K2 | `TIM0`'s matches at 20 MHz, `TIM3`'s on 32.768 kHz; `CMPOK` | `Edges::at`; a `CCR` write that moves the slot earlier ends the run; `CMPOK` at `SR`'s read |
| K4 | a conversion 3 721 cycles after its start; `TIM0`'s update starts one | the converter's slot; `Pulses` into its reaction |
| K5 | `TIM1` started by `TIM0`'s update, its burst's matches and updates; `TIM2`'s capture per edge | `Pulses` and `Level` reactions; `Edges::at` on 48 MHz |
| K6 | `CLK`'s switch at `TIM3`'s update; `TIM0` on the bus clock across it | `Pulses` into `CLK`; `Clock` into the timers; `Edges::change` |

### The registers
Every register is a callback, both ways, as membench's bench blocks are: each sig target's view backs no bytes
(`BACKED` 0) and has one callback range over its 4 KB ([Decisions](#decisions), 5). The model's fields are the one
source of truth: a read computes its value from them at its instant, and the reset values are the fields' initial
values (`ARR` `0xFFFF_FFFF`, `ENR` 0xF), with no reset bytes to store. No wake-up or reaction stores a byte, so none
answers a recorded change for the core to test. Since no sig target backs bytes, `Bus::<BenchMachine>::READS_CHANGE`
stays false and membench's generated code is unchanged (`memory.rs:2119-2145`). An offset past a block's registers
reads 0 and ignores writes. While `ENR`'s bit of a timer is clear, the timer's `gate` input is low, and its callbacks
answer 0 and act on nothing; it keeps counting. The cost is a callback per poll of K4's `COUNT` and K5's `CAPN`, the
peripheral path that `sigbench` measures.

**A byte or a halfword access** is a bus fault, as 6b's blocks answer (`peripherals.rs:103-109`) and as QEMU's device of
the competitors takes only words. The C model has no width, and no kernel makes one; the plan excludes narrow reads
from the oracle, as [FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A latency in a model's own clock cycles",
asks of a plan whose oracle covers one side of an access-size rule. A unit test checks the fault of each width at
each block.

## The chip
`BenchMachine` gains the six blocks at `0x4041_0000`, above membench's five, which end at `0x4040_DFFF`
(`peripherals.rs:23-30`), so that membench's and sigbench's windows run on one machine ([Decisions](#decisions), 1).
Its state gains the sig models' fields beside `BenchPeripherals`; its description, sorted by base, gains the six
targets after membench's blocks; `Chip::MODELS` holds the four timers and the converter, and `Chip::CONNECTIONS` the
21. `Bus::ENDS_RUNS` follows: the bus derives it from a non-empty `Chip::MODELS` (`memory.rs:2112`). Since every
benchmark runs on `BenchMachine` ([one-bench.md](one-bench.md#one-bench-machine)), all 59 and sigbench's six run on
this chip, a chip that ends runs and has connections; the dummies stay. `CpuOnly` stays the bench machine's
`memories` and the chip of the core's and the loader's unit tests, which no benchmark names
([one-bench.md](one-bench.md#decisions), 1), so those unit tests don't see the sig models.

### What membench's callbacks pay
The draft's +12 % to +18 % on `membench-registers` was the spike's measurement, whose chip gave each of membench's five
blocks a model with a slot that never falls due ([The chip with a slot](spikes/agenda-end-bit.md#the-chip-with-a-slot)),
so that every register access took the watched leaf. In the built code, a target's leaf is watched only where the chip
ends runs and the target has a model, has connections, or consumes one (`Leaf::WATCHED`, `memory.rs:1552-1556`);
`Pick` (`memory.rs:1663-1691`) gives every other target `read_plain` and `write_plain` (`memory.rs:1716`, `:1772`),
the leaf of a chip with no model. Membench's blocks have no model and no connection, so their callbacks keep that
leaf: no load of `Agenda::moved` before the callback, no fold of the end after it, and no instant computed for the
leaf. That is feature 5's "a callback on a target with no slot unchanged" ([agenda.md](agenda.md#decisions), 19). With
every sig register a callback and no sig target backing bytes, `READS_CHANGE` stays false, so the generated code of
membench's windows is the same instructions.

Two costs of the one machine lie outside the leaf and the generated code. Since every benchmark runs on it, they reach
every helper access of all 59, not only membench's register accesses. The milestone's profile measured both on
scratch chips of feature 7's shape, against 6c's tree before the profile's candidates
([profile-report.md](profile-report.md#feature-7s-shape)):
- **The end bit.** With `Bus::ENDS_RUNS`, the engine's helpers test the end bit of an answer that carries a change
  (`sim-engine/src/native.rs:721`, `:826`, `:833`; `code.rs:242`, `:245`), a test and a branch. The spike measured
  the chip-wide costs of a chip that ends runs, this among them, at +1.9 % at most on the plain windows. The profile's
  chip with one model of no target measured +8.55 % on `membench-code-calls` and +10.5 % on
  `membench-registers-writes`, almost all of it a frame that the call on the helpers' fault path forced onto every
  access. Candidate 1, the refused transfer by a tail call, removes that frame, and 6c took it
  ([one-bench.md](one-bench.md#decisions), 10): with it, the same chip measured +0.22 % and +0.01 %, CoreMark +1.10 %
  (the block writer's cold paths), and all 59 +0.24 %.
- **The record's emptying.** On a chip with connections, `Bus::FRESH` empties the record at the start of every bus
  access (`memory.rs:2307-2319`), so that an access that faults before a delivery records nothing: a store of 16 bytes
  in `Bus::parts`, every target's. The spike's chip had no connections and kept the record, one of the three choices
  that held its plain windows within 2 %. The profile's chip with one connection, the tail call applied, measured 2.0
  host instructions per helper access: `membench-code-calls` +2.60 %, `membench-registers-writes` +2.64 %,
  `membench-registers-poll-short` +2.26 %, and all 59 +1.23 %.

Estimate: the end bit within the profile's +0.24 % on all 59, and the emptying about +2.6 % on the windows of many
helper accesses, `membench-registers-writes` and `membench-code`'s among them, over the 2 %. The author measures both
first, on all 59 on the machine with the six targets, the models, and the connections, every slot empty, before the
models' behavior is built ([Speed](#speed)). A miss is never a reason to split the machine
([Decisions](#decisions), 1); it is the human's choice, kept open until the measurement
([Decisions](#decisions)): limit the emptying to the accesses of targets that deliver or are watched, as a
chip with no connection keeps the record (`memory.rs:2307-2319`), the profile's candidate 3, a change of `sim` whose
cost is that a faulted access of a plain target may see an earlier access's record and change the code needlessly, as
the spike's chip accepted; or accept the rise in `bench/numbers.toml`.

### The runners
6c's runners stay as they are ([one-bench.md](one-bench.md#one-bench-machine)): one `bench` (`./x bench-reference`) and
one `profile` (`./x bench` and the speed check), both on `BenchMachine`, and one speed table,
`[workspace.metadata.gate.speed]`. No runner, table, or build function chooses a machine, so sigbench's ELFs need no
runner change. Two lists change so that sigbench runs:
- `common.BENCHMARKS` (common.py:16-17) gains `build.SIGBENCH` last; `./x bench --write` then puts its six into
  `bench/numbers.toml`'s `[elfs]`, the one test pattern's list.
- `reference.simulators_of` (reference.py:55-57) leaves out only Unicorn, for irqbench; for `sigbench` it gives sim,
  QEMU `-icount`, and Renode only, since plain QEMU and Unicorn have no instant
  ([The time base](sigbench-competitors.md#the-time-base)). The guard of sigbench on plain QEMU (`reference.sig_guard`)
  stays.

## Public API
None. The bench models are test hardware of the benchmarks, as 6b's.

## Crate interfaces
- `sim-model-bench`: `BenchMachine`'s public items stay; its private fields gain the sig models. Crate-private: the
  module `sig` with `Timer`, `Converter`, and `ClockBlock`, plain types whose `Default` is the reset state, whose
  register functions take the access's `BenchCycle`, and their `MemoryView`s of no bytes; `BenchCycle`; the connection
  types; `SIG_PERIPHERALS`, `0x4041_0000`, the one place in Rust that names the window and its offsets.
- The benchmark test's data for `sigbench`, no test code ([one-bench.md](one-bench.md#the-list)): its six ELFs in
  `bench/numbers.toml`'s `[elfs]`; its expected file by one `include_str!` of `bench/firmware/sigbench/expected.txt`
  under the word `sigbench` in `list.rs`'s `EXPECTED`, the expected-file rule by build list that
  `common.expected_file` already follows; its stored cycles in the one
  `crates/sim-model-bench/tests/benchmarks/cycles.rs` ([Tests that change](#tests-that-change)).
- The lists of [The runners](#the-runners); nothing in `sim`, `sim-engine`, or `sim-model-cortex-m` changes, unless
  the human limits the record's emptying ([What membench's callbacks pay](#what-membenchs-callbacks-pay)).

## Invariants not enforced by types
- **`reactions-are-local`** ([signals.md](signals.md#invariants-not-enforced-by-types)), at the two consumers that take
  two changes in one wave ([Two changes in one wave](#two-changes-in-one-wave)). Exit: a breach makes a wave's result
  depend on the list's order. Tests: each rule's case with the list swapped.
- **`wake-not-before-now`** ([agenda.md](agenda.md#invariants-not-enforced-by-types)): a callback's start, compare, or
  conversion sets its slot after the callback's instant, since each falls a bench edge or more after it. Exit: sim's
  debug assertion in the leaf after each callback (`memory.rs:1901`), tripped by sim's own test
  (`crates/sim/tests/unit/agenda.rs:292`).

`on-the-bench-grid` is the type `BenchCycle`'s ([How it works](#how-it-works)), and an access's instant comes in
order by `changes-in-order` ([signals.md](signals.md#invariants-not-enforced-by-types)); the models add no debug
assertion of their own.

## Tests that decide done
- **Oracle:** each `sigbench` ELF of the gate's build passes the one pattern's four checks as an entry of `[elfs]`
  ([The checks](one-bench.md#the-checks)): whole with the fast path on and off, `r0` 1, its lines of `expected.txt`
  unedited, its cycles at its three stops equal to the stored ones; and sliced on and off, every 10 000 cycles and at
  seeded deadlines, equal to the whole run in output, `state()`, the chip, and `cycles()`. No test logic changes: the
  entry, its stored cycles, and its expected file's `include_str!` are the data of
  [Tests that change](#tests-that-change) ([Decisions](#decisions), 7).
- **The hand-worked cases**, each a unit test in `src/sig/tests.rs`, through a `Bus<BenchMachine>` that wakes to each
  row's instant before its access, as `Core::wake` does, at `c × 6 250` ps for the row's cycle `c`, each read against
  the C model's value. "time backwards" has no bus form, since sim's time never runs back
  (`changes-in-order`, whose tests are `clock_input.rs`'s); "the removed blocks" is the route's bus fault.
- **The order-free rules** ([Two changes in one wave](#two-changes-in-one-wave)), each on `BenchMachine` and on a test
  chip with the list swapped: "a bus timer's update under `SWF`" with `TIM3` on the bus clock (`TIM3.CTRL 7`), so
  that its bus update and its switch fall in one wave; and the chain with `TIM2` at `TRGEN` and `CAPSEL` 2 (`0x2D`),
  once with `TIM2` stopped and once running at `TIM1`'s update. Each read is the C model's.
- **The narrow accesses:** a byte and a halfword read and write at each block, each a bus fault.
- **The events:** one call of each kernel's ELF gives feature 2b's events per call
  ([The mix's shares](sigbench-competitors-report.md#feature-2b)): 9 wraps; 21 matches; 117 codes; 96 captures; 4
  switches, 21 wraps of `TIM0`, and 4 of `TIM3`.
- **Differential, against the C model** ([Decisions](#decisions), 4): seeded traces of accesses at bench
  instants over the kernels' configurations, each read's value from the C model, committed as text under
  `crates/sim-model-bench/tests/data/`; a C driver beside `test_sig_peripherals.c` regenerates them in
  `./x test-tools tools/bench`, which fails on a difference, and a unit test replays each on the Rust models, every read
  and the event counts compared. The configurations include both order-free rules: `TIM3` on the bus clock across a
  switch, and a timer with `TRGEN` and `CAPSEL` 2. The traces leave out the open rules ([Risks](#risks)): the driver
  writes no `CTRL` that changes `CKSEL` or `TRGEN` while `EN` is set; and it includes `sig_peripherals.c`, so it reads
  `tim_next` and steps the events up to each access's instant one at a time, and drops a trace in which a timer's
  update triggers the next timer at the instant of that timer's own event, moving to the next seed.
- **No allocation** in a warmed run: a unit test in `src/sig/tests.rs`, a small Thumb program on a
  `CortexM<BenchMachine>` that does each kernel's work in a loop (`TIM0` on the bus clock across a switch, a
  conversion triggered and back to back, the chain's captures, a compare moved earlier), run once to warm, then counted
  over 200 runs with `sim_test_support::allocations` at 0, as `sim-model-cortex-m`'s `tests/unit/allocations.rs`. The
  benchmark binary can't count: linking `sim-test-support` brings the unit tests' watchdog, which the benchmark binaries
  don't link ([testing.md](../../architecture/testing.md)).
- Every new region at 100 % coverage; the 59 benchmarks pass the pattern with their stored cycles and their lines
  unedited.

### Tests that change
Each drafted by the author uncommitted, for the human's approval ([Decisions](#decisions), 7). Each follows from
sigbench joining `./x bench` on the bench machine; every existing assertion and stored value keeps its value:
- `tools/bench/test_membench.py:244-264`, which keeps `SIGBENCH` out of `common.BENCHMARKS`, then checks that it is in,
  after `IRQBENCH`; and its docstrings.
- `crates/sim-model-bench/tests/benchmarks/list.rs:17-31`, `EXPECTED`, which gains the word `sigbench` and its
  `include_str!` of `bench/firmware/sigbench/expected.txt`, as one-bench.md's rule foresees
  ([The verdict](one-bench.md#the-verdict)); `tools/bench/test_expected.py` already lists sigbench's word.
- `crates/sim-model-bench/tests/benchmarks/cycles.rs`, which gains sigbench's six stored triples, first measured here,
  a baseline as irqbench's were in 6c; the 59 entries unedited.
- `crates/sim-model-bench/tests/unit/main.rs:41-50`, which checks that membench's five blocks end the description,
  then checks that the eleven blocks do, membench's five and then the six sig blocks.

## Speed
- **The 59 benchmarks.** All 59 run on the machine with the sig models, as sigbench does, with their generated code
  unchanged, and pay the end bit and the record's emptying on every helper access
  ([What membench's callbacks pay](#what-membenchs-callbacks-pay)). The profile's numbers say what to expect
  ([profile-report.md](profile-report.md#feature-7s-shape)): a model with no target cost +8.55 % on
  `membench-code-calls` and +10.5 % on `membench-registers-writes` before candidate 1, which 6c took, and +0.24 % on
  all 59 after it; `FRESH`'s emptying with a connection costs +2.60 % and +2.64 % more, +1.23 % on all 59.
  **Target:** each window within 2 % of `main`'s file (983c36404), the milestone's, as 6c's, and the generated code's
  count equal to c1b1c9a04's; the report lists each window's rise against `main`'s file and against c1b1c9a04's.
  `membench-code`'s nine windows are already 4.75 % to 10.62 % over `main`'s, a rise of 6c the human accepted for now
  with the route's solution open ([Open](README.md#open)); feature 7 reports what it adds to them and doesn't take that
  question. A miss goes to the human's choice ([Decisions](#decisions), 1; [Decisions](#decisions)). **The
  plan, first:** the machine with the six targets, the models, and the connections, every slot empty, before the
  models' behavior: `./x bench main` and `./x bench c1b1c9a04` on all 59, and the end bit's and the emptying's host
  instructions per helper access in the helpers' listings, beside the profile's 0 and 2.0.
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
    listing as the spike did, and the callbacks per kernel, the polls of `COUNT` and `CAPN` among them;
  - a run ended early (718) and the stepping version's first stops, per kernel;
  - `Edges::at` (50), `Edges::change` (220), and `Edges::count`, whose division `K1` and `K6` pay per `CNT` read on
    48 MHz ([Risks](#risks));
  - an access's instant at denominator 1, which every callback now computes (16, [clocks-report.md](clocks-report.md));
  - the record's emptying and the end bit per helper access, on the kernels and on all 59
    ([What membench's callbacks pay](#what-membenchs-callbacks-pay)).
- **A core clock switch**, measured with a scratch change in the author's worktree, never committed, that connects
  `CLK`'s `bus` to the core in K6: the run that the change ends and the access's instant at denominator 3, beside
  clocks.md's measurement ([Decisions](#decisions), 6). The report gives its numbers and the command that measured
  them.
- **What it reports:** each ELF's window, generated and Rust, in `bench/numbers.toml`; the table of costs above; the
  wall times against the competitors; host instructions per event per kernel, the milestone's per wake-up, per change,
  and per callback's check ([Targets](README.md#targets)).

## Risks
- `memory.rs:2307-2319`: the record's emptying, about +2.6 % on the windows of many helper accesses, over the 2 %, and
  the end bit, +0.24 % on all 59, by the profile's scratch chips; measured first; a miss goes to the human's choice
  ([What membench's callbacks pay](#what-membenchs-callbacks-pay)).
- `time.rs:344-361`: `Edges::count` (`signal.rs:328-336`) calls `edges_through`, a `u128` division at 48 MHz's
  denominator 3, on every `CNT` read; K1's 64-bit time reads poll `CNT` of `TIM0` and `TIM1` on the 48 MHz bus clock.
  [FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "A u128 division per clock conversion", records its cost and
  says to convert once per change of the clock. The author measures it; a reciprocal path in `edges_through` changes
  `sim::time` and goes to the human.
- The gate's mix is one sequence, 627 M cycles: in `./x bench` under callgrind it takes minutes
  ([Decisions](#decisions), 4). The benchmark tests run it in the release profile in a few seconds.
- Open rules, which no kernel reaches and the spec leaves open: a `CTRL` write that changes `CKSEL` or `TRGEN` while
  `EN` is set stops and restarts in one operation (`sig_peripherals.c:328`), two edges that sim's `Level` delivers as
  none; and a trigger that restarts a counting timer at the instant of its own event, which the C model drops by its
  fixed order (converter, `TIM0` to `TIM3`, `:542-562`) and sim fires, since the wake-ups of an instant come before its
  waves. They stay open, and the traces leave them out ([Decisions](#decisions), 4).
- `memory.rs:1901`: a callback never sets its own slot at or before its instant (agenda.md's Decisions, after the
  design read's fold), where `wake-not-before-now` lets a reaction set it at its instant; a start, a compare, and a
  conversion all fall after it on the bench grid, which the debug build checks. `view.rs:247` is `wake-has-a-slot`'s
  site: `CLK` holds no slot, so its callbacks and reactions never call `View::wake_at`.
- Each start of a timer or a conversion during a run that moves the head earlier ends the run (718), and its first
  in a block pays the stepping version's first stop, 9 455 to 29 960 host instructions
  ([agenda.md](agenda.md#risks)); a kernel call starts a few blocks.
- The C model and the Rust models are two models of one behavior: the hand-worked cases, the traces, the events, and
  the checksums check that they agree; a difference goes to the spec's rule, not to a test's edit.

## Mechanisms added, each with what it replaces
- The sig models on `BenchMachine`: none; the bench machine keeps membench's blocks and the dummies.
- `BenchCycle`, the models' instants: a debug check of the bench grid in each wake-up and callback.
- The traces and their C driver: none.

## What it deletes
Nothing of code. The lines that keep `sigbench` out of `./x bench` change: `build.py:96-102`'s comment,
[sigbench-competitors.md](sigbench-competitors.md#how-it-works)'s "until feature 7", and the tests of
[Tests that change](#tests-that-change). [K6 on the competitors](sigbench-competitors.md#k6-on-the-competitors)'s last
sentence, that in sim the core's clock changes with the clock block, changes to sim's: the core runs at 160 MHz in
every kernel ([Decisions](#decisions), 3 and 6).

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
3. **The core on the 160 MHz bench clock in every kernel.** Why: one guest instruction per bench cycle on every
   competitor (the human's decision of 2026-12-09), so that the wall-time comparison compares like work. Its separate
   test of K6 with the core on the bus clock: replaced (2026-12-14, on the design read) by 6.
4. **The rest as drafted:** the fixed clocks as `const`s of the module; the differential test, seeded traces from a C
   driver in `./x test-tools` and a Rust replay; the mix in `./x bench`, its callgrind minutes measured and reported;
   the two open rules of the C model recorded open and kept out of the traces. Why: each as the draft argued it; the
   alternatives were `CLK`'s outputs as 12 connections more, the hand-worked cases alone, the mix out of `./x bench`,
   and Rust models that follow the C model's fixed order. Its plain mirror bytes for `COUNT`, `CAPN`, and the
   configuration registers: replaced (2026-12-14, on the design read) by 5.

The human's, 2026-12-14, on the design read:

5. **A callback for every sig register**, as membench's bench blocks have: the sig targets back no bytes, so
   `Bus::<BenchMachine>::READS_CHANGE` stays false and membench's generated code is unchanged; the model's fields are
   the one source of truth and its reset values their initial values; no stores in wake-ups or reactions, so no
   recorded changes for the core to test. The cost is a callback per poll of `COUNT` and `CAPN`. Why: mirror bytes
   turned `READS_CHANGE` on for the shared machine, changing `membench-registers`' code, wrote each fact twice, and
   left the reset bytes unstored.
6. **No K6 variant with the core on the bus clock**, and no crate interface for it; the core stays at 160 MHz in every
   kernel, and a core clock switch's cost is measured with a scratch change in the author's worktree, uncommitted, its
   numbers and command in the report. Why: features 4 and 5's `clock_input.rs` tests cover a core clock switch's
   correctness, and K6's lines are in the bench clock's units and don't depend on the core's clock.
7. **Sigbench's benchmark tests in new files**, so that the oracle files `tests/benchmarks/cycles.rs` and `main.rs`
   don't change; `tools/bench/test_machine.py:13-18` and `tests/unit/main.rs:41-50` change, drafted, with the human's
   approval later. Why: an oracle file changes only where nothing else can carry the test. Replaced (2026-12-14) by
   feature 6c's one test pattern ([one-bench.md](one-bench.md#one-test-pattern)): sigbench's six are entries of the
   list, with their stored cycles and their lines, in no file of their own.

For the human 1, how the gate runs the new benchmark files: replaced (2026-12-14) by feature 6c's one test pattern,
which runs every benchmark in `sim-model-bench`'s one target `benchmarks`, so no second target or `mod` line is asked.

## Changes after the design read
1. The two reaction rules that hear the order within a wave are order-free
   ([Two changes in one wave](#two-changes-in-one-wave)): a bus update sets `OVR` only where `SWF` was set before its
   instant, and a timer with `TRGEN` and `CAPSEL` 2 starts at a trigger in a wake-up at its instant, after the wave's
   edges; `reaction-order-in-clk` is deleted, its case a test with the list swapped.
2. Mirror bytes turned `READS_CHANGE` on for the shared machine: every register a callback (Decision 5).
3. Mirror bytes wrote each fact twice: the fields are the one source of truth (Decision 5); `mirrors-are-fields` is
   deleted.
4. The reset bytes went unstored: the reset values are the fields' initial values (Decision 5).
5. K6 with the core on the bus clock needed a rule for an access off the bench grid: the test is gone (Decision 6), and
   the finding falls away with it.
6. `BenchCycle` carries `on-the-bench-grid` in place of a debug check; `instants-in-order`, which repeated
   `changes-in-order`, is dropped; the note adds no debug assertion of its own.
7. The traces' exclusion of the open rules is named: no `CTRL` write that restarts, and the driver includes the `.c`
   to read `tim_next`; the order-free rules' cases are in the traces.
8. The runners: `build.machine` and `reference.simulators_of` are listed as changes.
9. A byte or a halfword access is a bus fault, and the plan excludes narrow reads from the oracle, with its test.
10. No allocation: a unit test with a small program, since the benchmark binary can't link the counting allocator.
11. `Bus::ENDS_RUNS` is derived; `wake-not-before-now`'s site is `memory.rs:1901` and `view.rs:247` is
    `wake-has-a-slot`'s; `clocks.c`'s header line stays as the competitors' record and K6's sentence of
    sigbench-competitors.md is in [What it deletes](#what-it-deletes); `Edges::count`'s risk cites
    FAILED_APPROACHES.md.
12. Speed restates what membench pays with every register a callback, measured first with every slot empty, the
    human's choice kept for a miss.
13. Sigbench's benchmark tests in new files, so that the oracle files don't change (Decision 7), and the tests that
    change listed.

## Changes after feature 6c
1. One bench machine: all 59 and sigbench's six run on the machine with the sig models; the sentence that kept the
   CPU-only machine and the dummies as they were is gone ([The chip](#the-chip)).
2. The runners: 6c's one `bench` and one `profile` on `BenchMachine` and one speed table; `build.machine`, the
   bench machine's examples, `RUNNERS`, and the per-machine speed table are 6c's deletions, so only
   `common.BENCHMARKS` and `reference.simulators_of` change ([The runners](#the-runners)).
3. One test list: sigbench's six are entries of `[elfs]`, with one `include_str!` under the expected-file rule and
   their stored cycles in the one `cycles.rs`; the files of their own and For the human 1 are gone, and
   `test_machine.py`, deleted in 6c, left the tests that change ([Tests that change](#tests-that-change)).
4. Speed: the 59 measured on the machine with the sig models against `main`'s file and c1b1c9a04's, the profile's
   numbers as the expectation, `membench-code`'s open route question named; the `FRESH` choice is For the human 1.
5. Re-anchored to c1b1c9a04, the oracle tests in `sim-model-bench` alone, Embench's expected file among them.

The human's, 2026-12-14, after the rewrite for feature 6c:
- `Bus::FRESH` empties the changed-code record only where a target delivers changes (the profile's candidate 3),
  built in this feature, its emptying removed on 2026-12-16 (below). Why: without it `membench-registers-writes` goes
  over 2 % once sigbench's connections exist; an access to a target that delivers nothing then pays nothing, and a
  faulted access to a plain target may discard code it didn't need to, rare, as feature 5's spike chip accepted.
- The target: every window within 2 % against `main`, membench-code excepted (its route question stays open in the
  milestone's [Open](README.md#open)), reported against main's file and against feature 6c's.

The human's, 2026-12-14, on the first measurement ([bench-models-report.md](bench-models-report.md)) and its spike
([general-tail-call.md](spikes/general-tail-call.md)):
- **The general path by a tail call:** the helpers reach a watched or wired leaf's general path by a tail call from
  `Bus::read_quick` and `Bus::write_quick`'s `General`, a load's instant from the context's new field `before`, and
  the context's size assertion (`crates/sim-engine/src/native.rs:1366`) from 65 872 to 65 888, as the spike built
  them. Why: without it every helper kept a frame for the sig targets' leaves, all 59 +14.68 % against c1b1c9a04; with
  it +1.50 %.
- **No route change in this feature:** the route's cost, `membench-code`'s rise from 6c and `membench-registers`' from
  the six windows and the stored sum, moves to feature 8 ([README](README.md)), which the human discusses first. The
  target: every window within 2 % against `main`, `membench-code` and `membench-registers` excepted, both reported
  against `main`'s file and c1b1c9a04's. Replaces the target above for `membench-registers`.

The human's, 2026-12-15, on the author's report ([bench-models-report.md](bench-models-report.md)):
- **A stop that also changes `CKSEL`** holds the count of the source the timer ran on, sim's rule; the C model
  follows it (`sig_peripherals.c`), with a case of its own in its tool test, and the traces take the case back. Why:
  the C model's held count mixed the new source's count with the old one's base.
- **Delivery only where an operation set an output**, in this feature: a producing target's callback that sets no
  output delivers nothing; only changes are delivered either way, so no behavior changes. Why: the delivery was about
  40 % of every timer poll.
- **The drafted changes of other authors' tests** (`test_membench.py`, `list.rs`, `cycles.rs`, `tests/unit/main.rs`,
  `peripherals/tests.rs`), the three beyond [Tests that change](#tests-that-change) among them: approved.

The human's, 2026-12-15, on the diff read:
- **`Output` and `Input` equal and hashed by their values,** `sets` and `seen` apart, and `set` and `pulse` `const`:
  approved. The rule that an output changes only by `set` or `pulse` is the named invariant `output-changes-by-set`
  (signals.md), with a debug check on the general path: a debug build panics where a connection's output changed while
  its sets equal its input's seen.
- **The events per call** are checked by the one test pattern for each sigbench kernel against feature 2b's table,
  through a public read-only accessor on `BenchMachine` of its sig models' event counters.
- **The stage's save and restore of the resume** (`block.rs`) and `Resume::stage`: removed. The context's size
  assertion changes with them. Nothing runs on the code stack between an ended run's exit and the copy's entry, the
  named invariant `stage-stays` (route.md).
- **The four compile-time checks of the fixed clocks** (`sig.rs`): approved.
- **`./x bench-reference`** runs after feature 8, not before feature 7's merge.

The human's, 2026-12-15, on the author's report after the diff read's fixes:
- **The clock block's check per callback,** 21 host instructions, one over feature 5's budget of 20
  ([agenda.md](agenda.md#decisions), 19): accepted. Why: its 8 connections, and the block is written only at a clock
  switch, 4 times a K6 call.
- **The cold copies' end exits** (31 survivors in `emitter.rs`, `translate/memory.rs`, `translate/mod.rs`, and
  `block.rs`): skips, each with the reason. Why: deleting the end exit makes the copy leave by its raise exit, and
  the next run goes on from the same state; no test can observe the difference.
- **The boundaries table's room check** in the engine's `place`, which no test reached: decided from the code in this
  feature. A boundary takes more arena than the table's 48 bytes of room for it (a `NOP`'s, the fewest, 55), so the
  arena always fills first: the check, `Boundaries::fits`, and `TranslationCache::fits` are removed as dead code, and
  the other author's test that named it takes a name and a comment that say what it shows.

The human's, 2026-12-16, on feature 8's mutation run ([page-table-report.md](page-table-report.md#the-mutation-run)):
- **The record's emptying removed.** `fresh` and its picks (`Pick<Fresh>`'s `FRESH`, `kept`, `emptied`) are gone
  from `memory.rs`, as dead code. Why: `watched_general` always writes the record before it returns, its callback's
  fault included, so emptying it first changes nothing; the only fault before it, `Parts::wired`'s, needs a region
  shorter than the layout, which `region-is-the-layout` rules out. The mutation run kept its mutants on a quiet
  machine, and every test of the four crates passed without it. A target that delivers nothing still keeps the
  record, as decided on 2026-12-14; an address no window holds still empties it on a chip with connections.
