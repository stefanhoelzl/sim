# Feature 12b: the ISA vector generator's rows from a tree of field levels

Status: agreed by the human (2026-12-05): the hybrid, after the spike (worktree-agent-a1e9f4e1a5ed2230a, e7a3e5e85 to
bf2c1b4e4) and two design reads. Milestone: [fast-tests](README.md). After [feature 12a](field-functions.md)'s field
functions; feature 11's test restructuring follows; its plan speedups are dropped.

## Today, and why it costs
The plan enumerates every value of every field (values.rs:320, plan.rs:553-570) and asks the rule for each word:
SMLALBB T1 looks up about 170 000 words (559 M instructions, plain release, feature 11's profile). The reach, the
covering design, the replacement search, and the row searches (triples.rs:181-205, others.rs:99-104, generate.rs
`again`) then search words again.

## The change
1. **Levels**, grouped outside 12a's field functions from their verdicts per value, so no rule changes: a register's
   groups (low, high, SP, LR, pc) and "the same as an earlier field"; lists and immediates keep their pattern levels,
   with relation levels beside them from the functions' chosen values (holds the base, msb at its bound). The register
   comes from the row (as feature 8's markers), different for two fields of a group. `classify_fields` maps a word to these levels.
2. **The tree, once.** One pass over the field levels, every value of a level tried where its verdict differs by value
   (STM T1's base), builds every valid combination: the field functions, then the decode tables (`found`, SEE lines
   such as ADD (immediate) T3 with Rn 13) and `foreign`. `in_it` and `writes_pc` are not filters here: they apply per
   position of an IT row (cases.rs:89-97). The pass gives the pairs a valid word can show, the SP and pc columns, and
   `left`, with today's reasons (plan.rs:312-322): a pair no combination shows.
3. **Rows: the hybrid.** The large columns (the most levels, 8 or more, held by at least two) take their levels from
   `design`'s orthogonal array by row. Each array row takes, from the tree's combinations, one that holds its pinned
   levels and covers the most missing pairs, then the small and masked columns greedily (one candidate; `masks`,
   `without_effect`); an array row no combination holds is dropped; seeded rows then cover every pair still missing.
   The spike searched per row instead (tree.rs `grow`, `pinned_row`); the first step of the build is choosing from the
   combinations, measured against the spike's numbers. `EVERY` (every combination where there are at most 256) and
   `PRESERVED` (at least 32 rows, values.rs:464) stay.
4. **Other rows** choose from the same combinations: a triple's three levels, an IT position where `allowed` holds,
   an unaligned base's offsets, and `again` for a pair whose rows gave no vector.
5. **Row names:** array and seeded rows are numbered in order (`000`, `001`, ...); the `+pair` names of replacements go;
   `again`, triples, unaligned, IT, and undefined words keep theirs (the human). No crate interface changes.

## What goes, what stays
Goes: the enumeration of every word, `Standing`, `standing_with`, the reach, the replacement search; `Levels`
(standing.rs) moves to `masks`. Stays: `design` (sim-engine tests/props, cases.rs:135, rules/tests.rs:13), cases,
values, state, generation, oracles, records. Tests the author may change, with expectations from DDI0553 or the
oracles, never from a run of the generator: plan/tests.rs:126, :304, :321, :345, :375, items/tests.rs:12, the
generate/tests*.rs counts. Docs: tests/vectors/README.md:8-13, :44-46, :145-152, :172-175; testing.md:90-92; plan.rs's
module doc.

## The spike's numbers
Plain debug instructions of `Plan::new` plus `design()`, and coverage CPU per test on one thread: MLA 324 rows (today
349), 191 M to 50 M, 31.3 to 12.8 ms; SMLALBB 366 (407), 742 M to 173 M, 122 to 34.9 ms; LDRD (immediate) 100 (352),
502 M to 74 M; the median of 11 is 0.34 of today. Rejected, in FAILED_APPROACHES: the greedy walk alone and one
depth-first pass.

## Tests that decide "done"
- The tree is complete: on every encoding, every pair a standing word shows under today's enumeration (mapped to the
  new levels: a register's value to its group, equal registers to "the same as") is in the tree; a release run outside
  the gate, before the enumeration goes, its log to the diff read. The rows show every pair the tree shows.
- Every generator test under 100 ms of CPU under coverage.
- Detection, which reverses feature 8's last decision (no comparison with the old set) for a change that drops
  levels: the state comparison; the old pairs, mapped as above, counted on the new set; the hand-made mutants (266;
  baseline 246 at 73b5a14a2) and the same tenth of cargo-mutants on both sets: the new set loses none the old catches.
- `./x vectors check`; `./x gate`.
