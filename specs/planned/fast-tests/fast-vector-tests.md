# Feature 5: the tests of `sim-vectors` under 100 ms of CPU

Status: in planning; the human's decisions of 2026-12-03 below. Milestone: [fast-tests](README.md).

## Goal
Every unit test of `sim-vectors` uses at most 100 ms of CPU in its own process, child processes included (the human),
in the gate's coverage build; a test needs about 55 ms on a quiet host to stay under the load-scaled limit (feature
6). At b419d3904, 51 tests are over at a load of 3 (61 at 901b9e790, load 40). Done when none is, no generated vector
changes, and `./x gate` passes. The analysis (callgrind of seven tests, `Plan::new` per encoding) is in the lead's
target/ (cg.new.*.out, plan-times.tsv).

## Shared costs, cut without changing a draw
1. `Fields::get` (rules.rs:34-47) walks the pattern string for every field read (32 % of a plan test): a bit mask per
   letter, computed once per rule.
2. `Plan::seed` hashes `format!`ed keys per choice (9.8 %): the key hashed once in `Plan::new`.
3. `Standing::levels` (standing.rs:35-43, :57-60) allocates a `Vec` per standing word, and `fixed(pattern)` is parsed
   per `choice`: one buffer, the pattern parsed once.
4. `generate::windows` (generate.rs:566-588) appends about 34 KB of words 4 bytes at a time (48 to 85 % of a generator
   test): the same `next_u32` stream written into a buffer of its size by chunks. `Plan::case`'s `format!` per part
   goes where a part's text is built once.
5. `design::prune` and `greedy` (design.rs:96-145) count in a `BTreeMap`/`BTreeSet` of pairs (54 % of feature 2's
   rules tests): dense arrays by column and level.
- **No draw changes:** a test that hashes, for every encoding, the design rows, the rows left, the triples, the other
  rows, each word, `case(row, 0)`, and 50 replacements, before and after (e13d1bc817fa6353 at b419d3904), kept as a
  unit test; the pins `the_cases_of_the_committed_files_never_change` and `the_committed_lines_of_each_kind_of_row_
  never_change`; and once, `./x vectors gen --class all` into an empty root, `diff -r` with tests/vectors.

## The tests
- **Smaller real encodings where the rule doesn't need the big ones:** plan, generate, cli, and parallel tests use
  LDRD (literal) T1, CMP (register) T3 or MVN (register) T2, MOV-rsr T1, STREXB T1, LDREX, BKPT, CPS, CLZ, and ADR in
  place of ADD (register) T3, MLA, SMLAL, LDRD/STRD (immediate), and the other plans of 50 to 200 ms; four
  registers still need MLA (about 25 ms after the shared fixes). Each test keeps its rule; the analysis names the
  replacement per test.
- **One test per encoding or class** (`test_each!`, from sim-test-support): the three `ENCODINGS` sweeps of
  plan::tests, `generate::ruled` per class, the `rules::reads` quarters per class, the QEMU conformance test per
  conformance group (QEMU's starts count, the human).
- **`generate::ruled` without LDRD and STRD** (the human): the mechanism on the other aligned-access classes;
  `rules::rulings` unit-tests their ruling, and their vectors are replayed.
- **`rules::reads`:** its windows reused between runs through `From<AddressSpace> for AddressSpaceBuilder` (feature
  4). **`items::tests::every_committed_word_of_format_a_classifies`:** reads only the instruction column through the
  parser's own field split. Feature 2's rules tests: `fields()` out of the draw loop, and the faster design.

## Public API
None: tests and `sim-vectors`' internals.

## Tests that decide "done"
- Every `sim-vectors` test under 100 ms of CPU in the coverage build, measured with feature 6's wrapper; before and
  after lists in the report.
- The draw hash unchanged, and the full regeneration identical.
- Mutation checks: a field mask one bit short (the classification tests); a window written one word late (the
  generator's pinned lines); a pair count of the design off by one (the design's every-pair test).
- `./x gate`.
