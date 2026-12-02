# Feature 6b: the bench peripherals as targets in sim

Status: draft for the design read. Milestone: [memory-access](README.md). Concept: [concept.md](concept.md), whose
[peripheral API](concept.md#the-peripheral-api) the models implement. Builds on feature 4
([helper.md](helper.md)), whose helper takes every access to its target, and on feature 6a
([bench-peripherals-competitors.md](bench-peripherals-competitors.md)), whose firmware, fixed base, shared
behavior, and expected lines it takes as they are.

Oracle tests: 6a's commit, `bench/firmware/membench/expected.txt` (the `membench-registers` lines), slicing (the
system tests' rule, [testing.md](../../architecture/testing.md#system-tests-the-engine-configurations-and-the-system)).

## Goal
The bench peripherals become models of the agreed `MemoryMapped`, targets of a bench machine of their own, and
`membench-registers` runs on it in `./x bench` with sim's first slow-path numbers, its baseline for the fast path
([README](README.md#goal)). The CPU-only machine stays as it is for the ISA tests and the other benchmarks. Done when:
- `BenchFlag`, `BenchCounter`, `BenchFifo`, and two `BenchPort`s answer the translated code's accesses through feature
  4's helper, and an access to one doesn't end the block;
- every `membench-registers` ELF passes its verdict on the bench machine with 6a's lines unedited, polls lines
  included, in the benchmark tests with its stored cycles, and a run split into slices ends as one run;
- `bench/numbers.toml` holds the new entries, and the other benchmarks' entries are unchanged;
- `./x gate` passes.

## Public API
None new. The models implement `sim::memory::MemoryMapped` as feature 3 agreed it, word for word; they are test
hardware of the benchmarks, not an API a user writes against. Their crate is `sim-model-bench`
([Decisions](#decisions)).

## Crate interfaces
- A crate `sim-model-bench`, depending only on `sim`, as the coding guidelines' layer rule asks of a peripheral
  crate: `BenchFlag`, `BenchCounter`, `BenchFifo`, `BenchPort`, each `Clone`, `Debug`, `PartialEq`, `Eq`, and
  `Default` (its reset state), and `impl MemoryMapped`; `BenchClock`, the five peripherals' shared count of accesses,
  and `BenchPeripherals`, the five and their clock.
- `sim_model_cortex_m::testing::BENCH_PERIPHERALS`, `0x4040_0000`, 6a's fixed base; the offsets are bench-board.md's.
- `sim_model_cortex_m::testing::BenchMachine`: `CpuOnly`'s flash and SRAM and a field `bench` of `BenchPeripherals`,
  public as `flash` and `sram` are, so a harness reads them without an access; `BENCH_MACHINE`, its description, the
  CPU-only machine's two targets and the five peripherals', `peek: None`; `bench_machine`, as `cpu_only` builds the
  CPU-only machine.

## What each item becomes
| Today | Becomes |
|---|---|
| `CpuOnly`, `CPU_ONLY`, `machine` (testing.rs:34-121) | unchanged |
| none | `BenchMachine`, `BENCH_MACHINE` (seven targets, sorted by base), and `bench_machine`, the peripherals in their reset state |
| `MEMBENCH` in the benchmark tests (`crates/sim-model-cortex-m/tests/benchmarks/`) | the `membench-registers` ELFs too, on the bench machine, each with its stored cycles |
| `testing::cpu_only` (testing.rs:81) for every benchmark ELF | `bench_machine` for `membench-registers`, `cpu_only` for every other |
| `bench/numbers.toml` | the `membench-registers` entries; every other entry as it was |

## How it works
```text
 load, store ──► access::<I> ──► Armv8m::align ──► Soc::read, ::write ──► route (7 windows)
                                                                              │
                         BenchFlag, BenchCounter, BenchFifo, BenchPort x 2 ◄──┘
                         MemoryMapped::read, ::write (offset, width)  ──► BenchClock: count + 1
```
- **The path is feature 4's.** The translated code calls the helper for every access, and the helper returns to the
  code; nothing ends a block at a peripheral, so the milestone's "an access to one doesn't end the block" holds by the
  path, not by a mechanism of this feature.
- **A model** matches the word offset; a narrower width is a `BusFault`, an offset that names no register reads 0 and
  ignores a write, and the behavior is 6a's
  [Behavior the models share](bench-peripherals-competitors.md#behavior-the-models-share).
- **Time** is the bench peripherals' own access count, as on the competitors (6a's Decisions): each word access to any
  of the five happens at the `PCLK` cycle that counts the accesses before it, then `BenchClock` rises by one. Every
  time-dependent value is a function of that count; the access's instant plays no part. No model schedules an event
  and none moves a run's deadline, which the milestone leaves out. `BenchFlag` keeps the count at which `F` sets,
  `BenchCounter` the count of its last restart and of the last read that cleared `WRAP`, by 6a's rules. An unaligned
  access to them is UNALIGNED before the route, since `0x4040_0000` is Device memory (feature 4's alignment).
- **The fixed base.** `BENCH_PERIPHERALS` and `bench_regs.h` name the same constant; a firmware that reached no
  model would fail its checksum.
- **A machine of their own.** Only `membench-registers` runs on the bench machine; the ISA tests, CoreMark, the
  Embench kernels, and the other membench benchmarks keep the CPU-only machine with its two windows.
- **The benchmark** joins `./x bench` and the speed check as feature 2's did: its ELFs are in `tools/bench/build.py`
  since 6a, and the tests and `bench/numbers.toml` take them here.

## What can be built beside feature 4
The crate and its unit tests need only feature 3's `MemoryMapped` and `Access`, which are on the branch: the author
may write them while feature 4 is built. The bench machine in `testing.rs`, whose descriptions feature 4 edits, the
benchmark tests, and `bench/numbers.toml` wait for feature 4's commit.

## Invariants not enforced by types
- `description-sorted`, `even-ends`, and `route-index` hold for the bench machine's seven windows; their tests per
  description take the new description.

## Tests that decide "done"
- Oracle tests: 6a's `membench-registers` lines of `expected.txt`, unedited, polls lines included; slicing: each
  `membench-registers` ELF run split at every 10 000 cycles, and at deadlines from a fixed seed, ends with the same
  output, `r0`, guest cycles, and models' state as one run.
- New, the author's first commit:
  - Per model: every register's reset value, 0; each register written and read back; a narrower width a `BusFault`
    that doesn't count as an access; an offset that names no register 0 and no effect.
  - Time, at access counts worked out by hand, the same cases as 6a's test of the C model
    ([its tool tests](bench-peripherals-competitors.md#tool-tests)): `BenchFlag.STATUS` one access before and at
    `START` plus `DELAY`, `DELAY` 0, a W1C before and after `F` sets; `BenchCounter.VALUE` across a reload, after a
    `RELOAD` write and an `EN` set, held while `EN` is clear, `WRAP` cleared by the read that returns it and read once
    after two reloads, `UP` at 2^32 accesses; `BenchFifo`'s sequence with `READY` set, its zeros without, and a
    `READY` write within it; `BenchPort.SETCLR` with a bit both set and cleared; an access to one peripheral advances
    the clock of the others.
  - The path: a guest loop of N reads of `BenchCounter.UP` gives N consecutive counts; the same loop enters its block
    as often as the same loop on SRAM.
  - The description tests of the bench machine's seven windows.
- `./x bench`: the benchmark tests pass with their stored cycles; the coverage of the new crate is 100 % of regions.

## Speed
The models cost what feature 4's path costs any target, about 250 host instructions an access, and a `match` on the
offset. Only the bench machine has seven windows, so only `membench-registers` pays the wider route's bisection; the
CPU-only machine keeps its two windows, and the other benchmarks' numbers, every column, stay as they are.
`membench-registers`' first numbers are its baseline (README, "Goal").

## Risks
- Two models of one behavior (the C model of the competitors and the Rust): the checksums and polls lines are the only
  check that they agree, and only on what the kernels reach. A disagreement goes to the reconciling of bench-board.md's
  behavior, not to a test's edit.
- Feature 4's author edits `testing.rs`; this feature rebases onto it.

## Mechanisms added, each with what it replaces
- The bench peripheral models, their clock, and their crate: none.
- The bench machine: none; the CPU-only machine stays every other benchmark's.
- `BENCH_PERIPHERALS`: none; it is 6a's fixed base.

## What it deletes
Nothing.

## Decisions
The human's, 2026-12-02, on the draft's two questions:
1. **Where the models live.** A crate `sim-model-bench` that depends only on `sim`. Why: the coding guidelines' layer
   rule says a peripheral crate depends only on the peripheral API, and a model inside the core's crate could reach
   the core; the crate is also the first of its kind, which shows the rule in code before the STM32U585's
   peripherals. It joins the mutation run as a group of its own, its own tests its test package.
2. **A bench machine of its own**: the CPU-only machine plus the bench peripherals, used by `membench-registers`; the
   CPU-only machine stays unchanged for the ISA tests and the other benchmarks. Why: the wider route then costs no
   other benchmark anything, where one machine for all would have cost every benchmark an estimated 2 to 4 % of its
   `rust` column.

The lead's, 2026-12-03, on the models' time (6a's
[Decisions](bench-peripherals-competitors.md#decisions)):
3. **One count for the five peripherals**, `BenchClock`. An access sees the count of the accesses before it, then
   the count rises by one.
4. **The counters advance only on accesses to the bench peripherals.** Why: every kernel's wait loop makes them,
   since each poll is an access.

## Changes after the design read
The lead's, 2026-12-03, from 6a's design read: the models follow 6a's rules for every open edge (the reset values,
a read at exactly `START` plus `DELAY`, the steps from a restart, which `CTRL` writes restart, `WRAP` after two
reloads, `READY` and the sequence), and the time tests are the same hand-worked cases as 6a's test of the C model
([Behavior the models share](bench-peripherals-competitors.md#behavior-the-models-share)).
