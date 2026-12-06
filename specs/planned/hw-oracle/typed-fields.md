# Feature 3a: typed fields

Status: agreed by the human (2026-12-06), with its public API.
Milestone: [hw-oracle](README.md). Part of feature 3, [the plan from the decoder](plan-from-decoder.md).

## Goal
Each field of an `#[encoding]` pattern carries a type the ISA defines, the type says the field's role, and a field
may join bits across the encoding. Done when the decoder's typed fields reproduce every rule's fields and value
classes (a unit test in sim-vectors over the 309 encodings), `tests/vectors/inputs/` stays byte-identical, `./x bench`
reports no rise, the allocation tests pass, and `./x gate` passes.

## Today
- A field is `name[width]`, contiguous, its name unique, and the decode function takes it as `u32`
  (crates/sim-macros/src/pattern.rs:52-66, 115-120, 128-166; for example
  crates/sim-isa-armv8m/src/descriptions/data.rs:69-70).
- The rules join bits across positions and type them by letter and `Kind` (crates/sim-vectors/src/rules.rs:11-13,
  182-223): `i:imm3:imm8` a modified immediate, `D:Rd` and `DN:Rdn` a 4-bit register, a shift type with its amount
  `imm3:imm2`, `P:M:register_list`, `i:imm5`, the branch offsets `S:J1:J2:imm10:imm11`.

## The design
- **Syntax.** `name: Type[width]` declares a field and its type; a later `name[width]` joins more bits to it, in
  order, high to low; the decode function takes one value of `Type`. A should-be field is `ShouldBe<VALUE>[width]`,
  its value per bit (MRS's `(1)(1)(1)(1)`, TBB's `1111 0000`).
- **The ISA owns its types.** `sim::desc` gets one trait, `Field`: a type built from the field's bits, with
  `const KIND: <I as Isa>::FieldKind`, an associated type of `Isa` the ISA defines; `sim` names no kind
  (coding guidelines, "Design quality", Open/Closed). `Encoding` gains `fields()`: name, the bit positions, and the
  kind.
- **Armv8-M's kinds** (sim-isa-armv8m): registers by role, `Src`, `Dst`, `Base`, `Index`, `Target`, each 4-bit or
  low 3-bit; `Cond`, `FirstCond`; `Imm<N>`, `ModImm`, `Shift` (a type with its amount), `ShiftType`, `RegList`,
  `BranchOffset`; own-value fields `SysM`, `ItMask`, `MsrMask`, `BarrierOption`, `Hint`, `Op<N>`, `Opaque` (NOCP's
  coprocessor bits); `Flag` for a 1-bit field; `ShouldBe<V>`. Where a field serves two roles (ADD's `Rdn`), its type
  says both.
- **The decode functions** take the typed values and keep their checks; the helpers on `u32`
  (crates/sim-isa-armv8m/src/descriptions/helpers.rs:10-111) move onto the types.
- **The plan** (sim-vectors) still reads the rules in 3a; a unit test maps each rule letter to the decoder's field and
  checks that its kind gives the rule's value classes. Feature 3c switches the plan to the types.

## Public API, for the human word for word
In `#[encoding(...)]`, a field is `name: Type[width]`, and a repeated `name[width]` joins its bits to the earlier
ones in order; `Type` implements `sim::desc::Field` for the ISA, whose `Isa::FieldKind` names the kinds; a decode
function's parameter is the field's `Type`. `Encoding::fields()` gives each field's name, bits, and kind.

## Tests that decide "done"
- Unit tests: the macro's joined and typed fields (sim-macros tests, the compile-fail tests and their messages); the
  sim doc test; `fields()` of every encoding against its rule (sim-vectors); the types' own tests.
- `inputs/` byte-identical; `./x bench` without a rise over 2 %; the allocation tests.

## What it changes
The 20 description files of sim-isa-armv8m (9.6 k lines), sim-macros, `sim::desc`, the sim doc test and
sim/tests/unit/desc.rs, the three compile-fail tests and their `.stderr`, sim-macros' tests. sim-engine and the cuts
tests use only `name()` and `pattern()` (crates/sim-engine/tests/cuts/cases.rs:119-131) and stay.

## Risks
- Decode runs on the warm compile path; the typed values must compile to the same work as the `u32`s.
- A rule whose letters split differently from any decoder field (for example a joined lsb of UBFX) needs a decoder
  field that joins them too; the unit test shows each.
