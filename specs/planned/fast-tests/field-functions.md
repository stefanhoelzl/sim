# Feature 12a: the vector rules as field functions

Status: done (ed95568ac; gate passed on 1b7c6db0a). Agreed by the human (2026-12-05), split from feature 12 after
its second design read; its design read's eight findings folded in, the function's form decided by the human.
Milestone: [fast-tests](README.md). Before [feature 12b](vector-tree.md), which builds on it; feature 11 follows both.

## Goal
Done when every rule of crates/sim-vectors/src/rules/table.rs (309 encodings, about 216 with `.u`: 130 direct, 86
through helpers) states when its word is UNPREDICTABLE as field functions, `.u` is gone, and the regenerated vectors are
byte-identical to tests/vectors.

## The function (the human)
Per encoding, a function per field, in pattern order (`Letters::fields`, rules.rs:46, by first bit). It receives a
`Fields` holding only the fields chosen before it, so `bad`, `pc`, `sp`, `count`, `listed`, and `not_dual` work as
today, and gives a verdict for each value of its field: **forbidden** (UNPREDICTABLE, cited from DDI0553 rB.z),
**chosen** (allowed, and an edge of the rule's own condition that must be tested), or **not chosen** (allowed; the
generator decides). A wide field gives its verdicts as a function of the value plus a list of its chosen values, not a
table. "Chosen" holds only edges of the rule's condition, never taste. 12b reads the same functions: it groups values
into levels outside them, so no rule changes again.
- Where a condition joins a field with a later one, the later field's function holds it: MOV (register) T3, ADD (SP
  plus register) T3, and SUB (SP minus register) T1 (`sp_shift`, `d_sp_or_pc_without_s`): y's function, given d, S,
  and i.
- **The predicate** is the functions run in order on a word's fields: a word is UNPREDICTABLE where one field is
  forbidden. It takes `.u`'s place in `cases::allowed` (cases.rs:94, which the plan reaches at plan.rs:304 and :622),
  rules/tests.rs:144 and :706, dual.rs:91, rulings.rs:428, table.rs:844 and :920, generate/tests_rows.rs:44 and :46.
- **`.relative` (25 rules)** becomes the chosen values of the value column it names, where they come out in today's
  order; where they can't, `.relative` stays for 12b and the author says which.
- Where DDI0553 makes a word UNPREDICTABLE that a kind keeps out today, the function says so and the kind stays: MSR
  mask '00' (p.760, 56 words), IT firstcond 1111 (p.644, 15 words; mask 0000 is the SEE line). IT's `bfe0` (firstcond
  1110, mask 0000): the function leaves it to the decode tables, a difference of one word from today's `.u`
  (table.rs:800); the Mask kind keeps it out of the vectors (values.rs:340).
- `Rule::kinds` and `classify_fields` stay; 12b decides whether levels absorb them.

## Goes
`Rule::u`, `Rule::unpredictable` (rules.rs:346, :383, :399); the whole-word helpers `d_sp_or_pc_without_s`,
`sp_shift`, `store_t`, `load_t`, `puw_load`, `puw_store`, `puw_store_word`, `store_writeback`, `pldw_literal`, and
the `u` parameters of `unprivileged`, `dsp3`, `mla`, `long`, `acquire`, `store_exclusive`, each rewritten as field
functions; `not_dual` stays (rulings use it). Docs: rules.rs:1-11, `Rule::unpredictable`'s doc, table.rs:1-5.

## Tests the author may change (AGENTS rule 3)
Only how a rule is built or called, never an asserted value: rules/tests.rs:144 and :706; dual.rs:91; rulings.rs:428;
table.rs:844, :850 (`the_helpers_build_their_rules`), :920 (`a_rule_takes_each_of_its_parts`); generate/tests_rows.rs:44
and :46, where "d == 12 is UNPREDICTABLE" is added to d's function and the test's expectations stay; and, for
`.relative`'s move (the human, 2026-12-05), plan/tests.rs:1462 and :1485 and rules/tests.rs:737-752; and, so that no
whole-word condition is left anywhere (the human), every other test rule built with `.u`: generate/ruled.rs:33 and
:221, generate/tests_rows.rs:158, :161, :254 and :395, plan/tests.rs:1022, :1043 and :1051.

## Public API
None: `sim_vectors::rules` is crate-internal; `sim_vectors::design` (lib.rs:29) is untouched.

## Tests that decide "done"
- The regeneration of all vectors into an empty root, `--jobs 8`, compared with tests/vectors by `diff -r`: identical.
- Every word, once, a release run outside the gate before `.u` goes, at a named commit, its log to the diff read
  (228.5 M words; NOCP T1 2^26 the largest; it is the only check of words no vector reaches: immediates and lists off
  their levels, SYSm outside its list, words `foreign` drops): the predicate equals `.u` but on the words listed above;
  and each function, given the word with every later field cleared, gives the same verdict.
- The rule tests keep their expectations; the translator comparison (rules/tests.rs:230-283) passes; `./x gate`.

## Decisions while building (the human, 2026-12-05)
- Tests that change only how they build or call a rule are the lead's to allow (AGENTS rule 3 asks the lead, not the
  human); the lead lists them here and tells the human.
- The fields' verdicts and chosen values stay though only tests read them until 12b, under
  `#[cfg_attr(not(test), expect(dead_code, reason))]` (the human, against the dead-code rule): 12b's tree reads them.
