# Feature 4c: the vector generator's redesign, byte-equal
Status: built, after its design read and its diff read. Milestone: [ci](README.md), feature 4c of
[feature 4](cheaper-vector-tests.md). No public API: `sim-vectors` and `sim-vectors-format` are crate interfaces of the
vector tools.

After [4b](cheaper-generator.md), four tests stay over feature 4's threshold of 200 ms of CPU on the runner:
`committed::strd_immediate` 0.32 s, `combinations::ldrd::registers` 0.26 s, `committed::b` 0.24 s,
`combinations::smlal::registers` 0.23 s ([the report](cheaper-tests-report.md#feature-4b-on-the-runner)). The redesign
spike ([the report](cheaper-tests-report.md#the-redesign-spike)), on 4b's prototypes without the opt-level change, took
every plan-build test under 200 ms and all but three under 150 ms (strd 0.19 s, `b` 0.17 s, `combinations::ldrd`
0.16 s), every committed file under `tests/vectors` byte-equal. This feature builds its changes on `ci`, on 4b as
built. The spike measured `expect::tests::the_triples_no_row_can_show_are_named` at 0.21 s on a branch without 4a;
on `ci`, 4a's committed inputs took it to 0.17 s before 4c, and the runner check below confirms it under 200 ms. The
per-encoding split of the `committed` tests (`ac22e5b09`) is not taken: every `committed` test is under 200 ms
without it (the human's threshold), so it would add a mechanism with no test to bring under.

## The changes
Each is the spike's prototype on branch `ci-feature-4c-spike`, rebuilt cleanly on `ci`. Each states why it is exact,
and what it replaces and deletes; the report's table has the Ir per test.
1. `0b0789acb`: an input's line is written into one string, and `Insn::from_word` (`sim-vectors-format`,
   `format.rs:89`) takes the halfwords without an array's map. Same text, same word.
2. `d6314949b`, `0e87d55ea`: the cover's pick ranks the holders of its pins by their score capped at `most`, then by
   their place in the scan's rotated order, from per-level bit sets; each masked level's missing pairs per combination
   are counted where a pick first pins it, and `take` (`plan/cover.rs:573`), the only writer of `missing`, keeps them.
   Exact: the old scan (`cover.rs:502-550`) keeps the first strictly best and stops at the first score at or above
   `most`, so its pick is the first, in rotated order, of the highest score capped at `most`: the ranking's first.
   Deletes 4b's bound and its arrays (`widest`, `sets`, `levels`, `flat_sets`, `flat_levels`; `cover.rs:50-57`,
   `:128-135`, `:516-547`, `:679-703`) and the `with` term. The counts are `usize`, never a `u16` with an overflow
   swallowed.
3. `45feb5bf4`: the plan's memos (probes, edges, choices, fixes, facts) are a `std` `HashMap` with a fixed
   `BuildHasher`, in place of the `BTreeMap`s inside the `RefCell`s (`plan.rs:224-235`): reuse before a table of our
   own. Only lookups read them, so no iteration order is seen. Product keys stay `u64`.
4. `819e308b9`: the plan of UNPREDICTABLE words shares the first plan's entry per word: whether the tables find the
   encoding, the verdict at each of the three places, and the probe, kept apart per standing. Exact: `stands`,
   `unpredictable_at`, and `executes` read the same verdict of the same word. On `ci`: `Plan::unpredictable`
   (`plan.rs:248`) returns `Forbidden` (4b); it becomes `Forbidden::of(&plan)`, built from the first plan, its callers
   (`inputs.rs:45`; the tests `items/tests.rs:163`, `roles.rs:105`) moved to it, and `with_standing`'s function
   parameter and the test-only `Standing::Other` go where no caller is left; `Plan::at()` goes with its last caller.
   4b's per-combination `standings` (`plan.rs:233-235`, `tree.rs:615`) stays the one memo of a combination's
   standing at a place; the per-word entry is the memo of a word's answers, which the combinations' rest on. New
   evidence against FAILED_APPROACHES.md's verdicts in a map (1.05 to 1.11): an entry per word of one encoding, not a
   map per thread, at Ir 0.92 to 0.96.
5. `bcfc923d0`: `allowed_words`, the test-only oracle of `Part::Registers` (`plan/tree/tests.rs:54-61`), keeps its
   memo in its own test map, numbers the later classes once per combination, and gives each word once; ground: a
   combination's word stands (`tree.rs:174`), and its one reader builds sets (`tree/tests.rs:56-60`). A test change,
   named for the diff read (AGENTS.md rule 3). Product keys stay `u64`; no second hash mix.
6. `ea4372580`: a register field's choices come from bit sets of the free and the held registers, group by group, the
   n-th free register in order: the same order as the list it replaces. A register field has at most 4 bits; a value
   of 16 or more fails with its encoding's name, never read as absent.
7. `e59ffb2c7`: a row's and a combination's pairs are walked over the set bits by a closure, only the effect's column
   where there is one: the same loop order as `pairs_of_sets`. Every caller moves to it (`Plan::shows`, `plan.rs:378`;
   `tree/tests.rs:458`), and the boxed iterator `pairs_of_sets` (`plan.rs:700`) and the duplicate walkers
   (`each_bit`, `each_set_bit` beside `tree::bits`) are deleted.
8. `6fc1a9c92`: a row past the plan walks the combinations from its start, testing its pins as bits of the holders.
   Same order, same test.
9. `5fa21e0ed`, `cc4856359`: whether a word needs an aligned pc is asked once per word; `fixes` keeps its scratch; a
   field's sorted test values are found once.
10. `d0f9be692`: `Insn::from_word` marked `#[inline]`, so it compiles in its caller's crate, in place of a copy as
    `Plan::insn`; `Group::of` by a match, which restates `Group::registers` (`plan/choose.rs:35-41`); `Bits::deposit`
    of adjacent bits by a shift.
11. `2b2205e2c`: `meet_more` keeps each row's two registers and their groups per field pair, updated where a row
    changes.
The `cases` predicates the changes replace (`stands`, `unpredictable_at`, `case_at`, `executes`) are all deleted. The
tests that asked them (`plan/unpredictable/tests.rs:8`, `:310-314`, `plan/tests.rs:1858`) ask `cases::verdict_at`
with `stands_by` or `unpredictable_by` instead, test changes named for the diff read; every doc link to the deleted
predicates is updated, including links only `cargo doc --document-private-items` resolves.

## Tests that decide done
- Every committed file under `tests/vectors` byte-equal: the 219 `committed` tests and every other `sim-vectors` test
  pass after each change.
- A unit test of the cover: the ranked pick against the plain scan over every row of the covers of UBFX T1 and
  `and_register`. STRD (immediate) T1, the stack test's encoding, was dropped from it: its cover is too long for a unit
  test on the slowest CI runner, even split in four (the human, 2026-12-10); the `committed` tests pick its rows.
- A unit test of `Group::of`: each register 0 to 15 is among its own group's registers.
- Per change, a planted bug the author tries and a test that fails for it: 2, ties by score alone (not place), no cap
  at `most`, and `take` skipping a count; 3, a lookup that returns another key's entry; 4, the verdict of the wrong
  place, and one probe shared by both standings; 6, the free registers in reverse; 7, the effect's column skipped
  where there is one; 10, `Group::of` of one register wrong; for 1, 5, 8, 9, and 11 one the author names against the
  same rule.
- On the runner (the method of [feature 4](cheaper-vector-tests.md#the-target-on-the-runner)): every unit test under
  200 ms of CPU, the watchdog's own abort test aside; the numbers into the report.
- `./x gate` passes.

## Risks
- The runner's CPU falls less than the Ir (the report's "What the measurements say"); the author profiles cycles too
  (`./x perf`), not the Ir alone.
- `std`'s `HashMap` in place of the spike's open table may cost some of change 3's gain (0.86 to 0.95); the runner
  check decides, and an open table of our own comes back only with its measured need.
