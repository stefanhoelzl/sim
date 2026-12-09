# Feature 6b: the bench peripherals as targets in sim

Status: built (3ac6d5b3b); agreed; the design read folded in, the human's two decisions taken (2026-12-03). Milestone:
[memory-access](README.md). Concept: [concept.md](concept.md), whose
[peripheral API](concept.md#the-peripheral-api) the models implement. Builds on feature 4 ([helper.md](helper.md)),
whose helper takes every access to its target, and on feature 6a
([bench-peripherals-competitors.md](bench-peripherals-competitors.md)), whose firmware, fixed base, shared behavior,
hand-worked cases, and expected lines it takes as they are.

Oracle tests: 6a's commit, `bench/firmware/membench/expected.txt` (the `membench-registers` lines), slicing (the
system tests' rule, [testing.md](../../architecture/testing.md#system-tests-the-engine-configurations-and-the-system)).

## Goal
The bench peripherals become one target of the agreed `MemoryMapped`, `BenchPeripherals`, over 6a's whole window on a
bench machine of their own, and `membench-registers` runs on it in `./x bench` with sim's first slow-path numbers, its
baseline for the fast path ([README](README.md#goal)). The CPU-only machine stays as it is for the ISA tests and the
other benchmarks. Done when:
- `BenchFlag`, `BenchCounter`, `BenchFifo`, and two `BenchPort`s answer the translated code's accesses through feature
  4's helper, and an access to one doesn't end the block;
- every `membench-registers` ELF passes its verdict on the bench machine with 6a's lines unedited, polls lines
  included, in the benchmark tests with its stored cycles, and a run split into slices ends as one run;
- `./x bench` and `./x bench-reference` run them with the bench machine's runners, `bench/numbers.toml` holds the new
  entries, and the other benchmarks' entries are unchanged up to code generation (the Rust column within 200 to
  3 680 instructions, at most 0.0003 %; [Changes by the author](#changes-by-the-author));
- `./x gate` passes.

## Public API
None new. `BenchPeripherals` implements `sim::memory::MemoryMapped` as feature 3 agreed it, word for word; the bench
peripherals are test hardware of the benchmarks, not an API a user writes against. Their crate is `sim-model-bench`
([Decisions](#decisions)).

## Crate interfaces
- **`sim-model-bench`**, `crates/sim-model-bench/`, the bench machine's crate: it depends on `sim` and on
  `sim-model-cortex-m` with its feature `testing`; the peripheral models use only `sim`'s API (`sim::memory`).
  Nothing in `sim-model-cortex-m` depends on it, its feature `testing` included. Its dev-dependencies are
  `sim-engine`, for the seam of the block-entry test and the profile runner's block map, `sim-isa-armv8m`, for the
  profile runner's names of the state's words, and `object`, for the guest loop's ELF.
  - Public: `BenchMachine`, the bench machine's state: a `CpuOnly` (the flash and the SRAM) and the
    `BenchPeripherals`, `Clone`, `Debug`, `PartialEq`, and `Eq`, with `impl TestMachine`; its fields are private,
    since a harness reads the SRAM through `TestMachine`.
  - Crate-private: `BenchPeripherals`, `impl MemoryMapped`, `Default` its reset, the five peripherals and their
    `AccessCount`; `BenchFlag`, `BenchCounter`, `BenchFifo`, and `BenchPort`, plain types, each `Clone`, `Debug`,
    `PartialEq`, `Eq`, and `Default` (its reset state), whose register functions take the count where their
    behavior depends on time, `BenchFlag`'s and `BenchCounter`'s ([Changes by the author](#changes-by-the-author));
    `AccessCount`, a
    newtype over `u64`; `BENCH_PERIPHERALS`, `0x4040_0000`, 6a's fixed base, and the window's size, `0xE000`.
  - The block offsets (`BenchFlag` `0x1000` to the second `BenchPort` `0xD000`, bench-board.md's) are `const`s in
    `BenchPeripherals`' module, `src/peripherals.rs`, the only place in Rust that names them.
  - The seam of the count: `BenchPeripherals::at(count: AccessCount)`, crate-private; `Default` calls it with 0, and
    the unit tests in `src/` call it with 2^32 - 1. No public item sets the count.
- **`sim_model_cortex_m::testing`**: the machine builder becomes generic over the description and the state (Decision
  6). `TestMachine: Clone + Debug + PartialEq + 'static`, with `const DESCRIPTION: &'static [Target<Self>]`,
  `fn reset() -> Self` (the memories zero), and `fn memories(&self) -> &CpuOnly` and `fn memories_mut(&mut self) ->
  &mut CpuOnly`, which the loader and the harnesses use; `CpuOnly` implements it with `CPU_ONLY` and itself.
  `machine::<M>(elf) -> Result<(CortexM, Image), MachineError>` builds a machine as `cpu_only` builds the CPU-only one;
  `MachineError` is `CpuOnlyError` renamed, its variants as they are. Moved by feature 14
  ([code-tracking.md](code-tracking.md)) with the CPU-only machine to `sim_model_bench::cpu_only`, its runners
  `profile` and `bench` to sim-model-bench; the feature `testing` is gone.
- **The root `Cargo.toml`**: `sim-model-bench = { path = "crates/sim-model-bench" }` in `[workspace.dependencies]`;
  `[workspace.metadata.gate.mutant-groups.sim-model-bench]` with `crates = ["sim-model-bench"]` and
  `test-packages = ["sim-model-bench"]`; the speed check's runner per machine ([The runners](#the-runners)).

## What each item becomes
| Today | Becomes |
|---|---|
| `CpuOnly`, `CPU_ONLY` (testing.rs:34-59) | unchanged, and `impl TestMachine for CpuOnly` |
| `cpu_only` (testing.rs:81), `machine` (:87-122), `CpuOnlyError` (:61-70) | `machine::<M>`, `machine_on::<M>` (the translator's seam, which `__private::cpu_only_on` calls with `CpuOnly`), `MachineError`; `cpu_only`'s callers in `examples/` and `tests/` call `machine::<CpuOnly>` |
| the invariant `cpu-only-clock`'s site (testing.rs:115-120) | in `machine_on`, the same `CLOCK` for every test machine, the id kept |
| none | `sim-model-bench`: `BenchPeripherals`, the five peripherals, `AccessCount`, `BenchMachine` and its description (three targets, sorted by base), the peripherals at reset |
| `MEMBENCH` in the benchmark tests (`crates/sim-model-cortex-m/tests/benchmarks/`) | unchanged; the `membench-registers` ELFs run in `crates/sim-model-bench/tests/benchmarks/`, each with its stored cycles |
| `examples/profile.rs`, `examples/bench.rs`, `shared/results.rs` of `sim-model-cortex-m` | generic over `M: TestMachine` ([The runners](#the-runners)) |
| `bench/numbers.toml` | the `membench-registers` entries; every other entry as it was |

## How it works
```text
 load, store ──► helper::<I> ──► Armv8m::align ──► Soc::read, ::write ──► route (3 windows)
                                                                               │
   BenchPeripherals::read, ::write (offset, width) ◄───────────────────────────┘
     │ not a word, or a gap: BusFault, not counted
     ▼
   block = offset / 0x1000 ──► BenchFlag, BenchCounter, BenchFifo, BenchPort x 2
                                (register, count), then AccessCount + 1
```
- **The path is feature 4's.** The translated code calls `helper::<I>` (sim-engine native.rs:352) for every access, and
  the helper returns to the code; nothing ends a block at a peripheral, so the milestone's "an access to one doesn't
  end the block" holds by the path, not by a mechanism of this feature.
- **One target** over the whole window, `0xE000` bytes from `0x4040_0000`, as 6a's C model's one state
  ([Decisions](#decisions)). `BenchPeripherals` takes a word access; a narrower width is a `BusFault`, and so is an
  offset in a gap between the five blocks, and neither counts as an access. Otherwise it finds the peripheral from
  the offset's 4 KB block and calls its register function with the offset in the block and the count, then the count
  rises by one. An offset inside a block that names no register reads 0, ignores a write, and counts as an access.
  The behavior is 6a's [Behavior the models share](bench-peripherals-competitors.md#behavior-the-models-share).
- **Time** is the bench peripherals' own access count, as on the competitors (6a's Decisions): each word access to any
  of the five happens at the `PCLK` cycle that counts the accesses before it, then `AccessCount` rises by one. The
  count is a `u64`, and `UP` reads it modulo 2^32. Every time-dependent value is a function of that count; the
  access's instant plays no part. No model schedules an event and none moves a run's deadline, which the milestone
  leaves out. `BenchFlag` keeps the count at which `F` sets, `BenchCounter` the count of its last restart and of the
  last read that cleared `WRAP`, by 6a's rules. An unaligned access to them is UNALIGNED before the route, since
  `0x4040_0000` is Device memory (feature 4's alignment).
- **The fixed base.** `BENCH_PERIPHERALS` and `bench_regs.h` name the same constant; a firmware that reached no model
  would fail its checksum.
- **A machine of their own.** Only `membench-registers` runs on the bench machine; the ISA tests, CoreMark, the
  Embench kernels, and the other membench benchmarks keep the CPU-only machine with its two windows.

## The runners
Each benchmark runs on the machine of its part, which `tools/bench/build.py` names; the file name decides nothing.
- `tools/bench/build.py`: `BENCH_MACHINE_PARTS = ["registers"]`, the parts of `MEMBENCH_PARTS` whose ELFs, kernels and
  mix, run on the bench machine, with their kernels outside the mix (`MEMBENCH_SOLO`, `membench-registers-poll-long`),
  and `machine(benchmark)`, `"bench"` for them and `"cpu-only"` for every other.
- The root `Cargo.toml`: `[workspace.metadata.gate.speed]` becomes one table per machine: `speed.cpu-only` today's
  (`sim-model-cortex-m`, `profile`, `testing`), `speed.bench` `sim-model-bench`'s example `bench-machine-profile`.
- `tools/gate/workspace.py`: `speed_data` (:133-144) reads them into `{machine: {package, example, features}}`, and
  the check that each named package is a member (:173-174) takes every one.
- `tools/bench/bench.py`: `measure` (:133-147) builds each machine's example and passes `{machine: runner}`;
  `tools/gate/speed.py` calls it as it is.
- `tools/bench/bench.py`: `measure_all` runs each benchmark with the runner of `build.machine(b)`.
  `WINDOW` stays `profile::window`: both runners' `window` sits in a module `profile`.
- `tools/bench/sims/sim.py`: `build_runner` builds `sim-model-cortex-m`'s `bench` and `sim-model-bench`'s
  `bench-machine`; `command` picks one by `build.machine(elf.stem)`; `key_parts` hashes both and their libraries.
- The runners' code: `sim-model-cortex-m`'s `examples/shared/` gets `profile.rs` and `bench.rs`, today's bodies of
  `examples/profile.rs` and `examples/bench.rs`, generic over `M: TestMachine`. Its `examples/profile.rs` and
  `bench.rs` become a `main` that calls them with `CpuOnly`; `sim-model-bench`'s `examples/bench-machine-profile.rs`
  and `bench-machine.rs` include the same files by `#[path]` and call them with `BenchMachine`.
- The SRAM from either state: `shared/results.rs`'s `write_results::<M>` and the benchmark tests' `output::<M>` read
  `core.soc().state::<M>()`, then `memories().sram`'s bytes, with no access and no time.
- The benchmark tests: `halt_at`, `output`, `run`, and `membench_lines` of
  `crates/sim-model-cortex-m/tests/benchmarks/main.rs` move to `tests/benchmarks/harness.rs` beside it, generic over
  `M`, with the stored cycles an argument. `crates/sim-model-bench/tests/benchmarks/main.rs` includes it by `#[path]`,
  with its own `cycles.rs` of the eight `membench-registers` ELFs (the six kernels of the mix, `poll-long`, and
  the mix; 6a's [Decisions](bench-peripherals-competitors.md#decisions)), and holds the slicing test.

## Invariants not enforced by types
- `description-sorted`, `even-ends`, and `route-index` hold for the bench machine's three windows; the description
  test of `sim-model-bench` checks the first two, as `machine.rs`'s test does for the CPU-only machine's.

## Tests that decide "done"
- Oracle tests: 6a's `membench-registers` lines of `expected.txt`, unedited, polls lines included.
- Slicing, in `crates/sim-model-bench/tests/benchmarks/main.rs`, the test class `bench` (the release profile, the ELFs
  in `SIM_BENCH`): for each `membench-registers` ELF, a fresh machine per run, since `CortexM` isn't `Clone`: one run
  whole, one split at every 10 000 cycles, and one at deadlines from a fixed seed. Each run resumes past `BKPT #1` and
  `#2` and ends at `BKPT #0`; every split run equals the whole one in its output, `state()`, `soc()` (`Soc`'s
  equality: the windows and the `BenchMachine`, the peripherals and the count included), and `cycles()`.
- New, the author's first commit:
  - Per peripheral, in `src/`: every register's reset value, 0; each register written and read back; a narrower
    width and an offset in a gap a `BusFault` that doesn't count as an access; an offset inside a block that names no
    register reads 0, ignores a write, and counts.
  - Time: every case of 6a's [hand-worked cases](bench-peripherals-competitors.md#hand-worked-cases), the `UP` case
    from `BenchPeripherals::at` with 2^32 - 1.
  - The path: a guest loop of N reads of `BenchCounter.UP` on the bench machine gives N consecutive counts, and it
    enters its block as often as the same loop over an SRAM word; the entries are
    `sim_engine::__private::stats(..).entries` of `sim_model_cortex_m::__private::translator(&core)`.
  - The description test of the bench machine's three windows.
- `./x bench`: the benchmark tests pass with their stored cycles; the coverage of the new crate is 100 % of regions.

## Speed
The models cost what feature 4's path costs any target, about 250 host instructions an access
([helper.md:216-222](helper.md#speed); CoreMark measured 267), and a `match` on the block and one on
the offset. Only the bench machine has three windows, so only `membench-registers` pays the route's bisection over
three; the CPU-only machine keeps its two, and the other benchmarks' numbers stay as they are up to code generation:
measured, every column but Rust's equal, and the Rust column 200 to 3 680 instructions lower, at most 0.0003 %
([Changes by the author](#changes-by-the-author)).
`membench-registers`' first numbers are its baseline (README, "Goal").

## Risks
- Two models of one behavior (the C model of the competitors and the Rust): the hand-worked cases, the checksums, and
  the polls lines are the only checks that they agree, and the last two only on what the kernels reach. A
  disagreement goes to the reconciling of bench-board.md's behavior, not to a test's edit.

## Mechanisms added, each with what it replaces
- `BenchPeripherals`, the five peripherals, `AccessCount`, and their crate: none.
- The bench machine: none; the CPU-only machine stays every other benchmark's.
- The generic machine builder, `TestMachine`: the CPU-only machine's own builder.
- The runner per machine in `./x bench` and `./x bench-reference`: the one runner of the CPU-only machine.
- `BENCH_PERIPHERALS`: none; it is 6a's fixed base.

## What it deletes
`cpu_only` and `CpuOnlyError`, by `machine::<CpuOnly>` and `MachineError`.

## Decisions
The human's, 2026-12-02, on the draft's two questions:
1. **Where the models live.** A crate `sim-model-bench`; decision 6 makes it the bench machine's crate. Why: a model
   inside the core's crate could reach the core, and the crate is the first of its kind, which shows the layer rule
   in code before the STM32U585's peripherals. It joins the mutation run as a group of its own, its own tests its
   test package.
2. **A bench machine of its own**: the CPU-only machine plus the bench peripherals, used by `membench-registers`; the
   CPU-only machine stays unchanged for the ISA tests and the other benchmarks. Why: the wider route then costs no
   other benchmark anything, where one machine for all would have cost every benchmark an estimated 2 to 4 % of its
   `rust` column.

The lead's, 2026-12-03, on the models' time (6a's
[Decisions](bench-peripherals-competitors.md#decisions)):
3. **One count for the five peripherals**, `AccessCount`. An access sees the count of the accesses before it, then
   the count rises by one.
4. **The counters advance only on accesses to the bench peripherals.** Why: every kernel's wait loop makes them,
   since each poll is an access.

The human's, 2026-12-03, on the design read:
5. **One target over the bench window**: `BenchPeripherals: MemoryMapped`, `0xE000` bytes from `0x4040_0000`; the
   five peripherals are plain types whose register functions take the count where their behavior depends on time
   (the author's departure, accepted by the lead; [Changes by the author](#changes-by-the-author)), and an access in a
   gap is a `BusFault`
   that isn't counted, as 6a's C model. The bench machine has three targets, not seven.
6. **`sim-model-bench` is the bench machine's crate**, not a peripheral crate: it holds `BenchPeripherals` and the
   machine, and depends on `sim` and `sim-model-cortex-m`; nothing in `sim-model-cortex-m` depends on it, and the
   peripheral models use only `sim`'s API. `membench-registers`' benchmark test and its runner live in it; `./x bench`
   and the reference runner pick the runner from `build.py`'s list of parts, not the file name. `testing.rs`'s machine
   builder becomes generic over the description and the state, reused by `sim-model-bench`, its error type named.

## Changes after the design read
The lead's, 2026-12-03, from 6a's design read: the models follow 6a's rules for every open edge (the reset values,
a read at exactly `START` plus `DELAY`, the steps from a restart, which `CTRL` writes restart, `WRAP` after two
reloads, `READY` and the sequence), and the time tests are 6a's hand-worked cases.

The lead's, 2026-12-03, from this feature's design read; decisions 5 and 6 are the human's:
- The files the runner choice touches and how a harness reads the SRAM of either state
  ([The runners](#the-runners)).
- The crate interfaces: the workspace dependency, the mutant group, and no dependency of `sim-model-cortex-m`'s
  `testing` on `sim-model-bench` ([Crate interfaces](#crate-interfaces)).
- One table of hand-worked cases, in 6a's note, which both models' tests run.
- The count is a `u64`, `UP` the count modulo 2^32, and the tests set it through a crate-private constructor.
- The slicing test's file, class, resumes, runs, and comparisons ([Tests that decide "done"](#tests-that-decide-done)).
- An offset inside a block that names no register counts as an access with no effect.
- `BenchClock` is `AccessCount`; bench-board.md's `BenchClock` stays the peripheral not built.
- The helper is `helper::<I>`, and the block-entry test reads its seam through `__private`.
- The cost per access cites feature 4's measurement, and the block offsets have one place in Rust.
- The invariants and the speed are the three windows'.
- The architecture check of the crate layers is not built; the tooling backlog's `A-gate-layers` names machine crates
  as a layer of their own.

## Changes by the author
Accepted by the lead after the diff read, 2026-12-03:
- **The count only where time acts.** `BenchFlag`'s and `BenchCounter`'s register functions take the count;
  `BenchFifo`'s and `BenchPort`'s don't, since none of their behavior depends on time, and an unused argument would
  be dead weight.
- **The CPU-only numbers, unchanged up to code generation.** `./x bench` gives every CPU-only benchmark the same
  generated instructions, forwardings, loads, stores, and estimate, and a Rust column 200 to 3 680 instructions lower
  (at most 0.0003 %). A callgrind run of the CPU-only runner `profile` on `crc32`, at c1575bc6a and at this feature's
  tip, its window only (`--toggle-collect=*profile::window*`), differs by 204 of 251 503 103 instructions, all in
  code LLVM generates differently once the runner's body is a module generic over the machine; the guest's path
  (`Soc::read`, the helper, `align`, the targets) is the same to the instruction:

  | Function | c1575bc6a | tip | Change |
  |---|---|---|---|
  | `StepBy<RangeInclusive<u32>>::try_fold` (`earlier_keys`, inlined at the tip) | 2 996 | 0 | -2 996 |
  | `Map<StepBy<..>, earlier_keys::{closure}>::fold` | 0 | 2 809 | +2 809 |
  | `Translator::place` | 216 | 200 | -16 |
  | `Translator::resumed` | 44 | 43 | -1 |
  | `window`, now `profile::profile::window` | 2 | 2 | 0 |
  | the window | 251 503 103 | 251 502 899 | -204 |

## Commits not kept
The commits this note names that neither main nor memory-access holds (3ac6d5b3b and c1575bc6a) were prototypes, spikes,
baselines, or states before a rebase; they weren't kept, and the numbers here stand.
