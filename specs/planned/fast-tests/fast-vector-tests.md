# Feature 5: the tests of `sim-vectors` under 100 ms of CPU

Status: built (30975ac59); the generator, CLI, and parallel tests and MLA and SMLAL are feature 8's. Agreed by the human
(2026-12-03), the design read's twelve findings folded in. Milestone: [fast-tests](README.md).

## Goal
Every unit test of `sim-vectors` uses at most 100 ms of CPU in its own process, child processes included (the human),
in the gate's coverage build; a test needs about 55 ms on a quiet host to stay under the load-scaled limit (feature
6). At b419d3904, 51 tests are over at a load of 3 (61 at 901b9e790, load 40). Done when none is but the generator, CLI,
and parallel tests, which are [feature 8](README.md)'s ([listed below](#left-to-feature-8)), no generated vector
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
- **`rules::reads`:** one test per instruction, each run with a memory of its own.
  **`items::tests::every_committed_word_of_format_a_classifies`:** reads only the instruction column through the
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
- **`rules::reads`:** one test per instruction, whose list a test compares with `Class::all()`; no memory is reused
  between runs, since at most 13 ms a test doesn't need it.
- **Lists by construction:** each per-class list is `test_each!`'s `const` form, with a test that it equals
  `Class::all()`.
- **Dead code:** without LDRD and STRD, `no_dual` and the `UndefInstr` arm of `reason` (generate/ruled.rs:108-157)
  go. The items test reads the instruction column through a field split extracted from format/text.rs:221-223.

## The spike (the author, 2026-12-03)
The five shared fixes are built at 03fdf0112. Instructions (callgrind Ir) of one test alone, the dev profile's
`sim-vectors` at opt-level 2, the base f750c33e3 (its `sim-vectors` is b419d3904's) against the fixes:

| Test | Base | Fixes | Of it, the windows |
|---|---|---|---|
| `plan::tests::the_rows_and_their_cases_are_the_same_every_time` (two MLA plans) | 2.09 G | 1.00 G | none |
| `plan::tests::every_pair_is_shown_by_a_row_that_stands_or_named` | 9.01 G | 3.86 G | none |
| `plan::tests::the_committed_lines_of_each_kind_of_row_never_change` | 2.73 G | 1.29 G | none |
| `design::tests::every_pair_of_every_two_columns_is_in_a_row` | 0.124 G | 0.045 G | none |
| `rules::tests::the_rules_find_the_translators_cases_outside_an_it_block` | 1.55 G | 0.73 G | none |
| `generate::tests::primask_is_set_only_where_the_case_completes` | 4.68 G | 2.24 G | 15 % |
| `generate::tests_rows::a_row_dropped_for_another_reason_tries_again` | 19.7 G | 12.6 G | 89 % |
| `generate::ruled::an_unaligned_access_is_ruled_where_its_condition_passes` | 21.0 G | 11.3 G | 59 % |
| `cli::tests_a::gen_gives_the_same_bytes_on_one_and_eight_threads_and_twice` | 8.57 G | 5.00 G | |
| `parallel::tests::several_threads_give_what_one_gives_in_the_classes_order` | 3.94 G | 2.52 G | 58 % |

The coverage build runs 1.2 to 1.3 times the instructions (1.18 G for the MLA test, 16.5 G for the dropped rows, whose
base is 22.5 G). One MLA `Plan::new` is
0.43 G. The windows are 0.23 G per thousand cases (0.35 G before); the tests counted make 1 400 (PRIMASK), 6 300
(parallel), 31 800 (`ruled`, six classes), and 48 100 cases (dropped rows).


The draw hash (a throwaway test, not committed: FNV-1a over the `Debug` text, for every encoding, of the design rows,
the rows left, the triples, the triples left, the other rows, each row's word and `case(row, 0)`, and `again(pair, n)`
of the first 50 pairs) is 1aea142ec514389a at the base and at 03fdf0112. The lead's e13d1bc817fa6353 comes from
another definition, which the author doesn't have.

### Encoding swaps
Each test keeps its rule; the expected values come from the rule's pattern, DDI0553, or a committed file's lines.
MOV-rsr T2, LDR (register) T2, and STREX T1 stay: their plans are small enough. The tests that read only a plan's columns
(`registers_are_single_values_and_each_operand_has_a_value_column`, `a_read_destination_has_a_value_column`,
`the_operations_are_the_columns_that_choose_the_operation`, `the_columns_every_word_shows_come_last`) keep their
encodings: `Plan::columns` stops before the words.

| Test | Old encoding | New encoding | Property kept |
|---|---|---|---|
| the three sweeps, one test per encoding | ADD (register) T3; LDRD (immediate) T1 | CMP (register) T3 and MVN (register) T2; LDRD (literal) T1 | a shift of two operands, and of one with a destination and S; a dual load |
| `every_shift_stands_with_and_without_an_amount`, `the_triples_of_an_operation_are_shown_or_named`, `itstate_takes_only_the_values_an_it_instruction_produces`, `a_rule_without_a_word_names_every_pair`, `a_replacement_changes_one_other_column` (one test per encoding) | ADD (register) T3 | CMP (register) T3 | a shifted register; two operands' triples |
| `a_rule_without_a_word_names_every_pair` | STREX T1 | STREXB T1 | the carry and the monitor |
| `an_aligned_access_has_three_rows_of_offsets` | LDRD (immediate) T1; ADD (register) T3 | LDA T1; CMP (register) T3 | an aligned base by a ruling; no offsets without one |
| `the_later_choices_and_fields_never_change` | ADD (register) T3 | CMP (register) T3 | the committed words of a shift amount, from cmp-register.txt |
| `the_rows_and_their_cases_are_the_same_every_time` | MLA T1 | UDIV T1 | the same rows and cases twice |
| `the_committed_lines_of_each_kind_of_row_never_change` | ADD (register) T3 | CMP (register) T3 | a triple's row; the greedy design's pin is MOV (immediate) T3, which stays |
| `generate::tests`: agreeing oracles, PRIMASK, FAULTMASK, their four pairs, disagreements shrunk; cli: recorded once | class ADD (register) | class CMP (register) | three encodings |
| `a_change_of_one_rule_changes_only_its_encodings_rows` | ADD (register) T3, Rd 12 | MVN (register) T2, Rd 12 | a change of one encoding's rule |
| `the_triples_no_word_shows_are_named` | ADD (register) T3 | CMP (register) T3 | triples and pairs of no word |
| `the_pairs_are_shown_or_left`; cli `gen_prints_the_pairs_shown_and_those_left` | class MLA | class UDIV | pairs left, `again` rows |
| a case outside the windows, a platform fault | class ADR | class CPS | every case dropped |
| a row dropped tries again, SP unaligned | classes UDIV, REV | class CPS | the counts of rows, `again` rows, and attempts; pairs left |
| a row stops at a disagreement | class UDIV (4 cases rejected) | class CLZ (1) | a rejected case tries again; CPS and LDREX reject none |
| cli: the same bytes on 1 and 8 threads, queued under the class's name | class MLA | class CLZ | several classes; a class's records |
| cli: a blocked directory is a host error | class ADD (register) | class ADR | records to write |

`rules::reads` runs one test per instruction, without a reused space (accepted: at most 13 ms each). The rules' tests
against the translator run one test per encoding, at its four places, with a seed of the encoding's name.

Not swapped: SMLAL in the three sweeps (four value columns, which no smaller encoding has), MLA (four registers).

### Left to feature 8
The generator, CLI, and parallel tests over 100 ms in the coverage build, whose cost is the cases they run and their
windows:
- `cli::tests_a`: the same bytes on one and eight threads, the pairs shown and those left, format A written and checked;
- `cli::tests`: either outcome of a ruled vector changes, disagreements recorded once, the vectors counted;
- `parallel::tests`: several threads give what one gives, a thread makes its oracles once, nothing after a failure;
- `generate::ruled`: every test of a pc base, of an unaligned access, and of a multiple access;
- `generate::tests_rows`: the triples counted, the triples no word shows, the pairs shown or left, a row dropped, SP
  unaligned, the vectors' names;
- `generate::tests`: a platform fault, a case outside the windows, every case tried, a load of the pc, agreeing oracles,
  PRIMASK, FAULTMASK, a byte and a load-exclusive, a store-exclusive, disagreements shrunk.

## Public API
None: tests and `sim-vectors`' internals.

## Tests that decide "done"
- Every `sim-vectors` test under 100 ms of CPU in the coverage build, measured with feature 6's wrapper; before and
  after lists in the report.
- The draw hash unchanged, and the full regeneration identical.
- Mutation checks: a field mask one bit short (the classification tests); a window written one word late (the
  generator's pinned lines); a pair count of the design off by one (the design's every-pair test).
- `./x gate`.
