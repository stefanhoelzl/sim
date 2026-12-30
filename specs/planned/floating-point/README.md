# Milestone: floating point

Status: in planning; the design [decided](#decisions) with the human and the milestone read done (2026-12-29), its
eleven findings folded in; features 0 to 3, 6, and 7 built;
4 in work, and 5 after it. Builds on `main` at ef3676ad8, after the interrupts milestone. It takes the backlog's
`A-thumb-fp-move` ([soc-boot](../../backlog/soc-boot.md)) and `A-fp-P4` ([ideas](../../backlog/ideas.md)).

## Goal
A core with the FP extension runs the Cortex-M33's FPv5 single-precision instructions, exact in every result and every
FPSCR flag, and keeps the FP context across exceptions as the architecture says, lazy preservation included. Every
operation has an exact soft float; every operation then gets a faster path in host FP code that a guard keeps exact.
Today every CP10 and CP11 instruction raises NOCP (`crates/sim-arch-armv8m/src/descriptions/system.rs:757`), and an
access to CPACR is a bus fault (`crates/sim-arch-armv8m/src/scs.rs:87`), so firmware built for the FPU stops where it
enables it.

```text
 FP instruction ──► FP ready? ──no──► CP10 allowed? ──no──► NOCP
                      │ yes             │ yes
                      │                 ▼
                      │◄── lazy save, new FP context
                      ▼
          ┌─ move, load, store, sign, select ──► integer code on S0 to S31
          └─ arithmetic, compare, convert ─────► guard holds? ──yes──► host FP code
                                                   │ no, or no native path
                                                   └──► soft float
```

Done when:
- every Armv8.0-M single-precision FP instruction, with the double-precision loads, stores, and moves that the
  Cortex-M33 has, gives the architecture's result and FPSCR; double-precision arithmetic is UNDEFINED, as on the chip;
- the 13 skipped files `tests/vectors/thumb/fp_*.json`, 4 500 cases, pass, and then the vectors recorded on the
  STM32U575 replace them;
- the soft float agrees with Berkeley TestFloat in every rounding mode;
- firmware reads and writes CPACR, FPCCR, FPCAR, and FPDSCR, and reads MVFR0 to MVFR2, at their addresses;
- an exception entry, a return, and a tail chain with an FP context, lazy and not, give the outcomes of the board's
  programs;
- the hard-float benchmarks run in `./x bench` and on the competitors with the same output;
- each native path passes the same tests as the soft float, and a run with the native paths off gives the same
  observations;
- the benchmarks already in `bench/numbers.toml` stay within 2 %, but `irqbench-systick-wfi`, at 3.7 %
  ([decided](#decisions)): a block without an FP instruction pays nothing, and
  the entry and the return pay only on a core with an FPU;
- `./x gate` passes on the tip.

Out of scope: double-precision arithmetic, half-precision arithmetic, and MVE, which the Cortex-M33 lacks; the
Security Extension's part of the FP context; the MPU's checks of a lazy save; the out-of-order completion of FP
instructions; measured cycles, since no document gives the Cortex-M33's
([timing notes](../../hardware/cortex-m33/ref/timing-notes.md)).

## Features
Proposed; each design note may split or merge them. No chip turns the FPU on before feature 3: until then an exception
entry would lose the FP context. The tests of features 1 and 2b turn it on themselves.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 0 | Hard-float benchmarks on the competitors: kernels of open firmware's patterns, such as a filter, a control loop, a matrix product, and a context switch between two threads with FP contexts, built with `-mfpu=fpv5-sp-d16 -mfloat-abi=hard`; their output agreed on the competitors; the existing ELFs keep their bytes; nothing of sim | | [built](fpbench.md) |
| 1 | FP state, registers, and moves: [the type `Fpu`](#the-fpu) over a trait, with its implementations `NoFpu` and `Fpv5Single`; S0 to S31, FPSCR, and CONTROL.FPCA in the state; CPACR, FPCCR, FPCAR, FPDSCR, and MVFR0 to MVFR2; [the FP check](#the-fp-check); VMOV, VLDR, VSTR, VLDM, VSTM, VPUSH, VPOP, VABS, VNEG, VSEL, VMRS, and VMSR; the FP cost classes | 2a | [built](fp-state.md) |
| 2a | [One call from generated code into Rust](#the-call-into-rust) in place of `rare`, the exception decisions moved onto it; no change of behavior | | [built](call.md) |
| 2b | Arithmetic in soft float: legacy's `fp.rs` ported, and every instruction that rounds, compares, or converts; the TestFloat oracle back | 1 | [built](soft-float.md) |
| 3 | The FP context across exceptions: [the FP frame](#the-fp-frame), lazy preservation with its faults, FType, the tail chain, and CLRONRET; then the bench machine turns the FPU on | 1 | [built](fp-context.md) |
| 4 | FP vectors on the board: S registers and FPSCR in the vector format, the protocol, the runner, and the plan; recorded on the STM32U575; the FP JSON files go | 2b | [in work](fp-vectors.md) |
| 5 | FP programs on the board: the sweep of the new registers, NOCP, the frames, lazy preservation, its faults, and a context switch, recorded and replayed; among them the choices that [feature 3's note](fp-context.md#how) lists | 3, 4 | [designed](fp-programs.md) |
| 6 | The benchmarks of feature 0 in `./x bench` and against the competitors, and a profiling run that gives the soft float's share of the host time | 0, 2b, 3 | [built](fp-benchmarks.md) |
| 7 | [Native paths](#native-paths) for every FP operation | 6 | [built](native-paths.md) |

Feature 2a comes first, then 1, then 2b and 3 in parallel, and feature 0 beside them all. Features 4 and 5 each need a
session with the board.

## Design
### The FPU
The FPU is a unit that holds its own logic behind a trait, and the core calls it without knowing which one it
has. The chip picks it with a constant of `CortexMChip`, beside its count of interrupts:

```text
 CortexMChip::FPU: Fpu ──► the trait Unit: NoFpu | Fpv5Single

 the core calls                              NoFpu                 Fpv5Single
   decode a word of CP10 or CP11             NOCP                  its instructions, else UNDEFINED
   write the FP part of an entry, a return   nothing               the FP frame, FType
   read, write a register of the FPU         a bus fault           FPCCR, FPCAR, FPDSCR, MVFR0 to MVFR2
```

- **No question about the kind of FPU** is in the core, neither a `match` nor a flag such as `has_double`. A core
  without an FPU has `NoFpu`, whose instructions raise NOCP and whose registers are bus
  faults, as every register that isn't built.
- **Double precision** would be one more implementation: it decodes its own instructions and passes every other word to
  `Fpv5Single`. Nobody builds it here.
- **No cost in the code that runs:** the core calls the trait where a block is written and at an access to one of the
  registers. The code of a block holds the result, not the call.
- **The state stays in `Armv8mState`:** the code reaches the state at fixed offsets, so S0 to S31 and FPSCR are there
  with every FPU, unused with `NoFpu`.
- **Closed to other crates:** a chip picks an implementation and can't write one, since the methods work on the
  translator's internals. `Fpu`, an opaque struct over the trait, and `CortexMChip::FPU` are crate interfaces, as
  `CortexMChip` is until the public API for building machines.
- **No default:** each chip names its FPU, and one that doesn't fails to compile. The bench machine and the
  CPU-only one have `Fpu::FPV5_SINGLE`.
- **How a register access reaches it:** `Translate::read_own` and `write_own` get the state and no architecture
  (`crates/sim/src/exec/block.rs:264`), and so does a state function. The state carries the FPU, written at
  reset as `priority_mask` is, in a small type of its own that gives the state its `Copy`, `Eq`, and `Default`.
- **Each FPU has decode tables of its own.** The vector generator plans the core's instructions
  (`crates/sim-vectors/src/cases.rs:29`), so it sees no FP instruction until feature 4 gives the vector format their
  state.

### The FP check
One word of the state, `fp_ready` in legacy, says that no FP instruction has anything to check: CP10 allows the
current privilege, no lazy save is pending, and the FP context is active or FPCCR.ASPEN is 0. A block tests it at its
first FP instruction, and again where a path could have skipped that test. Otherwise the check does what
`CheckDecodeFaults` and `ExecuteFPCheck` do [DDI0553 rB.z §E2.1.127 p.1977-1978].

- **Every way in:** a stepping version is entered at any boundary, also behind the block's first test, and a cold copy
  in the middle of an instruction. Both test at every FP instruction, and a test enters at the second one.
- **What keeps the word true:** it mirrors CPACR, FPCCR, CONTROL, and the mode. CPACR and FPCCR lie in a private type
  whose setters clear it, as `StackLimits` does (`crates/sim-arch-armv8m/src/state.rs:187`). CONTROL and the mode keep
  their words, whose writers clear it: a named invariant with its sites and tests
  ([feature 1's note](fp-state.md)). Features 1 and 3 both write through it.
- **Every writer** ends the block, or makes it test again. Feature 1's note shows this for each.
- **NOCP before UNDEFINED** is the simulator's choice for CP10 and CP11, from the pseudocode's order; the notes hold it
  as unclear ([instruction-set.md](../../hardware/cortex-m33/ref/instruction-set.md)). For other coprocessors the board
  raises UNDEFINSTR first for some words (`crates/sim-arch-armv8m/src/descriptions/system.rs:771`). Feature 4 records
  such words of CP10 and CP11 with CPACR 0, which settles it.
- Legacy's design with its reasons is in
  `4aadb1006:legacy/specs/architecture/fp-and-stack-limit.md`.

### The call into Rust
One call, which a block writes with a Rust function and its arguments, and which replaces `BlockOut::rare`,
`Translate::rare`, and their address in `Layout`. The function's signature says what it can touch:

```text
 values in, value out      up to four u32 -> u64              fp_add(a, b, fpscr)
 the core's state          fn(&mut Armv8mState, ...)          take_exception(state, 0)
                                                              exception_return(state, exc_return)
```

- **A value function** can't reach the core: its operands come in host registers, and the result and the new FPSCR come
  back in one. **A state function** gets the state and nothing else, as `rare` does today. The exception decisions stay
  state functions, since they read and write many words of the state.
- **The names say what happens.** `rare` picks between two functions by its `kind`
  (`crates/sim-arch-armv8m/src/exceptions.rs:56`); each becomes a call of its own, and the name goes.
- **The cost** is the same call for both: the map's caller-saved registers kept around it. Only a state function that
  uses R0 to R7, SP, or LR needs them written to the state before and read after, which the exception blocks already do.
- **The boundary:** generated code calls an `extern "C"` function itself, with no trampoline, so the engine's
  `rare_path` (`crates/sim-engine/src/native.rs:1456`) goes, and the contract of `Translate` and the engine's `enter`
  hold the argument for its soundness. [Feature 2a's note](call.md) gives the types, and what keeps a function of
  another architecture's state out.
- **Not part of it:** the accesses' calls, which also carry the budget, a fault, and the end of a run.

### The soft float
- **Source:** `4aadb1006:legacy/crates/sim-isa-thumb/src/fp.rs`, 1 259 lines, follows the manual's pseudocode name by
  name. It takes the operands and FPSCR and returns the result and the new FPSCR.
- **TestFloat:** its pin and its build left the tree on 2026-12-09; `sources/manifest.toml` still has the source.

### The FP frame
- **Entry:** with FPCA 1 the frame has 0x68 bytes, not 0x20. FPCCR.LSPEN 1 reserves the FP part and records FPCAR and
  the fault bits; LSPEN 0 stores it at once [DDI0553 rB.z §E2.1.335 p.2061-2062]. The entry's code in
  `crates/sim-arch-armv8m/src/translate/exception.rs` knows the basic frame alone.
- **Return:** `EXC_RETURN` is the address of the return block's key, so FType is known where the block is written, and
  only a return with an FP frame has the code that loads it. Today the block ignores FType.
- **What both blocks gain on a core with an FPU,** with a basic frame too: the entry tests FPCA and clears it; the
  return sets FPCA to NOT FType [DDI0553 rB.z §E2.1.330 p.2058] and tests CLRONRET [§E2.1.121 p.1972]; both change what
  the FP check's word says. `NoFpu` writes none of it.
- **The lazy save** stores to guest memory, which a state function can't do, so it is a block of its own, beside the
  exception and the return block:

```text
 FP check ──LSPACT──► CP10 as recorded, SPLIMVIOL ──► save block ──► stores ──► LSPACT 0 ──► the instruction
                                                      ▲                │ fault
                                                      └── the state holds the fault ◄── Translate::fault
                                                            └──► decide ──► taken now | lockup
                                                                       └──► pended, LSPACT 0 ──► the instruction
```

  - A value of the state's `exception`, `SAVING`, says that a save runs. It gives the block's key, and
    `Translate::fault` records LSPERR by it, where today it would record a precise data bus error.
  - The check's Rust function decides the refused CP10, a fault that the block finds at its start, and SPLIMVIOL, which
    needs no block [DDI0553 rB.z §E2.1.331 p.2058-2060].
  - The block comes back to its start after a fault and tests for it first, as the exception block does, so it never
    stores again after one. The three outcomes are `TakePreserveFPException`'s [§E2.1.401 p.2079-2080].
  - A spike built the block with each outcome ([its report](spikes/lazy-save.md)).
- **UNKNOWN values** keep the old ones, as the entry's do.

### Native paths
A native path computes in SSE and keeps the result only where it equals Arm's bit for bit, flags included. The guard
tests FPSCR, for round to nearest, FZ 0, and IXC already set, and then the result, which has to be finite and clear of
the underflow range, or an exact zero. Everything else calls the soft float.

- **Every operation has one** ([feature 7's note](native-paths.md)). A fused operation needs a host with FMA; without it
  double precision gives the same result, behind a test for a tie.
- **Why a guard:** x86 has another default NaN, picks another NaN operand, flushes after rounding where Arm flushes
  before, and detects tininess after rounding where Arm does before.
- **Why not MXCSR's flags:** the guard needs no read of the host's flags, whose cost would come with each operation.

## Oracles
| What | Oracle |
|---|---|
| results and flags of an instruction | the FP JSON files, from QEMU and Unicorn, which is derived from QEMU, so the two are not independent; TestFloat; then the board's vectors |
| flush-to-zero, default NaN, half precision | the FP JSON files until the board's vectors: TestFloat has neither FZ nor AHP |
| registers, frames, lazy preservation | the manual's pseudocode until the board's programs |
| native paths | all of the above, and the same runs with the paths off |

## Risks
- **The entry's and the return's common path** gains a test of FPCA. `irqbench` shows its cost, and the 2 % limit holds
  for it too.
- **The board's runner** steps a case by an exception, whose entry would stack the FP context into the case's stack
  window. Its setup also writes CPACR 0 (`hardware/fw/probe/vectors-runner/src/main.rs:251`). Feature 4's note starts
  with a spike on the board.
- **Fixed bounds:** VLDM and VSTM move up to 32 registers, and the FP frame has 26 words. A stage holds 16 words
  (`BlockOut::STAGE`), an instruction writes at most 14 cold paths (`COLDS_PER_INSTRUCTION`), the frame's loop has the
  basic frame's size in its code, and the cost classes `LoadMultiple` and `StoreMultiple` end at 16. The S registers
  live in the state, so their loads and stores may need no stage.
- **The soft float is slow:** an operation takes 89 to 664 host instructions, its call included
  ([measured](soft-float.md#the-cost)), where a VMOV takes 2. Feature 6 measures its share of a benchmark.
- **Cycles are estimates:** the FP classes take the Cortex-M4's values, as the others do, and the instructions that
  the Cortex-M4 lacks take 1 cycle.

## Decisions
- `irqbench-systick-wfi` may rise by 3.7 % over the milestone (the human, 2026-12-30), where the limit is 2 %. Why: it
  does little but sleep and wake, 100 000 times a second, so the entry's work for the FP context and the look at MXCSR
  once a run show there alone.
- Every FP operation gets a native path, and the guard tests FPSCR and the result, not each operand (the human,
  2026-12-30; [feature 7's note](native-paths.md#decisions)).
- The FP speed target is QEMU's: in each kernel of `fpbench` sim is at least as fast as QEMU, on the wall times of
  `./x bench-reference` (the human, 2026-12-30). Why: QEMU is the fastest of the competitors there, 3.4 to 5.6 times as
  fast as sim's soft float.
- Feature 7 starts before the board's work (the human, 2026-12-30). Why: a native path has to equal the soft float,
  which tests it without the board. An error that the board shows in the soft float is mended there, and the native
  paths are tested again.
- The lazy save's mark is a value of the state's `exception`, and the check decides CP10 and SPLIMVIOL (the human,
  2026-12-30), not a word of its own and three tests in the block. Why: the spike needed two changed places, not five.
- A chip names its FPU by `Fpu`, an opaque struct over the crate's own trait `Unit` (the human, 2026-12-29), not by
  `&'static dyn Fpu`. Why: a public trait whose methods name private types fails the lints, and other crates could call
  it. The trait holds the logic as before.
- A core without an FPU answers its registers with a bus fault (the human, 2026-12-29), where the architecture has them
  read as zero. Why: no chip we model lacks an FPU, so the zeros would have no user.
- Generated code calls a state function itself, with no trampoline in the engine (the human, 2026-12-29). Why: one
  `unsafe` block less, and one mechanism for state and value functions.
- Each FPU has its own decode tables (the human, 2026-12-29). Not one table with FP entries marked. Why: a mark is a
  question about the kind of FPU in the core.
- Feature 1 builds on 2a (the human, 2026-12-29), not beside it. Why: the FP check's cold path is then a Rust function
  that a test can call.
- The state carries the FPU, written at reset (the human, 2026-12-29). Not the architecture's value passed beside the
  state. Why: the engine already points into that value, so passing it changes `unsafe` code; the state has a precedent.
- The lazy save is a block of its own, after a spike (the human, 2026-12-29). Why: only a block stores to guest memory,
  and `TakePreserveFPException` has three outcomes that no code has built yet.
- `CortexMChip::FPU` has no default (the human, 2026-12-29). Why: there are few chips, and each can say what it has.
- The FPU's logic is in a trait, picked by a constant of `CortexMChip` (the human, 2026-12-29). Not an
  enum or a struct of facts. Why: the core then asks nothing about the kind of FPU, and another FPU changes no code of
  the core.
- One call from generated code into Rust serves the soft float and the exception decisions, and `rare` goes (the human,
  2026-12-29). Why: one mechanism, whose function's signature says what it can touch, and names that say what happens.
- `legacy/` left the tree on 2026-12-29 (ef3676ad8 on `main`), which takes the place of the first decision, that
  feature 2b deletes `legacy/crates/sim-isa-thumb/`. Feature 2b ports from the Git history at 4aadb1006.
- Soft float first, then native paths in the same milestone, not deferred (the human, 2026-12-29). Why: the native
  paths need the soft float for every case that their guard refuses, and as an oracle.
