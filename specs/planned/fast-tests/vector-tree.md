# Feature 12b: the ISA vector generator's rows from a tree of field levels

Status: done (gate passed on 016422a74). Agreed by the human (2026-12-05): the hybrid, after the spike
(worktree-agent-a1e9f4e1a5ed2230a, e7a3e5e85 to bf2c1b4e4) and two design reads. Milestone: [fast-tests](README.md).
After [feature 12a](field-functions.md)'s field functions; feature 11's test restructuring follows; its plan speedups
are dropped.

## Today, and why it costs
The plan enumerates every value of every field (values.rs:320, plan.rs:553-570) and asks the rule for each word:
SMLALBB T1 looks up about 170 000 words (559 M instructions, plain release, feature 11's profile). The reach, the
covering design, the replacement search, and the row searches (triples.rs:181-205, others.rs:99-104, generate.rs
`again`) then search words again.

## The change
1. **The rules choose (the human).** A field function, given the earlier fields' values, marks the values to test as
   chosen (12a's verdicts), through shared helpers: a register field one value per group (low, high, SP, LR, pc, where
   allowed) and "the same as" each earlier register field; a list or an immediate its pattern values and its
   condition's edges (STM T1: for this base, the base alone and a list without it). A chosen value names its class (the
   group, the relation, the pattern, the edge), every class it belongs to (the human: list 0x01 with base R0 is both
   the base alone and the pattern 0x01), and pairs count over classes. There are no levels apart from the rules, and no
   retry: a function sees the exact earlier values. `classify_fields` maps a word to the classes.
2. **The tree, once.** One pass over each field's chosen values, given the values before it, builds every valid
   combination; the decode tables (`found`, SEE lines such as ADD (immediate) T3 with Rn 13) and `foreign` check each
   leaf. `in_it` and `writes_pc` are not filters here: they apply per position of an IT row (cases.rs:89-97). The pass
   gives the pairs a valid word can show, the SP and pc columns, and `left` (plan.rs:312-322): a pair of chosen
   classes no combination shows.
   **Every register number once per field:** the concrete register of a group's class varies over the rows, so that
   each allowed number appears in each register field at least once (a field's bits, and the translator's handling of
   each register); this adds no rows. A number field (the reserved hints' `h`, the human) is one class whose value
   rotates the same way, so every allowed number appears; where a number field has more numbers than rows (Reserved
   hint T2: 250), it gets one row per number (the lead, from the human's "every number appears").
   **Pairs of register numbers** (the human, after the detection run lost P04, MLA with Ra 5 and Rm 11): the concrete
   registers rotate so that every pair of allowed numbers of two register fields meets, where the rows suffice and no
   row is added; where they don't, best effort, and the loss is accepted.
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
generate/tests*.rs counts, and (the human, 2026-12-05) every test of the old levels, level names, row names, or
committed lines, with the tests of deleted mechanisms deleted with them. Docs: tests/vectors/README.md:8-13, :44-46,
:145-152, :172-175; testing.md:90-92; plan.rs's module doc.

## The spike's numbers
Plain debug instructions of `Plan::new` plus `design()`, and coverage CPU per test on one thread: MLA 324 rows (today
349), 191 M to 50 M, 31.3 to 12.8 ms; SMLALBB 366 (407), 742 M to 173 M, 122 to 34.9 ms; LDRD (immediate) 100 (352),
502 M to 74 M; the median of 11 is 0.34 of today. Rejected, in FAILED_APPROACHES: the greedy walk alone and one
depth-first pass.

## Tests that decide "done"
- The tree is complete: on every encoding, every pair a standing word shows under today's enumeration (mapped to the
  chosen classes: a register's value to its group, equal registers to "the same as") is in the tree; a release run
  outside the gate, before the enumeration goes, its log to the diff read. The rows show every pair the tree shows.
- Every generator test under 100 ms of CPU under coverage.
- Detection: the state comparison; the old pairs, mapped as above, counted on the new set; the hand-made mutants (266;
  baseline 246 at 73b5a14a2), the new set losing none the old catches; a tenth of cargo-mutants on the new set only,
  each missed mutant judged on its own (the human, 2026-12-05, as in feature 8's last decision).
- Every allowed register number appears in each register field of each encoding.
- All combinations measured (the human, 2026-12-05): MLA, SMLALBB, and a few DSP encodings generated with every
  combination of their value columns, the hand-made mutants and cargo-mutants of the multiply and DSP translator code
  on both: a mutant only all combinations catch is reported to the human; nothing changes the default by itself.
- `./x vectors check`; `./x gate`.

## Decisions while building (the lead, 2026-12-05)
- `cli::tests_a::gen_gives_the_same_bytes…::b` takes 311 ms of coverage CPU against 155 ms at the base (B's 6272
  combinations, generated four times); accepted here, its cut is feature 11's (one plan per encoding) with feature 6's
  scratch-folder fix. The other two slow tests are at or below the base.
- Register-number pairs (the diff read's finding 2; the human chose one bounded attempt): an orthogonal array within
  each combination of register classes met 60 015 of a bound of 67 568 pairs against greedy's 59 889 (88.8 % against
  88.6 %; MLA, SMLALBB, LDRD unchanged), at a regeneration of 54 encodings and 39 ms more on a parallel test; not kept,
  greedy stays as best effort (the lead, as the human's "if it doesn't clearly help").
