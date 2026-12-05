# Feature 12: the ISA vector generator's rows from a tree of field levels

Status: agreed by the human (2026-12-05): the hybrid, after the spike (worktree-agent-a1e9f4e1a5ed2230a, e7a3e5e85 to
bf2c1b4e4). Milestone: [fast-tests](README.md). Feature 11's test restructuring follows it; its plan speedups are
dropped.

## Today, and why it costs
A rule (crates/sim-vectors/src/rules/table.rs) says when a word is UNPREDICTABLE as code on a whole word (`.u`), so
the plan enumerates every value of every field (values.rs:320, plan.rs:553-570) and asks the rule each time: SMLALBB
T1 looks up about 170 000 words, 559 M instructions for its plan. Then the reach, the covering design, the replacement
search, and the row searches (triples.rs, others.rs, generate.rs `again`) each search words again.

## The change
1. **Field functions.** Per encoding, its fields in an order, each a function of the fields chosen before it that
   returns the levels it may take, written from DDI0553 (cited) with today's helpers. Order is pattern order but MOV
   (register) T3 and ADD/SUB (SP plus register) T3, whose d needs y and i first. The per-word predicate is the same
   functions run in order on a word's fields; it replaces `.u` and states what kinds now keep out (MSR mask '00',
   IT firstcond 1111).
2. **Levels.** A register field's are its groups (low, high, SP, LR, pc) and "the same as an earlier field"; lists and
   immediates keep their pattern levels, with relation levels beside them (holds the base, msb at its bound). A
   level picks a group; the register comes from the row (as feature 8's markers), different for two fields of a group.
   A level whose verdict differs by value (STM T1's base) is retried over its values.
3. **The tree, once.** One pass over the field levels builds every valid combination: field functions, then the
   decode tables (`found`: SEE lines such as ADD (immediate) T3 with Rn 13), `in_it`, `writes_pc`, `foreign`. It
   gives the pairs that can be shown, the SP and pc columns, and `left` (a pair no combination shows).
4. **Rows: the hybrid.** The large columns (the most levels, 8 or more, held by at least two) take their levels from
   `design`'s orthogonal array by row; each array row chooses, from the tree's combinations, one that holds its pinned
   levels and covers the most missing pairs, then the small and masked columns greedily (one candidate; `masks`,
   `without_effect`); an array row no combination holds is dropped. Then seeded rows cover every pair still missing.
   No row searches words. Encodings with no large columns take only the second step.
5. **Rows of other kinds** (triples, IT, unaligned, `again`) choose from the same combinations.

## What goes, what stays
Goes: the enumeration of every word, `Standing`, the reach, the replacement search, `.u`. Stays: `design` (its users:
sim-engine tests/props, cases.rs:135 `undefined`, rules/tests.rs:13), cases, values, state, generation, oracles,
records, `classify_fields` (in the new levels), and the comparison of the predicate with the translator's verdict on
drawn words (rules/tests.rs:230-283). Format A's row names change where replacements go (README:44): the author
proposes the scheme for the human before building.

## The spike's numbers (plain debug instructions; coverage CPU per test, one thread)
MLA 324 rows (today 349), 191 M to 50 M, 31.3 to 12.8 ms; SMLALBB 366 (407), 742 M to 173 M, 122 to 34.9 ms; LDRD
(immediate) 100 (352), 502 M to 74 M; median of 11: 0.34 of today. Every pair today shows is shown. Rejected: the
greedy walk alone (8 candidates: median 0.89, four slower; 1 candidate: MLA 491 rows) and one depth-first pass (MLA
1441 rows: siblings share their prefix, so a leaf adds one or two pairs).

## Risks
- Every vector changes: a regeneration, the state comparison, the old pairs counted on the new set, and the hand-made
  mutants (266) and the same tenth of cargo-mutants on both sets; the new set loses none the old catches.
- 216 rules rewritten: a mistake in one is a wrong set of vectors; the predicate's comparison with `.u` on every word
  (before `.u` goes) and with the translator catch it.

## Tests that decide "done"
Each field function from DDI0553; the predicate agrees with `.u` on every word of every encoding but the cited
differences; the rows show every pair the tree shows (a brute-force check on small encodings); each generator test
under 100 ms of CPU under coverage; the regenerated set passes the translator and loses no state kind and no mutant;
`./x gate`.
