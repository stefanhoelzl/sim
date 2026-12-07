# Feature 3a: typed fields

Status: agreed by the human (2026-12-06), with its public API; the design read's findings and the human's decisions
on them are folded in, with [the table of every field](typed-fields-table.md).
Milestone: [hw-oracle](README.md). Part of feature 3, [the plan from the decoder](plan-from-decoder.md).

## Goal
Each field of an `#[encoding]` pattern carries a type the ISA defines, the type says the field's role, and a field
may join bits that follow each other in the pattern's order. Done when a unit test in sim-vectors finds, over the 309
encodings, that the decoder's typed fields give every rule's fields, the values of its kind, and its register roles;
`tests/vectors/inputs/` stays byte-identical; the per-benchmark `rust` number of `./x bench` doesn't rise; the
allocation tests pass; and `./x gate` passes.

## Today
- A field is `name[width]`, contiguous, its name unique, and the decode function takes it as `u32`
  (crates/sim-macros/src/pattern.rs:52-66, 115-120, 128-166; for example
  crates/sim-isa-armv8m/src/descriptions/data.rs:69-70).
- The rules join four kinds of bits across positions, all in pattern order (crates/sim-vectors/src/rules.rs:11-13):
  `i:imm3:imm8` (a modified immediate), `imm3:imm2` (a shift amount or an lsb), `N`/`D`/`DN`/`DM` with a 3-bit
  register, and CBZ's `i:imm5`. They keep the branch offsets' `S`, `J1`, `J2`, `imm10`, `imm11`, MOVT's parts, and
  PUSH's and POP's `P` and `M` apart (table.rs:972-1001).

## The design
- **Syntax.** `name: Type[width]` declares a field and its type; a later `name[width]` joins more bits to it, in
  pattern order; the decode function takes one value of `Type`. A value whose parts lie out of pattern order (the
  branch offsets, MOVT's immediate, the PUSH and POP bits, MOV T2's `op:imm5`, UDF T2's `imm4:imm12`) stays split as
  the rules keep it, each part a field, and the decode function builds the value; `sign_extend` stays a free
  function.
- **The ISA owns its types.** `sim::desc` gets the trait `Field<I: Isa, const W: u32>`, W the field's width: a type
  built from the field's bits, with `const KIND: I::FieldKind`, an associated type of `Isa`; `sim` names no kind
  (coding guidelines, "Design quality", Open/Closed). `Encoding<I>` and `InstructionEntry<I>` gain the bound;
  `Encoding::fields()` gives the fields in pattern order, each its name, its bit ranges high to low, and its kind.
- **Armv8-M's types** ([the table](typed-fields-table.md), every field of every encoding): registers by role and
  width, `Src<N>`, `Dst<N>`, `SrcDst<N>`, `Base<N>`, `WbBase<N>`, `Index<N>`, `Target`, `DstPc`, `SrcDstPc`, built on
  `sim::desc::{Reg, RegNotPc}`; `Cond`, `FirstCond`; `Imm<N>`, `ModImm`, `ShiftType`, `ShiftAmount`, `RegShiftType`,
  `Rotate`, `RegList`, `BranchOffset`; own-value fields `SysM`, `ItMask`, `MsrMask`, `BarrierOption`, `Hint`, `Op<N>`,
  `Opaque`; `SBit` and `Flag` for one bit; `ShouldBe<V>`, its value per bit.
- **The decode functions** take the typed values and keep their checks; each helper of
  crates/sim-isa-armv8m/src/descriptions/helpers.rs:10-111 moves onto the type the table names, with its tests
  (descriptions/tests.rs:13-54); `setflags` belongs to `SBit`, not to every `Flag`.
- **The test values** live in sim-vectors: a trait it defines and implements for each Armv8-M field type, so each
  type defines its values and the ISA crate holds no test knowledge (the human, 2026-12-06). In 3a the plan still
  reads the rules; the trait is what the unit test checks and what 3c switches to.

## Public API, agreed word for word
In `#[encoding(...)]`, a field is `name: Type[width]`, and a repeated `name[width]` joins its bits to the earlier
ones in order; `Type` implements `sim::desc::Field<I, WIDTH>` for the ISA and the field's width, whose
`Isa::FieldKind` names the kinds; a decode function's parameter is the field's `Type`. `Encoding::fields()` gives
each field's name, bits, and kind.

## Tests that decide "done"
- The unit test of sim-vectors: for each encoding, each rule letter maps to a decoder field; the field type's test
  values equal the rule kind's levels (crates/sim-vectors/src/plan/values.rs:313-350), an own-value type's values
  being the values the decode tables accept, enumerated; each `ShouldBe<V>` equals the rule's fixed bits there; and
  the register roles equal the rule's `roles`, `reads`, and `pc` (rules.rs:258-273).
- The decode bodies: rules/tests.rs:228-280, the ISA tests, and the sim-isa-armv8m tests stay green.
- The macro: sim-macros' tests and compile-fail tests with their messages for a first part without a type, a later
  part with one, a parameter whose type differs from its field's, a type without `Field<I>`, and an `Imm<N>` whose N
  differs from the width.
- `inputs/` byte-identical; no rise in the per-benchmark `rust` number of `./x bench` (the decode's share,
  bench/numbers.toml); the allocation tests.

## What it changes
The 20 description files of sim-isa-armv8m and their tests, sim-macros and its tests, `sim::desc` with its doc test
and sim/tests/unit/desc.rs, the three compile-fail tests and their `.stderr`, the docs that describe the syntax
(pattern.rs:1-3, crates/sim/src/desc/mod.rs, specs/planned/handler-tier/descriptions.md:39-40), and the new test
values in sim-vectors. sim-engine and the cuts tests use only `name()` and `pattern()`
(crates/sim-engine/tests/cuts/cases.rs:119-131) and stay.

## Risks
- Decode runs on the warm compile path; the typed values must compile to the same work as the `u32`s.
- `BarrierOption` gives the levels of a plain immediate in 3a; giving it its own values would change the DMB, DSB,
  and ISB inputs, a decision of 3c.
