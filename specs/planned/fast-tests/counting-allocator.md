# Feature 1: a counting allocator that keeps zeroed allocations lazy

Status: done (51e26cf00, gate passed); agreed by the human (2026-12-03); the design read's six findings folded in, its question decided by the human (one
dev-only crate). Milestone: [fast-tests](README.md).

## Goal
A translator reserves its translation cache up front: 2 Mi slots of 16 bytes, 32 MiB for the default 64 MiB arena
(crates/sim-engine/src/cache.rs:41-49, crates/sim-engine/src/lib.rs:209-224), allocated by `vec![(0, 0, 0); slots]`,
which Rust turns into `alloc_zeroed`. The system allocator's `calloc` hands out untouched zero pages where it maps the
table or takes heap never used; a process's third translator got heap used before, and the whole table was written.
Since [memory-access, feature 8a](../memory-access/test-cpu.md), the table is an anonymous mapping, untouched pages for
every translator.
`allocation-counter` 0.8.1, the newest version, implements only `alloc` and `dealloc` of `GlobalAlloc`; the trait's
default `alloc_zeroed` is `alloc` and a memset, its default `realloc` is `alloc`, a copy, and `dealloc`. In every test
binary that links it, each translator writes all 32 MiB: about 8 200 page faults and 25 ms, bound by memory bandwidth,
so parallel tests slow each other.

Measured at a522d3f8f: `msr_writes_each_special_register_by_privilege_and_mode` (45 translators) takes 2.4 s alone,
369 047 minor faults, 91.6 % of its instructions in the memset under `__rust_alloc_zeroed` (callgrind); built without
the counting allocator it takes 0.04 s and 506 faults. The binaries that link it: `sim-engine`'s `unit` test binary,
`sim-isa-armv8m`'s library tests (crates/sim-isa-armv8m/src/translate/tests/stops/allocations.rs), and
`sim-model-cortex-m`'s `unit` test binary.

Done when the three binaries count allocations through `sim-test-alloc` with `stats_alloc` 0.1.10 (MIT), whose
`StatsAlloc` passes `alloc`, `dealloc`, `alloc_zeroed`, and `realloc` to the wrapped `System`; `allocation-counter` is
gone from the workspace; the tests below hold; and `./x gate` passes.

## The change
- A dev-only crate `sim-test-alloc` (crates/sim-test-alloc, `publish = false`, `#![forbid(unsafe_code)]`, its
  README the crate doc) holds the one `#[global_allocator] static ALLOCATOR: &StatsAlloc<System> =
  &INSTRUMENTED_SYSTEM;` and the one helper `pub fn allocations(f: impl FnOnce()) -> usize`: the `allocations` plus
  `reallocations` of a `Region` around `f`. A test binary that calls the helper links the crate and with it the
  allocator, as it linked `allocation-counter`; one that doesn't use it keeps the system allocator. The declaration
  needs no `unsafe` (the human chose one crate over three copies, 2026-12-03).
- Root `Cargo.toml`: `allocation-counter = "0.8"` (:98) goes; `stats_alloc = "=0.1.10"` and `sim-test-alloc` join
  the workspace dependencies; the three crates' dev-dependencies name `sim-test-alloc` in place of
  `allocation-counter`.
- The crate is in no mutant group, like `sim-macros` (testing.md "Mutation testing" names it beside them): its own
  unit tests cover it, and the allocation tests of the crates that use it fail with a wrong count.
- Every `allocation_counter::measure(..).count_total == 0` (sim-engine tests/unit/main.rs:648, allocations.rs:72, 96,
  105, stops.rs:427, 466, 483; sim-isa-armv8m src/translate/tests/stops/allocations.rs:36; sim-model-cortex-m
  tests/unit/allocations.rs:22) becomes `allocations(..) == 0`. `count_total` counted a reallocation as an allocation
  (the default `realloc` calls `alloc`), so the sum keeps each test's meaning. `rerun` (sim-engine
  tests/unit/allocations.rs:103) returns the helper's `usize` in place of `u64`.
- The module comments that name `allocation_counter` follow: sim-engine tests/unit/allocations.rs:4 and
  sim-model-cortex-m tests/unit/allocations.rs:3.
- coding-guidelines.md "Runtime hygiene" (:144-145) names `stats_alloc` and says why: a counting allocator passes
  zeroed allocations through, or every reserved table costs its full size in the tests.
- `FAILED_APPROACHES.md`: a counting allocator without `alloc_zeroed` turns `calloc` into a memset of every zeroed
  allocation (this feature's numbers).

## Public API
None: test code and dev-only crates. `sim-test-alloc`'s `allocations` is a crate interface of the test code.

## Tests that decide "done"
- New, in sim-engine tests/unit: a translator that runs a small program leaves the process's resident memory
  (`/proc/self/statm`) under 4 MiB above where it was before `Translator::new()`; the core and its memory are built
  before that baseline is read. With `allocation-counter` it is about 32 MiB above, so the test fails without this
  feature.
- New, the unit tests of `sim-test-alloc`: a `vec![0_u8; 1 << 20]` (a zeroed allocation) counts 1, a `Vec` pushed
  past its capacity counts at least 1 (a reallocation), and nothing allocated counts 0.
- The allocation tests above, unchanged but for the counter's name; each still fails on a deliberate allocation in
  the code it covers. Mutation checks: a `Vec::with_capacity(1)` in `Translator::run`'s loop (the sim-engine and
  sim-model-cortex-m tests), and one in `BlockOut::clear` (crates/sim/src/exec/block.rs:541), which the
  sim-isa-armv8m test reaches through `translate` without a run.
- `msr_writes_each_special_register_by_privilege_and_mode` under 0.1 s alone; the milestone file gets the unit tests'
  durations measured again as in its goal.
- `./x gate`.

## Risks
- `StatsAlloc` counts per process, not per thread: a test that measures while another thread of the same process
  allocates sees foreign allocations. Every runner here is nextest with one process per test (`./x check`, the gate,
  `./x mutants`, tools/gate/mutants.py:108); the helper's doc comment says so. A plain `cargo test` could fail a
  measuring test spuriously; it never passes a wrong one, since the counters only grow. The RSS test is sound only
  with one process per test: under a plain `cargo test`, another test that drops a translator lowers the resident
  memory and could let it pass. Superseded by feature 6: `./x check` runs plain `cargo test`, the counter counts
  per thread (feature 1b), and the RSS test reads the translation cache's own pages.
- What stayed until memory-access: a flush wrote the whole table and `iter` read every slot. Since its features 5b
  and 8a, both go over the filled slots alone ([test-cpu.md](../memory-access/test-cpu.md)), and 8a's mapping replaces
  this milestone's decision to keep the product's cache as it is (the human, 2026-12-03).
- `stats_alloc` 0.1.10 is from 2022 and unmaintained; it is about 300 lines with no dependencies, and `cargo deny`
  checks it like any other.
