# Feature 5: the translator's overhead, profiled

Status: agreed by the human (2026-11-30), with the hidden engine function; the design read next. Milestone:
[vectors-and-speed](README.md). Backlog: `A-translator-overhead`. This feature measures and reports; it changes no
behavior. The human decides what changes from its report.

## Goal
Where the translator's host instructions go: the whole run costs 4.0 to 6.7 host instructions per guest cycle, the
bench window 3.2 to 4.3, the spike 2.5 to 3.9 (handler-tier feature 3). Done when a report in this milestone's
directory gives, for CoreMark and nsichneu (the backlog's two) and the totals of all 20 benchmarks:
- the whole run split into process start and ELF load, compiling (the Rust that writes blocks), the generated code,
  and the slow-path calls into the address space;
- inside the generated code, the share of each overhead the backlog names: the flag stores before each access and
  each clobbering scope, the reloads and stores of the unmapped registers R8 to R12, the exits and the budget checks,
  against the instructions that do the guest's work;
- the ten hottest blocks of each, their guest instructions and their host code, classified the same way;
- every number with the command that produced it.

## Method
- **The split by phase:** callgrind (`valgrind --tool=callgrind`, deterministic counts) on the bench runner, with
  the translator; the Rust functions give start, load, compiling, and the slow paths; the generated code shows as
  anonymous addresses, the rest.
- **Inside the generated code:** callgrind's per-address counts (`--dump-instr=yes`, `--smc-check=all`) give how
  often each host instruction ran. A map from address range to block (its guest pc) and a disassembly of each hot
  block's code let the analysis classify each host instruction by the emitter pattern it belongs to.

## The choice for the human
The block map needs the engine to say where each block's code lies. Two ways:
1. **A `#[doc(hidden)]` engine function** in `sim_engine::__private`, beside `stats` and `code_range`, that lists
   each block's code range and guest pc; the profile example calls it after the run. A small addition to the
   engine's hidden test interface; no behavior changes. The human chose this (2026-11-30).
2. **No product code:** the analysis finds blocks by disassembling the whole arena from `code_range` and splitting
   it at the exits' known byte patterns. No engine change, but it guesses block boundaries.

## Where
- An example, `crates/sim-model-cortex-m/examples/profile.rs`, that runs one benchmark on the translator and writes
  the block map; the analysis script and the report in specs/planned/vectors-and-speed/overhead/ (evidence, like the
  spikes' results, not a tool of `x`).

## Tests that decide "done"
- The report exists with every item of the goal, and its numbers reproduce from its commands.
- `./x gate` passes; the speed check is unchanged (no behavior changes).

## Risks
- Classifying host instructions by emitter pattern can mislabel an instruction an emitter uses for two purposes; the
  report states each pattern it matched.
