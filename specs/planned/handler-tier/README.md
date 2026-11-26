# Milestone: instruction descriptions and the handler tier

Status: in progress (R74, R75): feature 1 done. Builds on [cortex-m-core](../cortex-m-core/README.md). Evidence:
[spikes/handlers.md](../rebuild/spikes/handlers.md), [spikes/descriptions.md](../rebuild/spikes/descriptions.md).

## Goal
Each Armv8-M instruction is described once, following its DDI0553 section: its encodings with their decode steps,
and one operation. One mechanism evaluates the IR: our own backend (R29) on x86-64, as one handler per instruction,
run as threaded code. The hand-written decoders, the lowering, and the interpreter are deleted.

Done when:
- every Armv8-M Mainline integer instruction the current ISA crate covers has a description, citing its section;
- the executor conformance suite, including slicing at every cycle, passes on the handler tier;
- every stored integer L1 vector of `tests/vectors/thumb/` that passes on the interpreter today passes on the
  handler tier;
- CoreMark and the 19 Embench kernels pass their self-checks with the same guest cycles as today;
- the gate's speed check counts the handler tier, its baseline written anew, the change per benchmark in this file
  (no target, the human);
- the handler tier's run loop allocates nothing, and the property generators every executor has run on it;
- the decoders, the `Instr` enum, the lowering, the slot enum, units, the translation key, and
  `sim-engine-interpreter` are deleted; the coding guidelines and testing.md name the handler tier where they named
  the interpreter; `./x gate` passes on the tip.

Out of scope: specialization (until a profile shows a bottleneck); a block tier; context-free IR (with memory views);
overwritten code; exception entry and return; aarch64 hosts; the FPU; MMIO and peripherals.

## The design (R75)
- **Core state and options:** declaration structs with `#[derive(CoreState)]` and (from feature 4, the DSP class) `#[derive(Options)]`;
  one typed 32-bit slot per state field, R0 to R15 as one register file, the pc as R15 holding the current
  instruction's address, and the pseudocode's next-pc and IT-state slots; options are constants of a core.
- **Instructions:** a struct of the instruction's arguments with an `#[instruction(isa)]` impl (its cost from
  feature 3): one `#[ir] fn
  operation(&self, isa)` and `#[encoding(pattern)]` decode functions in plain Rust on numbers, returning
  `Ok(Self { .. })`, `Err(Decode::Undefined)`, or `Err(Decode::Unpredictable)`. Decoding never reads core state.
- **`#[ir]`:** Rust syntax translated into a `const` IR, the one way to write IR; roots (operations, the step, reset)
  are typed `Ir<Context, In, Out>`, helpers are inlined. Helpers exist where DDI0553 defines a shared function with
  logic beyond one op.
- **The `Isa` trait:** `step` (the T bit, the condition test, the operation as an IR argument, the end of the
  instruction) and `reset` (TakeReset).
- **The pseudocode is followed, not copied:** our translation of the PDF's text, exported locally and never
  committed; each description cites section and page.
- **Generated:** the decode tables at compile time in the ISA crate; each instruction's record layout; the handlers
  (the step with the operation inlined), compiled at an instruction's first execution.
- **At run time:** decode results cached by instruction bytes; one record per executed address (the handler, the
  arguments, length, cost, the link to the next record); no specialization and no translation key; an undefined
  instruction raises UsageFault UNDEFINSTR, an unpredictable one is resolved by the core model after the condition
  test (§E2.1.229).

## Crates
| Crate | Changes |
|---|---|
| `sim` | the description IR, `Ir<Context, In, Out>`, the core-state slots, the decode tables' types, the test-only reference evaluator |
| `sim-macros` (new) | `#[derive(CoreState)]`, `#[derive(Options)]`, `#[instruction]`, `#[encoding]`, `#[ir]` |
| `sim-isa-armv8m` | the descriptions, replacing `decode/`, `instr.rs`, `slots.rs`, and `lower/` |
| `sim-engine` (new) | the backend (dynasm-rs, R74), executable memory, and the handler tier; the only crate with `unsafe`, in one private module |
| `sim-engine-interpreter` | deleted |
| `sim-model-cortex-m` | the cycles per cost class, the options' values, the unpredictable choices; `CortexM` runs the handler tier |

## Features
| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | [The description language](descriptions.md): the macros, the description IR and its reference evaluator, the decode tables, the spike's sixteen instructions, the conformance cases ported | the conformance cases and those instructions' L1 vectors on the reference evaluator | done |
| 2 | The instructions the benchmarks need: every instruction the 20 benchmarks execute (gate and bench builds), measured on today's interpreter and checked against a static disassembly of the ELFs | their L1 vectors on the reference evaluator | |
| 3 | The backend and the handler tier: `sim-engine`, x86-64 code per instruction, records, W^X executable memory; cost per instance and `charge`; the benchmarks on the handler tier, the first numbers | the conformance suite with slicing, with the four cost, charge, and sync cases feature 1 left out; the benchmarks against the interpreter's state, memory, and cycles | |
| 4 | The rest of the instructions, by class: data processing, multiply and divide, the DSP extension (with `#[derive(Options)]`, HaveDSPExt), loads and stores, branches, system, and hints | each class's L1 vectors | |
| 5 | The switch: `CortexM` runs the handler tier; deleted: `sim::ir`, today's `Isa`, `Executor`, `TranslationCache`, `CoreState<S>`, `Slot`, the old conformance reference and cases, the decoders, `Instr`, the slot enum, the lowering, `it.rs`, `reset.rs`, and the interpreter; the speed baseline written anew | the benchmarks' self-checks and cycles; every L1 vector | |

Each feature brings the helpers its instructions need. Feature 4's classes are independent once its note settles
which helpers come first: each adds its class's descriptions and tests its class's vectors (chosen by today's
decoder), since a SEE into an undescribed class decodes wrongly until that class lands; the full vector run is feature
5's. They can run in parallel in workspaces the human creates, or one after another.

## Limits
- Only x86-64 hosts run the simulator until an aarch64 backend exists.
- The descriptions are checked against Arm's pseudocode by review against the locally exported text, and by the L1
  vectors and the benchmarks; no tool compares them with the PDF.
- The reference evaluator is a second evaluator of the description IR, test-only, as the conformance reference is
  today; it can't catch an error in a description, only in the backend.

## Measured
Feature 1, from 2026-11-26 12:58 to 16:40 UTC (facts/session-timing.py): lead 4.7 h wall clock, the design
discussion with the human included; one author, 3.1 h (two phases, two fix rounds), and the diff read, 0.2 h (6 %
of the agents' time); the design read ran before the window. `./x gate` 97 s. 5 448 lines of product code, 6 253 of
tests; 1 166 L1 vectors of the sixteen instructions and the 55 ported conformance cases pass on the reference
evaluator; the ISA crate compiles in 1.8 to 2.5 s.
