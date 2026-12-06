# Feature 3: the plan from the decoder

Status: agreed by the human (2026-12-06); after its design read it splits into [3a](typed-fields.md), 3b (the
translator's facts), and 3c, this note, whose design 3a and 3b update before 3c starts.
Milestone: [hw-oracle](README.md).

## Goal
The vector generator takes the ISA from `sim-isa-armv8m`: the encodings and their fields from the decode tables, and
what a word does (UNDEFINED, UNPREDICTABLE, a pc write, an access) from the translator. `rules/table.rs` gives way
to test-selection hints. Done when every class, pair, and triple today's plan shows stays shown (today's counts are
the baseline), every class is recorded on the board with `record --verify` finding no difference, the ISA tests pass,
and `./x gate` passes.

## What the rules hold today
309 rules, one per encoding (crates/sim-vectors/src/rules/table.rs:389-1027, 1 190 lines). They mix two things:
- ISA semantics the decoder or translator also holds: the pattern and its fields, the forbidden (UNPREDICTABLE)
  values, `in_it`, `writes_pc`, `pc_aligned`, the rulings (UNDEFINED, UNALIGNED, BKPT), the monitor kind, the
  operands read, the state read, and `fix` (rules.rs:398-436). Tests keep the two copies apart: rules/tests.rs:74-97,
  228-280 and rules/reads.rs:216-298.
- Test selection: the field kinds that choose the levels (plan/values.rs:313-350), the chosen edges (WIDTH, MSB,
  table.rs:146-150, 270-300), the operand value lists and picks (`values`, `chosen`, `corners`), and the role
  addresses (base, index, target).
The plan also keys on instruction names in nine places (plan.rs:263-266, 374, 379, 464, 478, 536; triples.rs:27, 49;
case.rs:181, 196, 344-356; others.rs:14).

## The design
- **Typed fields.** A field of an `#[encoding]` pattern carries its type, not only its width
  (crates/sim-macros/src/pattern.rs:50-55): a register, a condition, an immediate of N bits, a register list, a shift
  type, a should-be field (today `z`, `z1` to `z4`), or a value of an encoding of its own (MSR's mask, IT's mask). The
  decode functions take the typed values (coding guidelines, "invariants as types"), and the macro emits each
  encoding's fields, name, shift, width, and type, into `Encoding` (crates/sim/src/desc/decode.rs:66-105) as
  `fields()`. The plan takes a field's kind from its type.
- **What a word does, from the translator.** `__private::verdict` (crates/sim-isa-armv8m/src/lib.rs:156-181) gives
  UNDEFINED, UNPREDICTABLE, or an instruction for a word, a pc, and an IT state; a sibling gives the facts the plan
  keys on today by rule or by name: a pc write, an SP write, a memory access (base register, offset, size, load or
  store, exclusive, the alignment it needs), from the translator's `Effects` (translate/effects.rs:79-99).
- **Hints**, a table keyed by instruction and encoding name: the operand value lists, the chosen edges, the corners,
  and the levels a type alone doesn't give; the role addresses follow from the access facts.
- **Deleted:** the rules' semantic parts, the rulings, `foreign` but where the decoder lacks the instruction (TT,
  BXNS, VLLDM, rules.rs:417-420), the name keys, and the tests that compared the two descriptions
  (rules/tests.rs:74-97, 228-280; rules/reads.rs).

## How "done" is shown
Before the rules go, a comparison run lists every pair and triple today's plan shows that the new plan doesn't; the
list must be empty or each entry a pair no word can show any more, with its reason, for the human. Then the new
inputs are recorded on the board and the ISA tests run on them.

## Public API and interfaces
- `Encoding::fields()` and the translator's facts are crate interfaces of `sim` and `sim-isa-armv8m` that only
  `sim-vectors` uses.
- The `#[encoding]` pattern's typed fields: a crate interface of `sim-macros` that the ISA crates use.

## Risks
- The plan now selects tests from the code it tests. The board decides every outcome; a field boundary the decoder
  has wrong can hide a case. No random row enters the vectors: the gate's tests stay fixed (testing.md, Decisions).
  A board fuzzer, random words on the board against the simulator, is the backlog's `A-vectors-fuzz`.
- The facts the translator gives may not cover every role the rules give today (the monitor's address, a pc load's
  alignment); the comparison run shows where.
