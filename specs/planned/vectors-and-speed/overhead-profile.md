# Feature 5: the translator's overhead, profiled

Status: agreed by the human (2026-11-30); the design read's nine findings folded in, the hidden accessor the
human's. Milestone: [vectors-and-speed](README.md). Backlog: `A-translator-overhead`. This feature measures and
reports; it changes no behavior. The human decides what changes from its report.

## Goal
Where the translator's host instructions go: the whole run costs 4.0 to 6.7 host instructions per guest cycle, the
bench window 3.2 to 4.3, the spike 2.5 to 3.9 (handler-tier feature 3). Done when a report in this milestone's
directory gives, for CoreMark and nsichneu (the backlog's two) and the totals of all 20 benchmarks, both for the
whole run and for the bench window the speed check counts (between BKPT #1 and #2, tools/gate/speed.py:5-10):
- the run split by phase: process start and ELF load, compiling (the Rust that writes blocks), dispatch (the Rust
  between blocks: `run_with`, `enter`, `exited`, chaining and filling, the cache lookups, the protection changes of
  each patch, sim-engine/src/lib.rs:280-375), the entry and exit stubs, the generated code, and the slow-path calls
  into the address space;
- inside the generated code, the share of each overhead: the flag stores (before an access, around a clobbering
  scope, before an exit, by a stated look-ahead rule), the loads and stores of the unmapped registers R8 to R12,
  the ITSTATE stores, the inline region checks (memory.rs:102-109), the indirect-table lookups (block.rs:409-421),
  the exits, and the budget checks, against the instructions that do the guest's work;
- the ten hottest blocks of each benchmark, their guest instructions and host code, classified the same way;
- every number with the command that produced it.

## Method
- **What is profiled:** the `--release` build on the ELFs of tools/bench/build.py, as the speed check counts; the
  window by callgrind's `--toggle-collect` on an `#[inline(never)]` function that runs between the triggers.
- **The split by phase:** callgrind's self cost per function; inclusive cost only at calls that can't be inlined
  (`slow_load`, `slow_store`, `<Armv8m as Translate>::translate`, `cpu_only`). The generated code and the stubs show
  as addresses without a symbol in the arena.
- **Inside the generated code:** callgrind's per-address counts (`--dump-instr=yes`; `--smc-check=all`, since
  valgrind's default `all-non-file` ignores changed code in the arena, a memory file) give how often each host
  instruction ran. The block map gives each block's range, guest pc, and code bytes; a disassembly classifies each
  host instruction by its operands (`setcc [r14 + flag]`, `[r14 + register field]`, `[r15 + budget]` with `js`, ...),
  the example writing the fields' offsets with `offset_of!` so the script hard-codes none.
- **No flush:** a flush reuses arena addresses, merging two blocks' counts; the example fails a run whose
  `stats().flushes` isn't 0.

## Public API (the human, 2026-11-30)
- `sim_engine::__private::blocks(&Translator<I>) -> Vec<BlockInfo>`: each cached block's code range, guest pc, and a
  copy of its code bytes, sorted by address (a block ends where the next one starts, the last at the last byte
  written), `#[doc(hidden)]` beside `stats` and `code_range`. The cache's `disallowed_types` reason ("never
  iterated", cache.rs:3-8) becomes "iterated only by this function, sorted"; `__private`'s doc (lib.rs:61) and
  translator.md say it serves the profile too.
- `sim_model_cortex_m::__private::translator(&CortexM) -> &Translator<Armv8m>`, `#[doc(hidden)]`, so the example runs
  `cpu_only` and the run loop the bench runner measures.

## Where
- `crates/sim-model-cortex-m/examples/profile.rs`: runs one benchmark on the translator and writes the block map
  and the field offsets; the analysis script (run with `uv run --no-project`, AGENTS rule 1) and the report in
  specs/planned/vectors-and-speed/overhead/, evidence like the spikes' results, not a tool of `x`.

## Tests that decide "done"
- A unit test of `blocks`: after a run, the ranges are sorted, disjoint, inside `code_range`, one per cached block,
  and each holds its block's bytes.
- The report exists with every item of the goal, and its numbers reproduce from its commands.
- `./x gate` passes; the speed check is unchanged.

## Risks
- Classifying host instructions by operands can mislabel an instruction an emitter uses for two purposes; the report
  states each pattern it matched and the look-ahead rule for flag stores.
