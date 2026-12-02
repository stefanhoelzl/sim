# Feature 4: the budget in r15, the context through rsp

Status: agreed by the human (2026-12-02), the design read's twelve findings folded in, its questions decided.
Milestone: [lean-code](README.md). The human chose variant 6 of the budget spike
(2026-12-02). Evidence: [spikes/budget.md](spikes/budget.md#variant-6), the study branch `study/budget-6` (25c4f9fa8,
[budget/v6.patch](spikes/budget/v6.patch)), and its design read's nine findings, folded into
[budget-spike.md](budget-spike.md#variants). FAILED_APPROACHES.md's entry on the budget in a host register (a Cranelift
lesson; the own backend measured +0.1 %) is cleared by that evidence: here the register removes a chain through memory.

## Goal
Each block takes its max off a budget in memory and gives back what an exit costs less, a chain of read-modify-writes
through one word across all blocks. With the budget in `r15`, the spike measured -4.1 % cycles over all 20 benchmarks,
-4.3 % on the ten whose A/A stayed within 1 %, the loads held by a store interlock -33 %, generated instructions equal,
and a stop 5 host instructions dearer. Done when the budget lives in `r15`, the context is reached through `rsp`, the
cycles of all 20 are measured against the base as feature 1's, no benchmark slower than its base by more than 3 % and its
own A/A, and `./x gate` passes.

## How
As the spike's variant 6, with its study code as the starting point:
- **The code's stack:** one anonymous mapping of the engine (memmap2 `MmapOptions::new().len(n).stack().map_anon()`,
  held as `MmapRaw`), 2 MiB, its lowest page made `PROT_NONE` by `libc::mprotect`. The context lies above the stack's
  16-aligned top and is built there in place, in place of `Box<Context>` (lib.rs, native.rs); the regions' host addresses
  come first, so each offset plus the stage's 64 bytes stays an 8-bit displacement. Rust that a slow path calls runs on
  this stack; an overflow kills the process with SIGSEGV (the human, 2026-12-02). `CodeStack` gives `context()` and
  `context_mut()`, no `Deref`; the guard is a fixed 64 KiB (no `sysconf`), and each mapping error is returned with its own
  name. The 2 MiB are checked against the stack's measured high-water mark across the tests and the 20 benchmarks
  (decision 3).
- **The depth has one owner, `BlockOut`, by structure:** `stage` returns a token that `unstage` consumes; the depth is an
  additive `i32`, so a nested stage still gives correct context accesses (as built; the agreed text said no nesting); `BlockOut` hands out cold labels that carry the depth they were made at, so the ISA records none by hand;
  every exit `BlockOut` writes (a fault, a chained jump, a raise) drops the known depth first, and no boundary lies inside
  a stage; a slow call's pushes count in the same depth, with no fallback value. A context access is `[rsp + d + depth]`.
  `Depth` has no `Default` and no public constructor.
- **Each exit at depth 0:** a fault's cold path does `lea rsp, [rsp + depth]` before its stores and its exit; the stubs,
  the stop routine, and the resume stub run at depth 0 (`pop` and `push` of `[rsp + FLAGS]` compute their address after
  the increment and before the decrement, Intel SDM vol. 2B). The exit stub stores `r15` into the budget's field before
  it restores the host's `rsp`.
- **The budget in `r15`:** `sub r15, max ; js partial` at entry and `add r15, back` at an exit that gives back; the entry
  stub loads it from the context. `MapReg` is unchanged: `r15` was never in the map.
- **What follows:** `BlockOut::CONTEXT` names `rsp`; `Layout`'s offsets are the context's from `rsp`; Translate's rule "the
  stack pointer as it found it at every exit, call, and access" (block.rs) and the SAFETY text (translate/mod.rs) become
  "`rsp` the context's base less the known depth"; examples/profile.rs reads `rsp`.

- **The bench counts follow** (tools/bench/counts.py, the gate's speed check): with `rsp` as the base, a context access
  is at a place that depends on the depth, and the stage's words overlap the regions' offsets. `counts.py` takes `rsp` as
  the context's register, follows the depth through `lea rsp` and the pushes, and keeps the stage's words out of the
  context; its tests (test_counts.py) follow, `./x test-tools` passes, and `./x bench --write` writes the numbers
  (decision 2).

## Public API
None. Crate interfaces: `BlockOut` (`stage`, `unstage`, the depth's token and cold labels, `BUDGET`, `load_region`),
`Layout`, `Translate`'s safety contract, and the engine's context and `CodeStack`.

## Deletes
`Box<Context>` and `Context::new` with its `large_stack_arrays` expect, the ISA's `STAGE` and its raw `lea rsp`, the budget's
memory form at entry and give-back. The study's markers ("study: variant 6", `study_v6_*`) don't land; tests are named by
their rule.

## Tests that decide "done"
- Oracle tests: the ISA vectors, the stored cycles, slicing, feature 9's stop and resume tests, feature 1's property test,
  and the benchmarks' self-checks pass unchanged.
- The spike's two tests (sim-engine tests/unit/edges.rs): an LDM from the flash and through the slow path inside the stage,
  then a slow-path fault inside the stage after which the translator runs on; a stop and a resume at the boundary after an
  LDM. Each crashes with the depth left out of the region load.
- Unit tests: each cold path's depth; an exit inside a stage drops it; the context's offsets plus the stage within 8 bits;
  through a read-only seam, /proc/self/maps shows a `---p` guard directly below an `rw-p` stack of 2 MiB less the guard,
  ending at the context (as the engine's maps test reads it); each mapping error.
- The engine's tests under Valgrind's memcheck, 0 errors.
- Tests of other authors that pin the budget's memory form or `r15` as the context: drafted by the author uncommitted,
  each value from the encoding, taken over by the lead and checked by the diff read, as feature 1's (the human's way of
  2026-12-01). From the study: block.rs's `give_back` and its three budget tests, translate/tests.rs's store test (the
  region's load), native.rs's offsets test, tools/bench/test_counts.py's `r15`.
- Cycles A/B on all 20 as feature 1's, with the A/A, the stops' cost (the spike's `steps` runner), the flushes, and the
  code bytes per boundary.

## Risks
- aha-mont64 was 8.4 % slower in the spike's quiet run (A/A +2.0 %), past the limit; variants 4 (+4.5 %) and 3 (+2.1 %) too.
  It was a flagged row (the machine loaded). Decision 1.
- Code bytes +1.26 %; at the least, nettle-sha256's 64.5 bytes per boundary, near the 64 the boundary store reserves. A full
  store flushes the cache; the author reports the flushes.
- Valgrind warns "client switching stacks?" at each entry and exit; `./x bench`'s counts must stay equal to the spike's.
- The spike measured on a loaded machine; ten benchmarks' A/A was over 1 %. The author measures on the quietest time
  available and flags the rest.

## Decisions (the human, 2026-12-02)
1. aha-mont64: the author measures it first, alone, at the quietest time with 10 rounds and `perf` counters,
   and finds the cause if it holds; the done limit stays, and the feature lands only with the human's decision on it.
2. The speed check's counting (`counts.py`) changes with the context's register, in this feature's commit,
   since the gate fails without it (principle "tooling follows the product").
3. The code's stack: 2 MiB is accepted if the measured high-water mark is under a quarter of it; else the
   author reports the depth and the human sizes it.

## Order
Before feature 3: feature 4 rewrites every context access, whose bytes feature 3 then makes minimal.
