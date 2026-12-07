# Feature 3c1: the plan's columns from the fields and the facts

Status: agreed by the human (2026-12-07), from feature 3c's design read.
Milestone: [hw-oracle](README.md). Before [3c2](plan-from-decoder.md); after [3a](typed-fields.md) and [3b](facts.md).

## Goal
The plan builds its columns, levels, roles, and state from 3a's typed fields and their test values, 3b's facts, and
hints that hold only test design. The rules keep only what decides which words stand: `pattern`, `functions`,
`in_it`, `writes_pc`, and `foreign`. Done when `tests/vectors/inputs/` is byte-identical but for differences the
author lists and the human accepts, the new parts have their unit tests, and `./x gate` passes.

## The design
- **Columns from the fields.** `Plan::new` (crates/sim-vectors/src/plan.rs:159-185) builds a column per field of
  `Encoding::fields()`, its levels from the field type's test values. The column keeps its rule letter's name in 3c1,
  found by the bits of `Rule.pattern` as 3a's test finds it (rules/typed.rs:117); 3c2 renames the columns.
- **Test values in production.** The test values per type leave `#[cfg(test)]` (plan.rs:31; plan/typed.rs:53-66),
  each type's levels in its own implementation, not built from `rules::Kind`; the `assert!` there becomes a type or
  a named invariant.
- **Roles and state from the facts**, each key with its fact:
  - base, index, offset, alignment, pc load, SP write, monitor: the access, pc-load, SP-write, and monitor facts;
    the base and index columns key on 3a's `Base<N>`, `WbBase<N>`, and `Index<N>` fields, so an SP-implicit base
    adds no Offset or Crossing column;
  - the state columns: the facts' implicit state, with MRS's Apsr and Ge as the rules give them today;
  - the unprivileged column (plan.rs:276-282): the facts' privilege, narrowed to the words whose effect changes;
  - the carry as an operation (triples.rs:26-28): ADC and SBC by the facts' carry read and the hints, so RRX adds no
    triple;
  - the name keys (plan.rs:384-391, 475, 489, 547-549; triples.rs:27, 49; case.rs:175, 190, 322-354;
    others.rs:14, 85-91) and the letter keys: each from a fact, a field type, or a hint.
- **Hints**, keyed by instruction and encoding name, hold only test design: the operand value lists and `chosen`
  picks (AROUND_*, SIGNED_* and UNSIGNED_*), the corners (SMLAD), `fix`, the "decrement before" offset of -8, the
  monitor addresses `MIDDLE` and `ELSEWHERE`, Rs's AMOUNTS (plan.rs:506), the Carry column's default, the Number
  chooser of `Hint`, the ShiftType and ShiftAmount pairing, the column choices, MSR's SYSm-to-state triples, and MOV
  (immediate) T1's conditions row. The UNPREDICTABLE edges (WIDTH, MSB, AT_LEAST_ONE and _TWO, BASE_LOWEST) stay in
  the rules' functions in 3c1; 3c2 derives them from the decoder.
- **One list of foreign instructions** (TT, BXNS, BLXNS, VLLDM, VLSTM, AUTG and BXAUT on SMMLA's Rd 15), read by the
  rules and by cases.rs:175, instead of two.

## Tests that decide "done"
- `inputs/` byte-identical (`./x vectors inputs --class all`, `git diff --exit-code`), but for differences the
  author lists with their cause, each accepted by the human.
- Unit tests: each fact-to-column key on its encodings; each hint's use; the test values per type.
- The tests 3c1 changes that others wrote, handed over by the lead (AGENTS.md rule 3): plan/tests.rs,
  plan/tree/tests.rs, and items/tests.rs where they read `Rule` roles, rulings, state, or name keys.

## Public API
None.

## Risks
- A plan key with no exact fact shows as an inputs difference; each goes to the human.
