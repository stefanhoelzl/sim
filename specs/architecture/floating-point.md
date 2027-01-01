# Floating point: the FPU, its context across exceptions, and the native paths

Crates: `sim`, `sim-engine`, `sim-arch-armv8m`, `sim-model-cortex-m`
Read first: [the translator](translator.md), [interrupts](interrupts.md), and the hardware facts,
[exception-model.md](../hardware/cortex-m33/ref/exception-model.md) and
[instruction-set.md](../hardware/cortex-m33/ref/instruction-set.md)

A core with the FPU of the Cortex-M33 runs the single-precision instructions of FPv5, exact in every result and every
flag of FPSCR, and keeps the FP context across exceptions as the architecture says, the lazy save included. An
operation runs as an SSE instruction behind a guard; where the guard refuses, an exact soft float runs, which uses no
host FP. [ISA vectors](isa-vectors.md) and [the board's programs](board-programs.md) test both against an STM32U575.

```text
 FP instruction ──► the check holds? ──no──► execute_fp_check ──► NOCP | the save block | a new context
                      │ yes  ◄──────────────────────────────────────────────────────┘
          ┌───────────┴───────────┐
          ▼                       ▼
 a move, a load, a store:   an operation: guard holds? ──yes──► SSE instruction
 integer code on S0 to S31                   └──no──► soft float
```

- `sim::exec` holds how generated code calls Rust, `BlockOut::call_state` and `call_value`, and `FpForm`, how a
  translator writes an FP operation.
- `sim-engine` picks the form by the host's CPU and holds MXCSR
  ([`stubs`](../../crates/sim-engine/src/stubs.rs)).
- `sim-arch-armv8m` holds the FPU and its state ([`fpu`](../../crates/sim-arch-armv8m/src/fpu.rs)), the instructions
  ([`descriptions::fp`](../../crates/sim-arch-armv8m/src/descriptions/fp.rs)), the check and the context's moves
  ([`translate::fp`](../../crates/sim-arch-armv8m/src/translate/fp.rs)), the native paths
  ([`translate::native`](../../crates/sim-arch-armv8m/src/translate/native.rs)), and the soft float
  ([`softfloat`](../../crates/sim-arch-armv8m/src/softfloat.rs)); each module's rustdoc has its rules.
- `sim-model-cortex-m` has a chip name its FPU, `CortexMChip::FPU`, and holds the cycles of the FP cost classes.

## Concepts
- **FP context**: the registers S0 to S15 and FPSCR of the code that uses the FPU, active while CONTROL.FPCA is 1.
- **The check**: what each FP instruction does first, the architecture's `ExecuteFPCheck`; it asks whether CP10 allows
  the instruction, makes a pending save, and starts a new context where FPCCR.ASPEN asks for one.
- **`ready`**: a word of the state, 1 only where the check has nothing to do.
- **The lazy save**: the store of an interrupted context, which an entry only reserves room for (FPCCR.LSPACT 1), at the
  first FP instruction after it.
- **The save block**: the block of generated code that makes it, beside the exception block and the return block.
- **Native path**: an operation's SSE instruction with its guard.
- **State function**, **value function**: a Rust function that generated code calls with the state, or with values
  alone.

## How it works
### The FPU of a chip
- **A chip names its FPU** by a constant without a default: `Fpu::NONE` or `Fpu::FPV5_SINGLE`. `Fpu` is an opaque type
  over the crate's own trait `Unit`, which holds what an FPU does: the instruction of a word of CP10 or CP11, its
  registers, the bits of `CONTROL`, and its part of an entry's and a return's code. The core asks nothing about the
  kind of FPU, and with `Fpu::NONE` the exception blocks are those of a core that knows no FPU.
- **Each FPU has its own decode tables,** beside the core's. Without an FPU every FP word raises NOCP, and the FPU's
  registers are bus faults, as every register that isn't built.
- **The state carries the FPU,** with its registers in a private type, `FpState`. `field!` refuses it, and
  `translate::fp` alone knows its offsets.

### The check
- **One test a block.** The first FP instruction of a block compares `ready` with 0; its cold path calls
  `execute_fp_check` and raises NOCP where the word is 0 after it. The emitter tracks that the check holds, so the FP
  instructions behind it have no test, until a write of what the word mirrors, a boundary of a stepping version, or a
  path that joins without it. So a block without an FP instruction pays nothing.
- **A word that doesn't execute,** UNDEFINED or UNPREDICTABLE, checks CP10 alone, in its decode
  [DDI0553 rB.z §E2.1.46 p.1941], and neither saves nor makes a context. A word of CP10 or CP11 that the encoding tables
  of Armv8.0-M don't allocate raises UNDEFINSTR without a check, the board's answer to an IMPLEMENTATION DEFINED choice
  [§E2.1.229 p.2021-2022]. An empty VLDM or VSTM makes the whole check, then does nothing, also the board's.
- **A block ends** before an instruction whose accesses would pass 672 cold paths, 48 times 14, since each word of a
  VLDM or a VSTM has one.

### Calls from generated code
- **The code calls the function itself,** with no trampoline. `call_state` passes the state's address and one number;
  its type names the architecture, so a function of another state doesn't compile. `call_value` passes four numbers,
  each a field of the state or a constant, and its signature reaches no state.
- **Why the reference is sound:** the pointer is the live state's, no other reference to the state lives while
  generated code runs, and no access helper runs inside a state function (the engine's half); the function belongs to
  the architecture and touches the state alone (the architecture's half, `Translate`'s `# Safety`). A panic in either
  function aborts.

### An operation
- **The guard** tests FPSCR for round to nearest, FZ 0, and the inexact flag, `IXC`, already set, then the result:
  finite, and larger than the underflow range or an exact zero. No operand needs a test but where the result hides a
  NaN: with FZ 0 an infinity, a NaN, or a subnormal operand shows in the result or gives the same result on both
  sides. What each condition refuses is in `translate::native`'s rustdoc.
- **Why a guard:** x86 has another default NaN, picks another NaN operand, flushes after the rounding where Arm flushes
  before it, and finds an underflow after the rounding where Arm finds it before. Reading the host's flags instead would
  cost more than the guard.
- **The cold path** has the zero of a zero operand, a second guard for FZ 1, and the call of the soft float. So firmware
  that never sets `IXC`, whose every result is exact, stays in the soft float.
- **Three forms** (`FpForm`): with FMA and F16C; without them, a fused operation in double precision behind a test for a
  tie, and the half-precision conversions soft; and the soft float alone, for tests. The engine picks one by the CPU.
- **MXCSR:** a run reads it once, at its start. With the default control bits it enters by the entry stub, which has
  no test; with others, a host program's flush to zero for example, by a holding stub, which loads the default and
  puts the word back when the code returns. Rust never loads another word, which the standard library calls undefined
  behavior.
- **The soft float** transcribes the manual's pseudocode in integer arithmetic. Each operation is a function whose
  address the code calls; what an instruction fixes, such as a rounding, is a constant argument or a const generic, so
  nothing picks an operation at run time.

### The context across exceptions
- **An entry with FPCA 1** stacks a frame of 0x68 bytes, by a `PushStack` of its own behind the block's code. With
  FPCCR.LSPEN 1 it reserves the FP words and records the context in FPCCR and FPCAR; with LSPEN 0 it checks CP10 and
  stores them at once.
- **The first FP instruction after it** finds LSPACT 1 in `execute_fp_check`. A value of the state's `exception`,
  `SAVING`, then names the save block, the instruction's address in `ret`. The block stores the 17 words, clears LSPACT,
  and goes back to the instruction, which makes its check again.
- **A fault of the save** comes back to the block's start, which tests for it first and never stores again after one.
  `take_preserve_fp_exception` then decides as the architecture does: taken now, locked up, or pended, with LSPACT 0 and
  the instruction going on. A fault can pend so while it isn't enabled, and the core takes only an enabled one.
- **A return** gets the frame's size from FType. With LSPACT 1 the registers still hold the context, and it loads
  nothing; else it checks CP10 for the mode returned to and loads the words. A tail chain keeps FType, and
  FPCCR.CLRONRET clears S0 to S15 and FPSCR.
- **Below the stack limit** an entry, with an FP context or without, stores the return address and the xPSR where they
  lie at the limit or higher, and no other word; it makes no check of CP10. Both are the board's.

## Guarantees
- Sim gives the board's outcome on every recorded FP input and FP program.
- A native path gives the soft float's result and FPSCR, bit for bit, and a run gives the same observations in each
  form.
- The soft float agrees with Berkeley TestFloat in every rounding mode.
- A run cut at any cycle, also around a save, ends as the whole run does.

## Performance
- By `./x bench-reference` sim runs the three arithmetic kernels of [`fpbench`](benchmarks.md#fpbench) in 0.24 to 0.39
  of QEMU's time, and its context switch between two threads in about a sixtieth.
- An operation that takes its native path is 11 to 17 host instructions, the soft float with its call 89 to 664.
- With the FPU an entry without an FP context has 2 more host instructions, a return 3 on the main stack.
- The cycles are the Cortex-M4's [100166 r0p1-04 §7.2.3 p.7-67, p.3-48], as no document gives the Cortex-M33's; those of
  a lazy save, of an entry that reserves its words, and of a return that loads none are estimates.

## Limits
- Double precision, half-precision arithmetic, and the vector extension aren't built: the Cortex-M33 has none of them.
  The Security Extension's part of the context isn't built either.
- SHCSR isn't built, so firmware can't enable BusFault or UsageFault, and a save's fault escalates.
- No exception interrupts a save, which is IMPLEMENTATION DEFINED [§E2.1.331 p.2059]; the Cortex-M33 restarts it, which
  firmware sees in its timing alone.
- An FP instruction that its own save overwrites runs as the new bytes, where a core has fetched the old ones.
- What the manual calls UNKNOWN after a save or an entry keeps its value.
- The STM32U5's interrupt 95, which follows FPSCR's flags, isn't built (backlog `A-fpu-interrupt`).

## Invariants not enforced by types
- **`fp-ready`**: `ready` is 1 only where CPACR.CP10 lets the current privilege run FP instructions, FPCCR.LSPACT is
  0, and FPCCR.ASPEN is 0 or CONTROL.FPCA 1. In Rust a type carries it for CPACR and FPCCR: `FpState`'s fields are
  private, and their setters clear the word. No type carries it for the mode and for CONTROL, whose words stay among
  the state's own. Their writers clear it: `MSR` to CONTROL (`write_control`), an entry with an FP context
  (`reserve_fp_frame`), a tail chain and a return's fault (`exception_return`, `return_fault`), a return in the
  generated code (`Emitter::restore`), and the reset. An entry without an FP context leaves it: 1 with FPCA 0 implies
  ASPEN 0, and the privilege only rises at an entry. Its exit: a type that holds IPSR and CONTROL behind setters. The
  tests that check it from outside are those of `tests/exceptions/fp.rs` whose names end in `check_again` or
  `clears_the_check`.

## Decisions
The human decided each of these, but where it says otherwise.
- An FPU's logic is in a trait, which a constant of the chip picks, without a default. Not an enum or a struct of facts.
  Why: the core asks nothing about the kind of FPU, and another FPU changes no code of the core.
- A chip names an opaque type over that trait, not `&'static dyn` it. Why: the trait's methods name private types, and
  another crate could call them.
- Each FPU has its own decode tables. Not one table with the FP entries marked. Why: a mark is a question about the
  kind of FPU.
- Without an FPU its registers are bus faults, where the architecture reads them as zero. Why: no modeled chip lacks
  an FPU, so the zeros would have no user.
- One mechanism calls Rust from generated code, for the soft float and the exception decisions. Why: the function's
  signature says what it can reach.
- Every operation has a native path, not only those that a benchmark shows. Why: each is a few lines on the common
  guard, and firmware has other mixes than the benchmarks.
- The guard tests FPSCR and the result, not each operand. Why: it's as exact, and 10 to 12 % faster.
- S registers stay in the state, not in the host's SSE registers across a block. Why: the kernels would gain up to 35
  %, which the target doesn't need, for an invariant that every writer of an S register has to keep.
- FZ 1 has a guard of its own, though no benchmark sets FZ. Why: without it such firmware runs in the soft float.
- A stub holds MXCSR, not Rust at a run's start and end. Why: the documentation of Rust calls the second undefined
  behavior.
- The lazy save is a block, and its mark a value of the state's `exception`. Why: only a block stores to guest memory,
  and a word of its own would need a case in five places, the value in two.
- An entry below the stack limit follows the board. Not a store of nothing, the choice before it. Why: the manual
  leaves it open, and one rule explains every recorded case.
- CLRONRET clears without a check of CP10, and first where a save is pending; SPLIMVIOL is 0 where the limit lies inside
  the frame; a *RDY bit of FPCCR counts with HFRDY alone. Why: the manual is open or contradicts itself there, and the
  board gives these (the lead's).
- The speed target is QEMU's, in each kernel of `fpbench`. Why: it's the fastest of the simulators that `./x
  bench-reference` runs.
- `irqbench-systick-wfi` may be 3.8 % slower than before the FPU, over the limit of 2 %. Why: it does little but sleep
  and wake, 100 000 times a second.
