# Feature 6b: the bench peripherals as targets in sim

Status: draft for the design read. Milestone: [memory-access](README.md). Concept: [concept.md](concept.md), whose
[peripheral API](concept.md#the-peripheral-api) the models implement. Builds on feature 4
([helper.md](helper.md)), whose helper takes every access to its target, and on feature 6a
([bench-peripherals-competitors.md](bench-peripherals-competitors.md)), whose firmware, address source, shared
behavior, and expected checksums it takes as they are.

Oracle tests: 6a's commit, `bench/firmware/membench/expected.txt` (the `membench-registers` lines), slicing (the
system tests' rule, [testing.md](../../architecture/testing.md#system-tests-the-engine-configurations-and-the-system)).

## Goal
The bench peripherals become models of the agreed `MemoryMapped`, targets of the CPU-only machine's description, and
`membench-registers` runs in `./x bench` with sim's first slow-path numbers, its baseline for the fast path
([README](README.md#goal)). Done when:
- `BenchFlag`, `BenchCounter`, `BenchFifo`, and two `BenchPort`s answer the translated code's accesses through feature
  4's helper at the exact instant of each, and an access to one doesn't end the block;
- every `membench-registers` ELF passes its verdict with 6a's lines unedited, in the benchmark tests with its stored
  cycles, and a run split into slices ends as one run;
- `bench/numbers.toml` holds the new entries and is written anew (`./x bench --write`);
- `./x gate` passes.

## Public API
None new. The models implement `sim::memory::MemoryMapped` as feature 3 agreed it, word for word; they are test
hardware of the benchmarks, not an API a user writes against. Their crate is an architecture choice, so it goes to the
human ([Question 1](#questions-for-the-human)).

## Crate interfaces
- A crate `sim-bench-peripherals`, depending only on `sim`, as the coding guidelines' layer rule asks of a peripheral
  crate: `BenchFlag`, `BenchCounter`, `BenchFifo`, `BenchPort`, each `Clone`, `Debug`, `PartialEq`, `Eq`, and
  `Default` (its reset state), and `impl MemoryMapped`. `PCLK`, a `Clock` of 80 MHz, whose period is 12 500 ps, whole.
- `sim_model_cortex_m::testing::BENCH_PERIPHERALS`, `0x4000_0000`, the base 6a's `cpu-only` `memory.ld` gives; the
  offsets are bench-board.md's.
- `CpuOnly` gains the fields `flag`, `counter`, `fifo`, `port`, and `port2`, public as `flash` and `sram` are, so a
  harness reads them without an access; `CPU_ONLY` gains their five targets, `peek: None`.

## What each item becomes
| Today | Becomes |
|---|---|
| `CpuOnly` (testing.rs:34-41): flash and SRAM | flash, SRAM, and the five bench peripherals |
| `CPU_ONLY` (testing.rs:44-59): two targets | seven, sorted by base; its tests of `description-sorted` and `even-ends` cover them |
| `machine` (testing.rs:89-121) | the peripherals in their reset state |
| `MEMBENCH` in the benchmark tests (`crates/sim-model-cortex-m/tests/benchmarks/`) | the `membench-registers` ELFs too, each with its stored cycles |
| `bench/numbers.toml` | its new entries, and every `rust` column written anew ([Speed](#speed)) |

## How it works
```text
 load, store ──► access::<I> ──► Armv8m::align ──► Soc::read, ::write ──► route (7 windows)
                                                                              │
                         BenchFlag, BenchCounter, BenchFifo, BenchPort x 2 ◄──┘
                         MemoryMapped::read, ::write (offset, width, instant)
```
- **The path is feature 4's.** The translated code calls the helper for every access, and the helper returns to the
  code; nothing ends a block at a peripheral, so the milestone's "an access to one doesn't end the block" holds by the
  path, not by a mechanism of this feature.
- **A model** matches the word offset; a narrower width is a `BusFault`, an offset that names no register reads 0 and
  ignores a write, and the behavior is 6a's
  [Behavior the models share](bench-peripherals-competitors.md#behavior-the-models-share).
- **Time** is the access's instant: `PCLK.cycle_at_or_after(access.instant())` gives the `PCLK` cycle, and every
  time-dependent value is a function of it, as in 6a's models. No model schedules an event and none moves a run's
  deadline, which the milestone leaves out. `BenchFlag` keeps the cycle at which `F` sets, `BenchCounter` the cycle of
  the last `RELOAD` or `EN` write and the wraps a read has cleared. An unaligned access to them is UNALIGNED before the
  route, since `0x4000_0000` is Device memory (feature 4's alignment).
- **One address source.** The Rust constant can't read `memory.ld`; a test reads the `bench_peripherals` symbol of
  each `membench-registers` ELF of the gate's build and compares it with `BENCH_PERIPHERALS`
  ([Invariants](#invariants-not-enforced-by-types)).
- **The benchmark** joins `./x bench` and the speed check as feature 2's did: its ELFs are in `tools/bench/build.py`
  since 6a, and the tests and `bench/numbers.toml` take them here.

## What can be built beside feature 4
The crate and its unit tests need only feature 3's `MemoryMapped`, `Access`, and `Clock`, which are on the branch:
the author may write them while feature 4 is built. The wiring into `testing.rs`, whose descriptions feature 4 edits,
the benchmark tests, and `bench/numbers.toml` wait for feature 4's commit.

## Invariants not enforced by types
- **`bench-base`** (new): `BENCH_PERIPHERALS` equals the `bench_peripherals` symbol of `cpu-only`'s `memory.ld`, or
  the firmware reaches no model. Why no type: the linker script is outside the Rust build. Its site: the constant's
  doc. Exit: the public API for building machines, if it reads a platform's layout. Tests: the symbol of each
  `membench-registers` ELF against the constant, in the benchmark tests.
- `description-sorted`, `even-ends`, and `route-index` hold for the seven windows; their tests per description take
  the new targets.

## Tests that decide "done"
- Oracle tests: 6a's `membench-registers` lines of `expected.txt`, unedited; slicing: each `membench-registers` ELF
  run split at every 10 000 cycles, and at deadlines from a fixed seed, ends with the same output, `r0`, guest cycles,
  and models' state as one run.
- New, the author's first commit:
  - Per model: every register's reset value; each register written and read back; a narrower width a `BusFault`; an
    offset that names no register 0 and no effect.
  - Time, at instants worked out by hand: `BenchFlag.STATUS` one `PCLK` cycle before and at `START` plus `DELAY`,
    `DELAY` 0, a W1C before and after `F` sets; `BenchCounter.VALUE` across a reload, held while `EN` is clear, `WRAP`
    cleared by the read that returns it, `UP` at 2^32 cycles; `BenchFifo`'s sequence with `READY` set and its zeros
    without; `BenchPort.SETCLR` with a bit both set and cleared.
  - The path: a guest loop of N reads of `BenchCounter.UP` at a known cycle gives the values of its instants; the same
    loop enters its block as often as the same loop on SRAM.
  - `bench-base`, and the description tests of the seven windows.
- `./x bench`: the benchmark tests pass with their stored cycles; the coverage of the new crate is 100 % of regions.

## Speed
The models cost what feature 4's path costs any target, about 250 host instructions an access, and a `match` on the
offset. The CPU-only description grows from two windows to seven, so the bisection takes three steps in place of one
on every access of every benchmark: an estimate of 2 to 4 % on the `rust` column, measured by the author and reported
per benchmark. `generated`, `forwardings`, `loads`, `stores`, and `estimate` stay for the other benchmarks, and their
guest cycles with them. `membench-registers`' first numbers are its baseline (README, "Goal").

## Risks
- Three models of one behavior (C, C#, Rust): the checksums are the only check that they agree, and only on what the
  kernels reach. A disagreement goes to the reconciling of bench-board.md's behavior, not to a test's edit.
- `cycle_at_or_after` rounds up: a read exactly at an edge counts that edge. The competitors round otherwise; the
  checksums don't depend on it, by 6a's rule.
- The wider description slows the slow path of every benchmark, which the fast path replaces
  ([Question 2](#questions-for-the-human)).
- Feature 4's author edits `testing.rs`; this feature rebases onto it.

## Mechanisms added, each with what it replaces
- The bench peripheral models and their crate: none.
- `BENCH_PERIPHERALS` and its test: none; it follows 6a's address source.

## What it deletes
Nothing.

## Questions for the human
1. **Where the models live.** A crate `sim-bench-peripherals` that depends only on `sim`; or a module of
   `sim-model-cortex-m`'s `testing`. Recommended: the crate. Why: the coding guidelines' layer rule says a peripheral
   crate depends only on the peripheral API, and a model inside the core's crate could reach the core; the crate is
   also the first of its kind, which shows the rule in code before the STM32U585's peripherals. It joins the mutation
   run as a group of its own, its own tests its test package.
2. **One machine or two.** The bench peripherals in the CPU-only machine, which every benchmark runs on; or a second
   description that only `membench-registers` runs on. Recommended: one machine. Why: the CPU-only machine is the
   bench platform of every benchmark, a second one doubles the runner's and the tests' set-up, and the slow path's cost
   of the wider route goes with the fast path.
