# Feature 4b: the vector generator cheaper, byte-equal
Status: built, after its design read and its diff read. Milestone: [ci](README.md), feature 4b of
[feature 4](cheaper-vector-tests.md). No public API: `sim-vectors` is a crate interface of the vector tools.

The ISA vector generator in `crates/sim-vectors` builds a plan per encoding; 24 unit tests that build one or two such
plans take 0.16 s to 0.55 s of CPU on GitHub's runner, over feature 4's target of 150 ms
([the baseline](cheaper-tests-report.md#the-baseline-on-the-runner)). The generator spike
([the report](cheaper-tests-report.md#the-generator-spike)) found seven changes that remove repeated work, each with
every committed file under `tests/vectors` byte-equal; together with an opt-level change the human rejected
(2026-12-10), they took 15 of the 24 under the target. This feature builds the seven. A redesign of the generator for
the tests still over follows as feature 4c, from a spike of its own (the human, 2026-12-10); the per-encoding split of
the `committed` tests (`ac22e5b09`) goes with 4c, which measures it.

## The changes
Each is the spike's prototype, rebuilt cleanly on `ci`; the commit is on branch `ci-feature-4b-spike`. The design read
checked each byte-equal by construction.
1. `68ba06778`: an "other" row's word is decided from the row's word and levels, without preparing its case. Exact:
   `prepare` sets `case.insn = row.word` (`plan/case.rs:85`), a case exists exactly when a word does (`case.rs:78-79`,
   `plan.rs:356-357`), and standing doesn't read the offset. Replaces the case preparation in `Plan::others`; the
   standing check goes too, since `candidates` takes only words that stand at the place (`plan/tree.rs`).
2. `1f63d5718`: a row past the plan (`field_rows`, `place_rows`, `flipped_row`) tests its combination's word before it
   builds the row. Exact: `build` sets the row's word from the combination's (`plan/tree.rs:613`), the filter and its
   order unchanged. Replaces `chosen_rows` with `chosen_word_rows`.
3. `946be6b93`: whether a combination's word stands at a place is decided once per combination and place. Exact: the
   key (combination, place) covers every input, `standing` is a fixed function (`plan.rs:158`), and the combinations
   are final after `combinations()` in the constructor (`plan.rs:236`). Adds a table beside the five `RefCell` memos,
   sized in `with_standing` after `combinations()`, not resized per call.
4. `2a2d51ddf`: the cover's pick passes over a combination whose missing pairs plus the most its pins can add can't
   beat the best so far. Exact: `with` is at most the sum over columns of the pins' widest times their top, the bound,
   so a skipped combination is one the old loop skips too (`score <= s`); ties keep the first, and the scan's order
   "from `number` on" and its stop at `most` are unchanged (`plan/cover.rs:486-523`).
5. `5239f5a65`: a plan of UNPREDICTABLE words keeps no pairs, since only `Cover::new` (`cover.rs:101-118`) and
   `design`/`can_show` (`plan.rs:301-302`, `:361`) read pairs, and the second plan feeds only `forbidden_rows` and
   `case`/`prepare` (`inputs.rs:44-49`). `with_standing` takes the choice as a parameter (no one-caller wrapper
   `of_standing`), and `Plan::unpredictable` returns a type of its own, `Forbidden`, which wraps the plan and gives only
   its rows and their cases, so no design or cover reads a plan without pairs. The items test
   `the_committed_words_classify` keeps the two kinds of plan in two maps (the human, 2026-12-10).
6. `2cdeb6ec0`: the pick reads each combination's levels from flat arrays built once per cover. Exact: the
   `table.concat()` starts and the prefix sums over `counts` agree, since the field columns come first. Deletes
   `Cover::holds`. Its indices are `usize`, never a `u16` with an overflow swallowed.
7. `cdd502003`: a field's edges with the later fields at their last values are found only where it has some at their
   first. Exact: an intersection with an empty set is empty, and `probe` is a pure memo (`plan/choose.rs:379-393`).
Not taken: `87f0c9f5d` (`sim-vectors-format` at opt-level 2 in test builds; the human). The four variants the spike
measured and reverted go to FAILED_APPROACHES.md in this feature.

## Tests that decide done
- Every committed file under `tests/vectors` byte-equal: the 219 `committed` tests and every other `sim-vectors` test
  pass after each change.
- Per change, a planted bug the author tries, and a test that fails for it: 1, `asks` reads the first candidate's
  word for each row (the row's word taken from the wrong row), which fails `committed::ldr_immediate`; 2, the word
  filter ignored; 3, a cached verdict reused for another place; 4, the bound one too low; 5, `pairs` false in
  `Plan::new`, which fails the `committed` tests; 6, the flat index off by one; 7, the emptiness test inverted. Where
  the planted bug of 4 or 6 survives every test, a unit test compares `pick` with the unpruned scan (bound 0, the
  combinations' sets and columns) over every row of the covers of the stack test's encoding and `and_register`.
- On the runner (the method of [feature 4](cheaper-vector-tests.md#the-target-on-the-runner)): the 24 tests' CPU and
  the two MSR (register) tests' (feature 4a's change on top); a test over 150 ms goes to 4c. The spike's 15 were
  measured with the opt-level change, which gave 0.80 to 0.98 of the instructions, so some of the eight at 0.14 s to
  0.15 s may land over without it.
- `./x gate` passes.

## Risks
- Eight of the 15 sit at 0.14 s to 0.15 s, within the measurement's 10 ms resolution; 4c's redesign gives them their
  margin.
