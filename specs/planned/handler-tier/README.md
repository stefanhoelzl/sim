# Milestone: instruction descriptions and the direct x86-64 translator

Status: done (R74, R75, R76, and the [clean cuts](../../process/README.md#principles)): features 1 to 6 and the
mutation run; redesigned by R76; the lead merges it into `main` once the human approves. Builds on
[cortex-m-core](../cortex-m-core/README.md). Evidence: [spikes/direct.md](spikes/direct.md),
[spikes/descriptions.md](spikes/descriptions.md).

## Goal
Each Armv8-M instruction is described once in the ISA crate: its decoded arguments, its encodings with their decode
steps (following DDI0553), and an emitter that translates it straight into x86-64. A block of guest instructions is
compiled at its first execution; the translator is the only executor. The hand-written decoders, the lowering, the
interpreter, and the description IR are deleted.

Done when:
- every Armv8-M Mainline integer instruction the current ISA crate covers is described and translated, citing its
  section;
- every stored integer L1 vector of `tests/vectors/thumb/` that passes on the interpreter today passes on the
  translator;
- CoreMark and the 19 Embench kernels pass their self-checks with the same guest cycles as today, and runs split at
  any deadline give the same final state;
- the gate's speed check counts the translator, its baseline written anew, the change per benchmark in this file (the
  spike measured 2.5 to 3.9 host instructions per guest cycle, compile included);
- the translated code's run loop allocates nothing;
- the decoders, the `Instr` enum, the lowering, the slot enum, units, the translation key, `sim::ir`,
  `sim-engine-interpreter`, and the description IR (`#[ir]`, the reference evaluator, the described test ISA) are
  deleted; the coding guidelines and testing.md name the translator where they named the interpreter; `./x gate`
  passes on the tip.

Out of scope: aarch64 hosts (deferred, R76.3); MMIO and peripherals; exception entry and return; the FPU; overwritten
code; a per-block register map.

## The design (R76)
- **Exactness:** firmware-observable behavior identical to hardware; the core state exact at block boundaries. A run
  stops at the first block boundary at or after its deadline; slicing gives identical results.
- **Per instruction, in the ISA crate:** a struct of its decoded arguments with an `#[instruction]` impl holding its
  `#[encoding]` decode functions (feature 1, kept) and an emitter in x86 assembly (`x86!`, a thin wrapper over
  dynasm-rs): a Rust function given the block's context (the register map, whether its flags are read, whether C is
  inverted, IT). Helpers are Rust functions emitting x86 sequences.
- **Decoding:** the decode tables computed at compile time (feature 1); a lookup gives the instruction and its
  arguments; nothing decodes at run time.
- **The translator:** a block is a straight run up to a branch or a cap; blocks chain directly; an indirect branch
  goes through a table lookup. What feature 1's `step` did (the condition test, IT, the next pc) is the translator's
  block code.
- **Registers:** a static map, guest R0-R7, SP, LR in host registers across blocks; the rest of the state in memory.
- **Flags:** in EFLAGS within a block, Arm-flag-free instructions mapped to x86 forms that don't touch them (`lea`,
  BMI2 `shlx`/`shrx`, `mov`), C tracked as normal or inverted; conditions and IT blocks as jumps; stored to the state
  at every block end.
- **The cycle budget:** in memory, checked once per block entry; costs from the core model's cost classes, charged
  per block.
- **Memory:** inline fast paths for RAM and flash; slow paths are calls into the address space; a fault ends the run
  with the state exact at the faulting instruction.

## Crates
| Crate | Changes |
|---|---|
| `sim` | the decode half of `sim::desc` (feature 1); the translator's crate interface; later the deletion of `sim::ir` and the description IR |
| `sim-macros` | `#[instruction]` and `#[encoding]` kept; `x86!`; `#[ir]` deleted in feature 3; `#[derive(CoreState)]` deleted with the IR in feature 3; `CoreState` itself deleted in feature 6 (R81) |
| `sim-isa-armv8m` | the descriptions with their emitters, replacing `decode/`, `instr.rs`, `slots.rs`, and `lower/` |
| `sim-engine` (new) | the translator, executable memory, chaining, exits; the only crate with `unsafe`, in one private module |
| `sim-engine-interpreter` | deleted at the switch |
| `sim-model-cortex-m` | the cycles per cost class; `CortexM` runs the translator |

## Features
| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | [The description language](descriptions.md): `#[instruction]`, `#[encoding]`, the decode tables, sixteen instructions; also the description IR, which R76 drops | the conformance cases and the sixteen instructions' L1 vectors on the reference evaluator | done |
| 2 | [The translator core](translator.md): `sim-engine`, `x86!` emitters in `#[instruction]`, the block code, the register map, flags, the budget, chaining, memory fast paths and slow-path calls, exits; feature 1's sixteen instructions translated | those instructions' L1 vectors on the translator; slicing | done |
| 3 | [The instructions the benchmarks need](benchmark-instructions.md), described and translated; the benchmarks on the translator, the first numbers; the description IR deleted | the benchmarks against the interpreter's state, memory, and cycles; the new instructions' L1 vectors || done |
| 4 | [The rest of the instructions](rest-instructions.md), by class: A, DSP and SIMD; B, synchronization and unprivileged accesses; C, system instructions and hints | each class's L1 vectors || done |
| 5 | [The switch](switch.md): `CortexM` runs the translator; the interpreter, the old decoders and lowering, and `sim::ir` deleted; the speed baseline written anew | the benchmarks' self-checks and cycles; every L1 vector || done |
| 6 | [The typed core state](typed-state.md) (R81): a `#[repr(C)]` struct with a named field per register in place of `CoreState<S>`, `Slot`, and `Armv8mSlot`; the translator's offsets from it | the unit tests, the L1 vectors, the benchmarks' stored cycles, slicing || done |

Feature 4's classes share edited places, so one author writes them in order (L17).

## Limits
- Only x86-64 hosts with BMI2 run the simulator until an aarch64 backend exists.
- The emitters state each instruction's semantics in x86; the L1 vectors (Unicorn and QEMU) and, until the switch,
  the benchmarks against the interpreter are their oracles; no tool compares them with the PDF.

## Measured
Feature 1, from 2026-11-26 12:58 to 16:40 UTC (tools/session-timing.py): lead 4.7 h wall clock, the design
discussion with the human included; one author, 3.1 h (two phases, two fix rounds), and the diff read, 0.2 h (6 %
of the agents' time); the design read ran before the window. `./x gate` 97 s. 5 448 lines of product code, 6 253 of
tests; 1 166 L1 vectors of the sixteen instructions and the 55 ported conformance cases pass on the reference
evaluator; the ISA crate compiles in 1.8 to 2.5 s.

Feature 2, from 2026-11-27 00:09 to 11:30 UTC (tools/session-timing.py): lead 11.4 h wall clock, the design
discussion and the unsupervised run (R77) included; one author, 11.1 h wall clock and 2.1 h of tools and model (two
phases, two fix rounds), and two reads, 0.4 h. `./x gate` 60 s. 4 489 lines of product code, 2 026 of tests; the
sixteen instructions' L1 vectors pass on the translator as one-instruction blocks, the lockstep and slicing properties
pass, and valgrind's memcheck (`--smc-check=all`) finds no error in the engine's tests (the properties with 8 cases).

Feature 3, the translator's first numbers (benchmark-instructions.md, "Measured"): 3.22 to 4.26 host instructions per
guest cycle on CoreMark and the 19 Embench kernels in the bench window (QEMU 5.26 to 24.73, Unicorn 10.47 to 92.31),
4.00 to 6.66 with compile and process start included (the interpreter 135 to 301), each benchmark's output, `r0`,
cycles, core state, and memory the same on both.

Feature 3, from 2026-11-27 11:49 to 14:36 UTC (tools/session-timing.py): lead 2.8 h wall clock; one author, 2.8 h
wall clock and 1.9 h of tools and model (two phases, the description IR's deletion, one fix round), and the diff
read, 0.2 h; the design read ran before the window. `./x gate` 46 s. 105 instructions (183 encodings) described and
translated; product code +5 894 / -5 830 lines and tests +1 625 / -3 162, the description IR's deletion included.

Feature 4, from 2026-11-27 14:52 to 16:20 UTC (tools/session-timing.py): lead 1.5 h wall clock; one author, 1.5 h
wall clock and 1.0 h of tools and model (two phases, three classes in order, one fix round), and the diff read,
0.2 h; the design read ran before the window. `./x gate` 111 s. 218 instructions (309 encodings) described and translated, every word today's
decoder decodes named; product code +3 513 / -65 lines, tests +1 582 / -46; the lockstep and slicing properties pass at
20 000 cases.

Feature 5, the speed baseline written anew (`./x speed-baseline`): the speed check's host instructions of the bench
runner's emulation thread between the triggers, the interpreter's in `speed-baseline.toml` at 342053935 and the
translator's now, and the translator's per guest cycle between the triggers (compile included).

| Benchmark | Before | After | Change | Per guest cycle |
|---|---|---|---|---|
| aha-mont64 | 1189977842 | 13663249 | -98.9 % | 3.45 |
| coremark | 840949885 | 21059951 | -97.5 % | 4.84 |
| crc32 | 730859032 | 18319943 | -97.5 % | 3.90 |
| cubic | 1215695115 | 18712055 | -98.5 % | 3.91 |
| edn | 915952949 | 20315253 | -97.8 % | 4.27 |
| huffbench | 860498695 | 13814548 | -98.4 % | 3.25 |
| matmult-int | 1029104070 | 21665846 | -97.9 % | 3.77 |
| minver | 1105519459 | 17074094 | -98.5 % | 3.72 |
| nbody | 815920008 | 11905655 | -98.5 % | 3.78 |
| nettle-aes | 792769694 | 16555844 | -97.9 % | 4.08 |
| nettle-sha256 | 721356190 | 12329578 | -98.3 % | 3.34 |
| nsichneu | 946526687 | 17611466 | -98.1 % | 3.81 |
| picojpeg | 1038813448 | 18113735 | -98.3 % | 3.76 |
| qrduino | 946219195 | 14702411 | -98.4 % | 3.62 |
| sglib-combined | 777547630 | 15705287 | -98.0 % | 3.95 |
| slre | 781738363 | 15121225 | -98.1 % | 4.15 |
| st | 1145252876 | 15672075 | -98.6 % | 3.83 |
| statemate | 426633317 | 11201881 | -97.4 % | 3.54 |
| ud | 885687540 | 16356367 | -98.2 % | 3.58 |
| wikisort | 611218943 | 11395452 | -98.1 % | 4.33 |

Feature 5, from 2026-11-29 18:25 to 19:24 UTC (tools/session-timing.py): lead 1.0 h wall clock; one author, 1.0 h
wall clock and 0.6 h of tools and model (two phases, one fix round), and the diff read, 0.1 h; the design read ran
before the window. `./x gate` 100 s. Product code +253 / -7 226 lines, tests +331 / -1 984: the interpreter, the old
decoder and lowering, `sim::ir`, the executor conformance suite, and the lockstep property deleted.

Feature 6, from 2026-11-29 19:34 to 21:23 UTC (tools/session-timing.py): lead 1.8 h wall clock, the first mutation
run included; one author, 1.0 h wall clock and 0.3 h of tools and model (two phases, one fix round), and the diff
read, 0.1 h; the design read ran before the window. `./x gate` 124 s. Product code +291 / -468 lines, tests +990 /
-971: `Armv8mState` in place of `CoreState`, `Slot`, and `Armv8mSlot`; the speed 0.08 % below the baseline; valgrind
0 errors.

The mutation run (`./x mutants --base b9ac2b3f5`, the sim group with sim-isa-armv8m's and sim-engine's tests, two
jobs, a 300 s build timeout; 2026-11-30): 130 caught, 11 timeouts (mutants that make the decode tables' construction
loop), 203 unviable, 18 missed, every one equivalent (feature 6's diff read):
- crates/sim/src/desc/tables.rs:
  - :34 `*` to `+`: 1 026 slots still exceed the 1 024-group cap, so the probe always finds a free slot;
  - :54 `|` to `^`: the encoding is below 32 and `(instruction + 1) << 5` has its low 5 bits zero, so the bits are
    disjoint;
  - :116 and :180 `|` to `^`: a pattern's bits are a subset of the inverted mask and its value lies within the mask,
    as `#[encoding]` builds them, so the bits are disjoint;
  - :152 `<` to `<=`: an equal first halfword gives the same lowest;
  - :203 the hash replaced by 0 or 1, :205 `<` to `==` or `>`, :209 `>>` to `<<` (which makes the hash constant):
    a constant hash moves only the probe's start, and the groups follow their first appearance, not the hash;
  - :206 `^` to `|` or `&`: the hash's quality only;
  - :379 `<` to `<=`: `place_group(group_count)` sees an empty set and places nothing;
  - :416:49 `|` to `^`: the bits are a subset of `mask2 & !m2` and `v2` lies within `m2`, so they are disjoint;
  - :429 `!=` to `==`: `gather` becomes its complement within the mask, a bijection that build and lookup both use;
  - :561:41 `|` to `^`: `hw1 << 16` and `hw2` are disjoint.
- crates/sim/src/exec/block.rs:
  - :83 `callee_saved` returning false: its one user (sim-engine lib.rs:204) then saves every map register around a
    slow call, which is correct, only slower;
  - :296:19 `|` to `^`: the width's bytes are at most 4 and the align bit is 8, so the bits are disjoint.
