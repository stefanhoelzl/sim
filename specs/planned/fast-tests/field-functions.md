# Feature 12a: the vector rules as field functions

Status: agreed by the human (2026-12-05), split from feature 12 after its second design read. Milestone:
[fast-tests](README.md). Before [feature 12b](vector-tree.md), which builds on it; feature 11 follows both.

## Goal
Done when every rule of crates/sim-vectors/src/rules/table.rs (309 encodings, 216 with `.u`) states when its word is
UNPREDICTABLE as field functions, `.u` is gone, and the regenerated vectors are byte-identical to tests/vectors.

## The change
- **Field functions.** Per encoding, its fields in an order, each a function of the fields chosen before it that
  returns whether a value is allowed (12b adds the levels it may take), written from DDI0553 rB.z with a citation and
  today's helpers (`bad`, `pc`, `sp`, `count`, `listed`, `not_dual`). The order is pattern order but MOV (register)
  T3 and ADD/SUB (SP plus register) T3, whose d needs y and i first (the spike: worktree-agent-a1e9f4e1a5ed2230a,
  plan/tree/fields.rs, 11 encodings).
- **The predicate** is the functions run in order on a word's fields; it takes `.u`'s place in every user: cases.rs:94,
  rules/tests.rs:144 and :706, dual.rs:91, rulings.rs:428, table.rs:844 and :920, generate/tests_rows.rs:44, and the
  plan's enumeration. Where DDI0553 makes a word UNPREDICTABLE that a kind keeps out today (MSR mask '00', p.760; IT
  firstcond 1111, p.644), the function says so; the kind stays, so no word changes. IT's `bfe0` (firstcond 1110,
  mask 0000) is a SEE line (p.644), which the decode tables decide, not the function.
- **`Rule::kinds` and `classify_fields` stay** as they are; 12b decides whether field levels absorb them.
- Nothing else changes: the enumeration, the levels, the design, the rows.

## Public API
None: `sim_vectors::rules` is crate-internal; `sim_vectors::design` (lib.rs:29) is untouched.

## Tests that decide "done"
- **The regeneration** of all vectors into an empty root, `--jobs 8`, compared with tests/vectors by `diff -r` of the
  format A files: identical. A rewrite that admits or drops one word changes the vectors.
- **Every word, once:** before `.u` goes, a release run outside the gate compares the predicate with `.u` on every
  word of every encoding (228.5 M words; NOCP T1 2^26 the largest; LDRD's 2^23 took 7.5 s in the spike); its commit
  and log go to the diff read. Only the cited differences above remain.
- The rule tests of rules/tests.rs keep their expectations; the author may change only how they call the rule (the
  `.u` call sites above), not what they expect. The translator comparison (rules/tests.rs:230-283) passes.
- `./x gate`.
