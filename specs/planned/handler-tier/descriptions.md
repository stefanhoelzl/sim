# Feature 1: the description language

Status: built (the design read's findings, the human's answers, and the diff read's fixes folded in, 2026-11-26). Milestone:
[handler-tier](README.md). The design is R75; the evidence is [spikes/descriptions.md](spikes/descriptions.md)
(`study/rebuild-descriptions` ad6d845f7).

## Goal
The language (`sim::desc` and `sim-macros`), the decode tables, and a test-only reference evaluator; the spike's
sixteen instructions (42 encodings) and the helpers they need, in `sim-isa-armv8m` beside today's decoders and
lowering (feature 5 deletes those); the conformance suite's cases ported to a described
test ISA. Done when the conformance cases and the sixteen instructions' L1 vectors pass on the reference evaluator.

## Public API (agreed with the human word for word)
`sim::desc`, what an ISA author writes against:
- **Value types:** `Word` (32 bits), `Bool`, `Bits<N>` (masked to N bits); `IrType`, which an ISA's own enums
  implement to be IR values (Arm's `SRType`); the markers `Arithmetic`, `Logic`, `RegisterIndex`; `RegisterFile`; `Reg` (a register number 0 to 15, read
  through the ISA's `R[]`), `RegNotPc` (0 to 14, the only register type a state write takes; a decode function
  makes one after excluding 15). Memory ops take `sim::memory::{Width, Align}`.
- **`Ir<C, In, Out>`:** a root of IR in the context `C` (the ISA), with inputs `In` and result `Out`. Roots are
  operations (`Ir<I::Isa, I, ()>`), `step` (`Ir<Isa, (Ir<Isa, (), ()>, Word), ()>`: the operation as an IR argument
  and the instruction's length in bytes), and `reset`.
- **`Isa` trait:** its state and instruction list (`const INSTRUCTIONS: &[&InstructionEntry<Self>]`); `const PC:
  Slot<Word>`, the slot the executor reads after each instruction to find the next one; `fn length(first_halfword:
  u16) -> Width`, whether an instruction is 16 or 32 bits [Armv8-M: DDI0553's encoding rule]; `type Exception`, the
  kinds `raise` takes, and `const UNDEFINED: Self::Exception`; `step` and `reset` as `#[ir]` methods. (The
  unpredictable resolution comes with the core model, feature 3.)
- **`Instruction` trait**, implemented by `#[instruction]`: `type Isa`, `const OPERATION`, `const ENTRY`.
- **`Decoded<I> = Result<I, Decode>`**, `Decode::{Undefined, Unpredictable}`, and the two built-in operations that
  run in their place through `step` (raising `UNDEFINED`, reporting unpredictable), defined once in `sim::desc`.
- Everything only generated code uses (the builder, its handles, the nodes, the table types and sizes) is in
  `#[doc(hidden)] sim::desc::__private`, not public API.

`sim-macros`:
- `#[derive(CoreState)]` on a declaration struct: a `Slot<T>` constant per field, an array as one register file,
  the slot count; it emits `#[expect(dead_code, reason = "a declaration")]`.
- `#[instruction(isa = I)]` on an instruction struct's `impl`: collects `#[ir] fn operation(&self, isa: &I)` and
  every `#[encoding]` function, implements `Instruction`, checks every encoding returns `Self`.
- `#[encoding(parts...)]` on a decode function: binary literals are fixed bits (width from their digits),
  `name: Type[width]` fields, a later `name[width]` joining more bits to its field in pattern order
  (specs/planned/hw-oracle/typed-fields.md); `Type` implements `sim::desc::Field<I, W>` for the ISA `I` and the
  field's width `W`, and gives the field's value and its kind, one of `Isa::FieldKind`; it checks 16 or 32 bits and
  that the parameters are the fields by name, order, and type; it emits the `expect`s for `too_many_arguments` and
  `non_snake_case` (DDI0553's field names), with their reasons.
- `#[ir]` on a function or method: its body becomes IR. Supported, one way each: `let` (tuples, `mut`), assignment,
  `if`/`else` as statement and expression, `for` with literal bounds (unrolled), the operators, calls of `#[ir]`
  functions and of IR arguments (`operation()`), `self` and `isa` fields, `isa.state.x` read and assigned (state ops),
  `load(addr, width, align)` and `store`, `raise(kind)`, `unpredictable()`, literals (`word`, `bits::<N>`), enum
  constants; the generic integer ops beyond the operators (`asr`, `less_signed`, `mul_high_unsigned`,
  `mul_high_signed`, `div_unsigned`, `div_signed`); anything else is
  a compile error at its span. A root becomes an `Ir` constant; a helper a `const fn` adding its ops to its caller's
  builder.

## Crate interface
- **The IR's ops and their meaning:** constants and inputs; value ops with
  widths (`Word` arithmetic wraps; shifts follow the pseudocode: an amount of 32 or more gives 0, or the sign for an
  arithmetic shift); `Select` evaluates both sides; structured `If`/`Else` and non-SSA variables; state reads and
  writes; loads and stores, where a fault ends the instruction with its earlier state writes kept, as today
  (`exec.rs:57-58`); `Raise(kind)`, which ends the run with the ISA's exception kind until exception entry exists;
  `Unpredictable`; the call of an IR argument. The IR knows no instruction address or length: `step` gets the length
  as an input.
- **The pc and ITSTATE:** during an operation, R15 holds the next instruction's address: `step` reads the current
  address from R15, stores it in the slot `this_instr_addr`, and sets R15 to it plus the length before the operation;
  a branch helper (`BranchTo`, `BXWritePC`, `LoadWritePC`, with their rules for bit 0 and EPSR.T) overwrites R15, and
  nothing follows the operation for the pc. `R[15]` reads `this_instr_addr` plus 4; a fault, a raise, or an unpredictable
  report ends the run with R15 set back to the instruction's address (the executor has it: from the record, or from
  R15 before the step). `self.state.r[15] = ..` is
  allowed in `step`, `reset`, and ISA helpers, and a compile error in operations, whose register writes take
  `RegNotPc`. ITSTATE: `_NextInstrITState` and `_ITStateChanged` [DDI0553 rB.z §E2.1.269]: IT's `ITSTATE` write sets
  them, and `step`'s end advances ITSTATE only if unchanged [§E2.1.189], since operations read the current ITSTATE.
- **`step`:** the T bit (InstStateCheck), `ConditionPassed` (outside an IT block first), the operation, the end of
  the instruction. A decode result `Undefined` or `Unpredictable` runs as a built-in operation through `step`, so a
  failed condition makes it a NOP [§E2.1.229 p.2020-2021]; a passed one raises `UNDEFINED` or reports
  unpredictable.
- **Decode tables:** computed in a `const` from `INSTRUCTIONS`, type-erased: an entry holds a pattern and a decode
  wrapper `fn(u32) -> Result<Record, Decode>`; a `Record` is the instruction's entry, its argument words (the
  fields the operation reads, in order of first use), its length. 16-bit: one entry per halfword; 32-bit: a table per first halfword over
  small tables of the second halfword's distinguishing bits; the most specific pattern wins (the spike's `See`
  goes). No sum type of instructions is generated.
- **The reference evaluator** (`sim::conformance`, only through a dev-dependency): runs a `Record` through `step` on
  a state and an `AddressSpace`; it returns a raised kind or "unpredictable" to its caller (the L1 runner maps
  unpredictable to UNDEFINSTR).
- **Compile-time checks** (approved, each with a `// compile-time:` comment): the builder's capacity (2 048 nodes),
  the nesting depth (32), the shrunk root's length, the tables' sizes.

## How it works
- The descriptions follow DDI0553's pseudocode, exported locally (never committed); each cites section and page.
- Helpers exist where DDI0553 defines a shared function with logic beyond one op, as `#[ir]` methods of the ISA,
  pure ones included; decode-side ones are plain `const fn`. A pseudocode decode step that reads state is split:
  `ThumbExpandImm_C` gives `imm32` and a `Carry` field (a value, or "keep APSR.C") the operation picks from.
- The L1 runner (`tests/l1/main.rs`) gets an executor seam and is shared, its RUN and SKIPPED lists and overrides
  kept.

## Deviations from the spike
Attribute macros in place of `instruction!` and `pseudocode!`; `self` and `isa` receivers; `step` and `reset` as IR,
the operation an IR argument; R15 a slot and the pseudocode's next-pc state, in place of `r: [Word; 15]`, `Op::Pc`,
and the name test for IT; `RegNotPc`; typed `Ir` in place of `Operation`; `Result` in place of the four-variant
`Decoded`; the tables type-erased in the ISA crate (R75 point 7), not a crate of their own; `Width` and `Align` from
`sim::memory`; `Tables::linear` only in the tests. Cost, `charge`, and `#[derive(Options)]` come later (feature 3,
feature 2, for the DSP instructions the benchmarks use).

## Tests that decide "done"
- The conformance cases ported to a described test ISA, one run and every-cycle slicing, on the reference evaluator;
  their expected outcomes unchanged except as the port requires (shifts by 32 or more follow the pseudocode; code
  words computed from the program; mode-dependent decoding moved into operations); the four cases that need cost,
  `charge`, or `Sync` come back in feature 3.
- The sixteen instructions' L1 vectors, the set chosen by today's decoder (not the new tables), on the reference
  evaluator: all that pass on today's interpreter pass.
- The tables against a linear match over all patterns (every 16-bit halfword; every first halfword with a sample of
  second halfwords within nextest's time; no ties).
- Compile-fail cases: a Bool for a Word, a wrong slot type, a missing struct field, a 31-bit pattern, parameters that
  differ from the fields, an unsupported construct, a field typo, an unknown name, a write of a `Reg`.
- The macros' translation, each against its expected IR, and every error path as a `proc_macro2` unit test
  (coverage doesn't count trybuild); every root and helper also built at run time in a test (coverage doesn't count
  `const` evaluation, FAILED_APPROACHES.md:253).
- The compile time of the ISA crate, measured and stated in this note; a build script would go to the human.
  Measured: 1.8 to 2.5 s for a build of `sim-isa-armv8m` with the sixteen instructions and their tables, today's
  decoders and lowering included (dev profile, `CARGO_INCREMENTAL=0`, after a `touch`, three runs).

## Added and deleted
Added: `sim::desc`, `sim-macros`, the descriptions, the reference evaluator, the ported cases, the tests. Deleted in
feature 5: `sim::ir`, today's `Isa`, `Executor`, `TranslationCache`, `CoreState<S>`, and `Slot`; the old conformance
reference, `TestIsa`, and cases; `sim-isa-armv8m`'s `decode/`, `instr.rs`, `slots.rs`, and `lower/`
(`reset.rs` and `it.rs` stay, R76); the interpreter. `sim::desc`'s items take the freed names then.
