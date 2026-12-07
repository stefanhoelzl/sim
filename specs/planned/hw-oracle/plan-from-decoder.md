# Feature 3c: the plan from the decoder

Status: agreed by the human (2026-12-07); rewritten after [3a](typed-fields.md) and [3b](facts.md).
Milestone: [hw-oracle](README.md).

## Goal
The vector generator takes the ISA from `sim-isa-armv8m` alone: the encodings and their typed fields from the decode
tables (`Encoding::fields()`, 3a), what a word does from its facts (`Encoding::facts`, 3b), and the values to test
from the test values of each field type (crates/sim-vectors/src/plan/typed.rs, 3a). The rules' semantic parts go;
what stays is test design, in hints. Done when a comparison run shows every pair and triple today's plan shows still
shown, or each loss explained to the human; every class is recorded on the board with `record --verify` finding no
difference; the ISA tests pass; and `./x gate` passes.

## What changes in the plan
- **Fields and values.** `Plan::new` (crates/sim-vectors/src/plan.rs:156-180) builds its columns from the fields in
  pattern order, each field's levels from its type's test values instead of the rule's letters and kinds
  (rules.rs:182-223). The column names keep the rule letters' names through 3a's map from letter to field, so pairs
  and triples compare one to one.
- **Which words stand.** A word stands where the decode tables give its encoding and `__private::verdict` gives an
  instruction for its place in an IT block (lib.rs:156-181), instead of the rules' `forbids`, `in_it`, and
  `writes_pc` (cases.rs:90-97). The rule's per-field pruning (rules/choose.rs) becomes the filter on whole words.
- **Roles and state.** The base, index, target, monitor, pc load, SP write, offset, alignment, and implicit state come
  from the facts (3b), replacing `Rule.roles`, the rulings, `Rule.state`, and the nine name keys (plan.rs:263-266,
  374, 379, 464, 478, 536; triples.rs:27, 49; case.rs:175, 190, 322-354; others.rs:14).
- **Hints**, keyed by instruction and encoding name, hold the test design no fact or type gives: the operand value
  lists, the chosen edges (WIDTH, MSB, AT_LEAST_ONE and _TWO, BASE_LOWEST), the corners (SMLAD), `fix`, the
  "decrement before" offset of -8, the monitor addresses `MIDDLE` and `ELSEWHERE`, the column choices, MSR's
  SYSm-to-state triples, and MOV (immediate) T1's conditions row.
- **Deleted:** the rule table's patterns, functions, kinds, roles, rulings, state, `foreign` (but where the decoder
  lacks the instruction: TT, BXNS, VLLDM), and the name keys; the tests that compared rules with the decoder and the
  translator (rules/tests.rs, rules/typed.rs, rules/facts.rs, rulings.rs, dual.rs, functions.rs), since the plan reads
  the decoder itself; rules/reads.rs stays as the check of the declared reads.

## How "done" is shown
- **The comparison.** Before the rules go, the author runs today's plan and the new one side by side and lists, per
  encoding, every pair and triple today's shows and the new one doesn't, and every row the new one adds (for example
  the P = W = 0 words the decoder calls UNDEFINED, memory.rs:302-304). The list goes to the human: each loss with its
  reason, each addition as an inputs change.
- **The board.** The new inputs are recorded with `record --all --verify`, and the ISA tests run on them; where the
  simulator differs from the board on a new word, the model changes, as `nocp` did, and a larger change goes to the
  human.
- **BarrierOption** gets its own values or stays a plain immediate (typed-fields.md "Risks"): the human's choice with
  the comparison.

## Public API
None: the inputs' format and ids stay; the inputs' contents change only as the comparison lists.

## Risks
- The plan selects tests from the code it tests; the board decides every outcome, and the backlog's `A-vectors-fuzz`
  covers what the plan can't see.
- The comparison may show losses no field type or fact can restore without a hint carrying ISA semantics; each goes
  to the human.
