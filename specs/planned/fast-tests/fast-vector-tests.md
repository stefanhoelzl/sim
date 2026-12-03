# Feature 5: the tests of `sim-vectors` under 100 ms of CPU

Status: agreed by the human (2026-12-03), the design read's twelve findings folded in; the spike first. Milestone: [fast-tests](README.md).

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

## After the design read (the human, 2026-12-03)
- **Spike first:** the five shared fixes on the heaviest tests that stay (MLA's plan, the generator tests,
  `generate::ruled` per class at about 135 ms today), measured; the windows' fix saves about 35 to 40 % of a
  generator test (`next_u32` itself stays), not 85 %. The author reports before the rest, with a table in this note:
  each test whose encoding changes, its old and new encoding, and the property kept (a shift field, the monitor,
  triples, four registers, an aligned base, a greedy design); expected values from the rule's pattern or DDI0553,
  never from a run. `the_committed_lines_of_each_kind_of_row_never_change` (0.27 s, ADD (register) T3 as the greedy
  design's pin) is in the table.
- **The design's order:** the dense counts scan in the order `missing.first()` gives today, (c1, l1, c2, l2), with a
  cursor that only moves forward, so `greedy` builds the same rows.
- **No draw changes:** the draw hash runs once at b419d3904 and once at the tip (not a unit test: about 5 s); both
  values go into the report. The regeneration runs at both commits into two empty roots, `--jobs 8`, and the roots are
  compared with `diff -r`. The two committed pins stay.
- **The masks:** built from `rules::fields(pattern)` (a `Bits` per letter) once per rule in the static table, read
  with a `Bits::extract` beside `deposit`; one source per pattern, and table.rs:792's pattern without a rule keeps
  its path.
- **`Plan::case`:** FNV-1a continued from the hash of the prefix `{identity}/` through an incremental `hash` in
  rng.rs, the hashed bytes unchanged.
- **The QEMU tests leave the unit tests** (the human): `qemu_reproduces_the_conformance_cases` and
  `the_default_config_runs_qemu_from_path_with_bounded_waits` start a real QEMU (about 52 ms of CPU a start); the
  conformance cases run in `./x vectors check` and `gen` before their vectors instead, and the adapter's own tests keep
  their fake gdbstub.
- **`rules::reads`:** one space reused through `From<AddressSpace>`, the bytes a run wrote zeroed after it, and the
  three outcomes compared as they are recorded, not as three spaces.
- **Lists by construction:** each per-class list is `test_each!`'s `const` form, with a test that it equals
  `Class::all()`.
- **Dead code:** without LDRD and STRD, `no_dual` and the `UndefInstr` arm of `reason` (generate/ruled.rs:108-157)
  go. The items test reads the instruction column through a field split extracted from format/text.rs:221-223.

## Public API
None: tests and `sim-vectors`' internals.

## Tests that decide "done"
- Every `sim-vectors` test under 100 ms of CPU in the coverage build, measured with feature 6's wrapper; before and
  after lists in the report.
- The draw hash unchanged, and the full regeneration identical.
- Mutation checks: a field mask one bit short (the classification tests); a window written one word late (the
  generator's pinned lines); a pair count of the design off by one (the design's every-pair test).
- `./x gate`.
