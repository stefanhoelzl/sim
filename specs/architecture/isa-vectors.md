# ISA vectors

Crates: `sim`, `sim-arch-armv8m`, `sim-vectors`, `sim-vectors-format`, `vectors-protocol`, `vectors-runner`,
`vectors-oracle`
Read first: [testing.md](testing.md#isa-tests-an-instruction-set-and-a-core), [the vector files](../../tests/vectors/README.md)

The ISA vectors test the Armv8-M translator one instruction at a time against silicon. A generator plans the cases
from the ISA's own decode tables, an STM32U575 runs each case, and the board's outcome is the expected outcome; the
ISA tests run the same cases on the simulator. The design keeps three parts apart: the ISA says what a word is and
what it does, the generator says which cases to test, and the board says what each case gives. The steps link only
by files.

```text
 sim-arch-armv8m: decode tables, typed fields, facts, verdict
        │
        ▼
 sim-vectors: plan ──► inputs/<class>.txt ──► vectors-oracle ──► results/<class>.txt
                              │                  │      ▲                 │
                              │          records ▼      │ outcomes        │
                              │             vectors-runner (the board)    │
                              │                                           ▼
                              │                          sim-vectors: expect ──► expected/<class>.txt
                              │                                                          │
                              └─────────────► ISA tests (sim-arch-armv8m/tests/isa) ◄────┘
```

- `sim-arch-armv8m` holds the decode tables, the typed fields, the facts, and the translator's verdict.
- `sim-vectors` plans the rows of each encoding and writes the inputs (`./x vectors inputs`), and takes the expected
  outcomes from the results alone (`./x vectors expect`).
- `vectors-oracle` runs on the host under `./x hw` and drives the board through the STLINK-V3E with probe-rs
  (`./x vectors record`).
- `vectors-runner` runs in the STM32U575's SRAM2 and runs each case; `vectors-protocol` is the batch and outcome
  records they exchange in SRAM3.
- The ISA tests replay each input with its expected outcome.
- All of them share `sim-vectors-format`: the files, the windows of the memory map, the patterns' bytes, the input
  hash, and the route of a run.
- `vectors-oracle`, `sim-vectors`, and `sim-vectors-format` also run and hold
  [the board's programs](board-programs.md), short assembly programs with their handlers.

## Concepts
- **Class**, **input**, **result**, and **expected outcome**: a described instruction (or `undefined`), one case of
  it, the board's outcome of a case, and the outcome the ISA tests check;
  [the vector files](../../tests/vectors/README.md#the-files) define their formats.
- **FP class**, **FP case**: an instruction of the FPU, or `undefined-fp`, the words of CP10 and CP11 that the FPU
  doesn't execute; a case of one, whose state also has the FP registers, S0 to S31, FPSCR, FPDSCR, CP10's access, and
  FPCA ([the files](../../tests/vectors/README.md#an-fp-class)).
- **Standing word**: a word the plan tests as itself. The decode tables give it an encoding, it's no instruction of
  another extension the board implements, and the translator's verdict at its place in an IT block isn't
  UNPREDICTABLE. An UNDEFINED word stands.
- **UNPREDICTABLE rows**: the rows after the plan of an encoding, of words that don't stand, which test the
  simulator's UNPREDICTABLE table against the board.
- **Typed field**, **facts**, and **verdict**: what the ISA gives the generator, below.
- **Hint**: per encoding, what only test design decides (`sim_vectors::plan::hints`).
- **Run**: one execution of an input on the board, unmasked (PRIMASK and FAULTMASK 0) or masked (the case's own).
- **Stepping mechanism**: how the board runs the one instruction of a run, a `Mode` of the format crate: the
  `DebugMonitor` step (`Monitor`), the debugger's halting step (`Halting`), or no step at all (`Bkpt`).
- **Route**: the stepping mechanism of an unmasked run, decided from the input alone (`route`).
- **Careful path**: a halting run on which the debugger also reads SP and the bytes under it that the frames of the
  run take: 0x24, of an FP case 0x6C.

## How it works

### What the ISA gives the generator
The generator takes the instruction set from `sim-arch-armv8m` alone, through three interfaces, and holds the test
design itself. It has two sets of decode tables (`sim_vectors::tables`): the core's, on a core without an FPU, and the
FPU's, on a core with it, whose instructions come after the core's, so that no row of the core's depends on them.
- **Typed fields.** Each field of an `#[encoding]` pattern has a type that implements `Field` for the ISA; its `KIND`
  is an `Isa::FieldKind`, which the ISA names, so `sim` names no kind. `Encoding::fields()` gives each field's name,
  bits, and kind. The plan has a column per field. Its levels are the type's test values, from a trait that
  `sim-vectors` implements for each Armv8-M type (`sim_vectors::plan::typed`), so the architecture's crate holds no test
  knowledge. Armv8-M's types are [`sim_arch_armv8m::fields`](../../crates/sim-arch-armv8m/src/fields.rs).
- **Facts.** What a word does that its fields don't say: its memory access, an operand relative to its own address, a
  load of the PC, a write of SP, the exclusive monitor, the implicit state it reads, FPSCR's modes and flags among it,
  the S registers it reads, and whether its privilege matters. An instruction states them with `Translation::facts`, whose type is `Isa::Facts`; `Encoding::facts`
  decodes a word again to give them. The translator reads none. The plan's columns of memory, the monitor, the
  privilege, the state read, and the stack limit come from them (`sim_vectors::plan::facts`). Armv8-M's facts are
  [`sim_arch_armv8m::facts`](../../crates/sim-arch-armv8m/src/facts.rs).
- **Verdict.** `sim_arch_armv8m::__private::verdict` is the decision by which the translator plans a word:
  an instruction, UNDEFINED, or an UNPREDICTABLE case. The standing predicate (`stands_by`) and the UNPREDICTABLE
  edges of a field's values read it; an edge is a value that stands next to one that doesn't, found by bisecting
  between the type's test values.
- **Test design.** The hints hold the operand value lists, the corners, the monitor addresses, the column choices, and
  the fixed words of an FP encoding that no row of its plan shows.
  No hint states what a word reads or accesses: the facts do.

A test checks the facts by experiment (`rules/reads.rs` in `sim-vectors`): it runs the words of each encoding on the
translator and finds that a register or a kind of state changes the result exactly where the `Src` fields and the
facts say the word reads it. The generator itself never runs the translator.

### The files between the steps
`sim-vectors-format` has two parts. The runner and `vectors-protocol` build its `core` part for the target: the
windows (`layout`), a case's regions (`regions`), the patterns' bytes (`Pattern::byte`), the input hash
(`input_hash`), an FP case's state (`Fp`, `FpEnd`), and `Mode`. Behind the feature `alloc`, it holds the three files, the state, the outcome, and
`route`. The generator, the runner, and the ISA tests share one definition of the memory map and the patterns.

A result line carries the hash of its input's filled state, of an FP case with the FP registers; no other hash has
them. `record` runs only the inputs without a line of their
id and hash, so a changed input runs again and an unchanged one keeps its result.

### A run on the board
The oracle refuses a board with `TZEN` 1 or an `RDP` level other than 0, halts the core at reset before the flash
image runs, writes the runner into SRAM2 at 0x2003_0000, and starts it. The runner sets the core clock to 160 MHz,
which needs `FLASH_ACR.LATENCY` 4: the oracle's one write to flash, an option byte, or a FLASH register. At the end
the oracle releases the core.

The host writes a batch into SRAM3: a header and one record per input (`vectors_protocol::Record`). For each record
the runner makes the data and stack windows and the code region the pattern's baseline, writes the instruction at
the PC, sets the monitor with its own load-exclusive, the special registers, and the registers, and closes its own
area and the batch with MPU regions. A 1 KiB gate at the area's start stays open, and the case can only read the code
window. The runner then enters the case by the batch's mechanism:

```text
 Monitor:  DebugMonitor pended ──► its handler returns into the case, MON_STEP set ──► DebugMonitor ──► collect
 Halting:  a BKPT at the PC ──► the debugger writes the instruction, steps it, pends an NMI ──► collect
 Bkpt:     the instruction, no step, halting debug and DebugMonitor off ──► HardFault, or the core sleeps
```

| Run | Mechanism |
|---|---|
| a BKPT | `Bkpt`: it escalates to a HardFault with `HFSR.DEBUGEVT`, as on a device without a debugger |
| a WFI its IT block doesn't skip | `Bkpt`: with no interrupt pending the core sleeps; the host sees `DHCSR.S_SLEEP` and ends it with a halt |
| unmasked, with an open monitor | `Halting`: the exception return into the case would clear the monitor |
| unmasked, an access that may reach the 0x24 bytes under SP, of an FP case the 0x6C | `Halting`, on the careful path: the launch frame lies there |
| unmasked, an MSR or `CPSID` that may set PRIMASK, FAULTMASK, a stack pointer, or a limit | `Halting`: a raised execution priority blocks the `DebugMonitor` step, and an MSR to a stack pointer or a limit may not return from it |
| unmasked, a stack limit other than 0 | `Halting`: the core would stack the `DebugMonitor` frame against it |
| every other unmasked run | `Monitor` |
| every masked run but a BKPT's and an executed WFI's | `Halting` |

`route` tells the encodings by their fixed bits alone, whatever their should-be bits hold, so that a should-be row
takes its instruction's route. On a halting run the debugger also writes the xPSR where ITSTATE isn't 0, and the
case's MSPLIM and PSPLIM before the step; after it, the debugger reads them into the outcome and sets them to 0, so
that the NMI stacks.

The collect, an NMI or the step's `DebugMonitor` exception, reads the registers, compares the data and stack windows
with the baseline, restores them, reads back the MPU and SCB setup, and appends the outcome record. A fault or an
`SVC` of the case goes to the runner's fault handler, which records the exception number, `CFSR`, `HFSR`, the fault
addresses, `DFSR`, and the stacked PC, and returns into the runner. The runner records a case that locks the core up
(the PC 0xEFFF_FFFE after the step) as a lockup, and the oracle resets the core and loads the runner again. A run
that never comes back (a lost run, after the host's timeout) or that the runner can't collect (a redo, for example
SP left the windows) runs again on the careful path; a BKPT's masked run, whose lockup no handler can record, is the
one lockup the host sees alone.

`record` runs each input unmasked, and masked where the unmasked run completed and the case's masks aren't both 0.
`--verify` runs each run twice, an unmasked `DebugMonitor` run once on each mechanism. `vectors-oracle selftest`,
which `record` runs first, steps a case of each kind with its expected line, and a BKPT inside the HardFault handler,
which must lock the core up.

### An FP case on the board
A bit of a batch's mode word says that each record has an FP part, in a table behind the baseline; a batch of
integer cases has none, and its runs use nothing of the FPU. Behind the record of each completed run and each
exception, the runner appends one of the FP registers that changed. Such a batch holds at most 160 cases, whose outcomes
fit the outcome records.

```text
 load:    CPACR on, FPCCR 0 ──► S0 to S31, FPSCR, FPDSCR ──► FPCCR's reset value, the case's CPACR
 enter:   Halting, Bkpt: MSR CONTROL with FPCA │ Monitor: LSPACT and EXC_RETURN.FType say FPCA
 collect: keep EXC_RETURN ──► FPCCR 0 ──► CPACR on ──► FPSCR, S0 to S31 ──► CPACR 0 ──► the runner's Rust code
```

- **The load** is the last step before the entry of the case, and **the capture** the first at the entry of the
  collect or the fault handler, the same on each mechanism; the runner's Rust code uses no FP register, since CPACR is
  0 while it runs, and an FP instruction there would raise NOCP.
- **FPCCR has its reset value in the case,** so a case with FPCA 0 shows a new context. The capture clears FPCCR before
  its first FP instruction, so the lazy save writes nothing into the case's stack, and no context starts that would
  replace FPSCR.
- **The frames** of the launch and the collect have the FP words where FPCA is 1. They stay reserved and unwritten, so
  the comparison leaves out the basic frame's 0x20 bytes alone, which then lie 0x68 bytes under SP. The `DebugMonitor`
  return with LSPACT 1 sets FPCA and loads no FP word.
- **FPCA after the run** is the inverse of `EXC_RETURN.FType`, also behind an exception, so an outcome of one names
  the FP registers too.

### The stack limits
An input's state holds MSPLIM and PSPLIM, and an outcome names a change of them (`msplim=`, `psplim=`), so the
vectors show where the board checks a write of SP against its stack's limit. Every encoding whose words write a stack
pointer has the limit column, rows of the limit's levels with each level of the Stack Pointer Select (SPSEL) bit
([the limit column](../../tests/vectors/README.md#the-limit-column)).
- **Which words** follow from the facts alone (`sim_vectors::plan::limits`): a write of SP (`sp_write`) or an access
  whose base is SP with writeback, as `Facts::with_stack` derives SPSEL, and MSR to the Main Stack Pointer (MSP) or
  PSP by its `SYSm`. No hint names them.
- **The value written** is the plan's: from the row's fields, its values, and its memory, without the translator.
  `plan::limits::tests` runs each row of each form on the translator and compares its SP with the plan's, as an
  experiment compares the reads.
- **On the board**, a case with a limit other than 0 takes the debugger's halting step
  ([a run on the board](#a-run-on-the-board)).
- **In the ISA tests**, the harness sets both limits through the `testing` seam and compares them after the run. The
  board's answers, which form checks against which value, are in
  [registers-and-modes.md](../hardware/cortex-m33/ref/registers-and-modes.md), section 7, and the simulator's check in
  [exceptions](exceptions.md#the-stack-limits).

### The rows of UNPREDICTABLE words
The rows after the plan of an encoding ([the list](../../tests/vectors/README.md#isa-vectors)) test the
simulator's UNPREDICTABLE table, `sim_model_cortex_m::unpredictable`, and its decoder against the board.
- A second plan per encoding asks the opposite predicate, `unpredictable_by`, and its types of values of their own
  keep every value, those the decoder rejects too.
- The plan keeps a row only where the same word with that field at a standing class stands, so that the class is the
  field's own.
- A forbidden base or index of SP or the PC gets a value that keeps the access inside the data window, so that the
  MPU doesn't end the row.
- A should-be row is a standing word with the field flipped, whatever its verdict.
- A store-exclusive at an address its size doesn't divide gets the monitor set there by a byte's load-exclusive,
  which can't fault on alignment.

Where the board differs on a row, the M33's table or the decoder changes, citing the board's results file. For
example, an `STC` or `LDC` with P, U, and W 0 raises UNDEFINSTR on the board before its `NOCP`
check, against the order of DDI0553 (the `nocp` class).

## Guarantees
- Every expected outcome is the board's: `expect` fails with the ids of the inputs without a current result.
- `record` fails with the case's id on an access outside the windows, on two runs that differ under `--verify`, and on
  a run lost on the careful path.
- The oracle writes no flash, option byte, or FLASH register but `FLASH_ACR.LATENCY`, and never flashes the runner.
- The inputs come from the plan alone; no step needs a result to write an input.

## Performance
A `DebugMonitor` run costs about 0.45 ms of chip time and a run on the debugger about 1.6 ms; a full record of the
64 305 inputs of the measurement took 2.3 to 2.7 minutes at 160 MHz (specs/planned/hw-oracle/spikes/runner.md at
`983c36404`). The masked runs on the debugger take most of it.

## Limits
- The plan selects its cases from the decoder it tests: the plan may never reach a word the decoder misjudges. The
  board decides every outcome; the backlog's `A-vectors-fuzz` covers what the plan can't see.
- A load of the PC from an address that isn't a multiple of 4 and LDRD (literal) at a misaligned PC have no rows
  (`A-vectors-unaligned-pc-load`).
- Some hints still state rules of Armv8-M: `msr_value`, `MSR_WRITES`, the MSR and CPS state columns, and the value
  `SSAT` takes without its shift (`A-vectors-hints-to-facts`).
- A VLDM or VSTM that faults in the middle has no input, since `record` fails on a memory fault; the board's answers
  are the spike's (`specs/planned/floating-point/spikes/fp-vectors.md` at `c819a1fab`).
- `undefined-fp` covers the pairs of values of the words' free fields, a register's by four values, not every word.
- The `DebugMonitor` step can't keep an open monitor, the bytes under SP, or a case that sets PRIMASK or FAULTMASK:
  the route gives those to the debugger.

## Invariants not enforced by types
- **`one-cycle-costs`**: the architecture's value the standing predicate asks (`Set::arch` in
  `crates/sim-vectors/src/tables.rs`) has one cycle per cost class, which `Armv8m::new` always accepts: its
  `RefillTooLarge` comes only of a refill over one charge of a block, 2^23 - 1 cycles (`sim::BlockCycles::MAX`). No type
  carries it: `Armv8m::new` takes any cost function and checks the refill at run time, and the verdict, which reads no
  cost, has no constructor without costs. Its exit: a constructor of the verdict's value of the architecture from its
  configuration alone. The tests that check it from outside: every test that builds a plan, among them
  `a_word_stands_where_the_verdict_isnt_unpredictable`, and every `./x vectors inputs`.
- **`standing-modimm-expands`**: the modified immediate of a word the plan takes for the limit column expands
  (`T32ExpandImm`; `ModImm::expand` in `crates/sim-vectors/src/plan/limits.rs`), since the decoder rejects one that
  doesn't as UNPREDICTABLE and no such word stands [DDI0553 rB.z §E2.1.399 p.2078]. No type carries it: the plan
  reads a field's raw bits by kind (`Fields`), not the decoded instruction. Its exit: the plan would panic computing a
  row's value written; a typed read of the decoded modified immediate would carry it. The tests that check it from
  outside: `plan::limits::tests`, which compare each limit row's value written with the translator's.

## Decisions
- The architecture's crate holds no test knowledge: the test values of its field types are `sim-vectors`'s. Why: the
  tests change without the architecture, and the architecture serves the core alone.
- `Encoding::facts` decodes a word again, off the translator's path. Why: the warm compile path pays nothing for
  facts.
- An instruction names an access's width, extension, alignment, and exclusivity once, as a constant its `emit` and
  its facts both read. Why: the facts can't drift from the code they describe.
- The standing predicate is the translator's verdict. Why: one definition of UNPREDICTABLE, the one the simulator
  runs.
- A test checks the reads by experiment, and the generator never runs the translator. Why: the inputs stay a
  function of the decode tables, and the experiment catches a declared read the code doesn't make.
- The FPU's words are classes of their own, beside the core's, whose files they don't change. Why: the core's vectors run
  on a core without an FPU, and the board gives them the same outcomes with CP10 off and on.
- The plan of an FP encoding holds only words that execute, and `undefined-fp` the UNDEFINED ones. Why: a row of an UNDEFINED
  word shows none of its operands.
- An FP operand has 16 values, the most that the arrays take, and `RMode` with FZ, DN, and `AHP` is one column of 16. Why: 256
  rows then show every two operands' values and each with every level of the modes.
- `BarrierOption` is a type of values of its own. Why: every option the decoder accepts gets a row.
- The debugger writes the runner into RAM and never flashes it. Why: the board's flash and option bytes stay as
  they're.
- The runner steps an unmasked run itself with the `DebugMonitor` step where the route allows it. Why: about 0.45 ms
  against 1.6 ms per run, with the same outcome where both apply (specs/planned/hw-oracle/spikes/runner.md at
  `983c36404`).
- The core runs at 160 MHz, `FLASH_ACR.LATENCY` its one FLASH write. Why: the runner's compare of the windows is most
  of a run's chip time.
- The case can only read the code window. Why: the runner compares only the data and stack windows, and a store
  into the code window is a MemManage.
- A BKPT and an executed WFI run without a step. Why: a BKPT gives a firmware's outcome, and a stepped WFI retires, an
  IMPLEMENTATION DEFINED choice that firmware never meets (DDI0553 rB.z §B13.4.2 p.327).
- Each run runs once; `--verify` runs it twice on demand. Why: half the time, and `--verify` checks the routing and
  the determinism at once.
- A result carries its input's hash. Why: `record` runs only what changed, and a changed default changes every hash.
- An input line names only what differs from a default state, as `key=value` fields. Why: a part of the state joins,
  as the stack limits did, without changing every line.
- The input hash is over the filled state, not the line's text. Why: a line written another way keeps its hash, and a
  changed default changes every hash.
- The words of the limit column follow from the facts, and the plan computes the value each writes. Why: the inputs
  stay a function of the decode tables, and a test against the translator checks the computation.
