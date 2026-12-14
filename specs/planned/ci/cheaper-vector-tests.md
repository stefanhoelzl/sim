# Feature 4: the slow unit tests under a target with margin
Status: design note, parts 1 and 2; part 1 measured ([the report](cheaper-tests-report.md)); part 2 before its second
design read. The human decided (2026-12-10): every crate's slow tests, a second design read before any code, the work
in this milestone, every unit test over the target counted, and the SWD idle test keeps its 70 000 cycles.
Milestone: [ci](README.md), feature 4. No public API: tests only.

The first CI run (run 48425398825, an Intel Xeon 6975P-C, 4 vCPU; its coverage log in the run's `gate-logs`
artifact) aborted five unit tests of `sim-vectors` at the watchdog's 300 ms of CPU under `llvm-cov`. The rule
(`specs/architecture/testing.md:51`) targets 100 ms and keeps 300 ms as the limit; the human keeps the limit, so the
tests get cheaper. The run also shows the runner's noise: `expect::tests::msr_register::the_pairs_and_triples_are_counted`
passed at 0.206 s of wall time, while the same work in `the_triples_no_row_can_show_are_named` aborted past 300 ms of
CPU.

## The tests
Every unit test, in any crate, at 150 ms or more of wall time in run 1's coverage log. Among them:
- aborted: `expect::tests::the_triples_no_row_can_show_are_named` (`crates/sim-vectors/src/expect/tests.rs:182`);
  `inputs::tests::committed::{b, smlalbb_smlalbt_smlaltb_smlaltt, strd_immediate}` (one test per class,
  `crates/sim-vectors/src/inputs/tests.rs:123`, the check at `:103`);
  `plan::tests::stack::strd_immediate_t1::stays_inside_the_stack_window` (the list at
  `crates/sim-vectors/src/plan/tests.rs:2182`, `strd_immediate_t1` at `:2236`, the check at `:2243`, the cost in
  `sp_based_cases_of` at `:2103`, which builds the whole plan through `cases` at `:539`);
- the same work as an aborted one: `expect::tests::msr_register::the_pairs_and_triples_are_counted`
  (`expect/tests.rs:158`, `:165`);
- others near the limit: `plan::tree::tests::combinations::ldrd::registers` 0.297 s,
  `inputs::tests::the_inputs_are_the_same_on_every_run_and_their_ids_unique` 0.276 s,
  `combinations::smlal::registers` 0.273 s, `plan::unpredictable::tests::*` 0.234 s and 0.223 s,
  `sim-isa-armv8m::isa fp_nocp` 0.201 s, `sim-engine::cuts fixed::c1c00_at_block_cap_1` 0.192 s,
  `sim-engine::unit stops::instructions_without_code_stop_at_each_of_their_boundaries` 0.188 s.

## Part 1: the measurement
1. Run 1's list: every test at 150 ms or more of wall time in its coverage log, with its wall time.
2. Each listed test's CPU time on the development machine in the gate's own parallel coverage run
   (`cargo llvm-cov nextest` with the gate's flags), three runs, the median; and the same alone, for the ratio of
   load.
3. The ratio from the development machine to the runner for the same tests (run 1's wall time against step 2's), and
   from it the target: the CPU time on the development machine that stays under 300 ms on the runner with a margin of
   2 for the runner's own noise. This is an estimate resting on one run; feature 3's later runs add samples.
4. A profile of each test over the target (where the time goes: the plan, the inputs' generation, the expectation,
   the file comparison), and per test a proposed change that keeps its verdict, with the bug it guards (its planted
   bug). Known shapes: the triples test can take a smaller class with shown and left triples (CMP (register) T3 has
   them, `specs/planned/fast-tests/fast-vector-tests.md:120` at `983c36404`), its expected counts from that class's committed expected file, never
   from a run; a per-class `committed` test can split into one test per encoding, each comparing that encoding's lines
   (class `b`: T1 240 lines, T2 132, T3 255, T4 68); a one-encoding `stack` test can only get a cheaper plan or case
   path. Work shared per binary is no option: under nextest each test is a process of its own
   (`specs/planned/fast-tests/plan-once.md:9` at `983c36404`), and one process per binary under coverage is a dead end
   (FAILED_APPROACHES.md:226-229).

The measurement and the proposals go into `cheaper-tests-report.md` beside this note; part 2 of this note then names
each test's change, and a second design read reads it before any code.

## Part 2: the changes
The target is 80 ms of CPU per test on the development machine in the gate's parallel coverage run (the report's
"The ratio and the target": run 1's wall time is a median 1.8 times the development machine's CPU, with a margin of 2;
an estimate on one run). It holds for every unit test over 80 ms, not only run 1's list: the report's 40 and the 24
it found at 85 ms to 120 ms outside the list (the human, 2026-12-10).

The changes are the report's items 1 to 15 ("Profiles and proposals"), each with its planted bug:
- the cover (item 1): `Cover::pick` (`crates/sim-vectors/src/plan/cover.rs:488`) keeps each combination's score of
  missing pairs up to date as rows are added, instead of scanning every combination per pick, with the same
  tie-break, so every committed file stays byte-equal; the one-encoding `committed` tests, the stack test, and the
  combinations tests take it (items 1, 3, 7);
- one test per encoding, program, scenario, or case through `test_each!` where a test checks several (items 2, 8, 10,
  11, 13, 14, 15): each keeps its part of the old verdict, and the family together keeps all of it;
- the triples tests on a smaller class with shown and left triples, CMP (register), their expected counts from its
  committed expected file (items 4, 5); the inputs test as item 6;
- less copying in the test harnesses: `fp_nocp`'s two copies of the 4 MiB bus per vector (item 12) and the reads
  test's write-back of 20 KB per word (item 9);
- the SWD idle test keeps 70 000 cycles (the human): its per-count split (item 15), and a cheaper per-clock step of
  the PIO and wire model in the test harness, the clocks seen on the wire unchanged; a change to `fw-host`'s product
  code beyond that is a question to the human.
The 24 tests outside the list: the author measures and profiles them first, and applies the kinds above; a test that
needs another kind of change is a question to the human before its code.

The author first takes a profile with call chains on the host (the report's profiles are flat), and confirms the
cover's share before building item 1.

## Tests that decide done
- Every test of step 1's list under the target of step 3, measured in the gate's parallel coverage run; the numbers in
  the report.
- Each changed test fails for its planted bug.
- `./x gate` passes, and the CI run on `ci` passes without a watchdog abort.

## Risks
- A generator speedup in `sim-vectors` must keep the ISA vectors' committed files byte-equal; the `committed` tests
  guard it.

## After the second design read
The second design read found part 2 not buildable as written (2026-12-10): `Cover` already keeps its scores
incrementally (`crates/sim-vectors/src/plan/cover.rs:46-47`, `:118`, `:555-562`), so the cost of `pick` is its
candidate scan (`:506-523`), `holds` (`:509`), and the `with` term over `table` (`:494`, `:512-514`, `:527-545`);
several tests have no change that reaches 80 ms (items 6, 9, 10, 15); a split `committed` test loses the header, the
blocks' order, and stray lines; the CMP counts have no source but the code under test. The human decided:
- a spike first: call-chain profiles, and prototypes on a throwaway branch, each measured against 80 ms; part 3 of
  this note then names only proven changes, and a third design read reads it;
- `fp_nocp`: the harness copies the memory only for a completed outcome (`tests/isa/main.rs:1074-1077`); an exception
  vector copies nothing and the next starts from a fresh memory; no public API.

## Part 3: the changes, on the runner's list
The baseline on the runner ([the report](cheaper-tests-report.md#the-baseline-on-the-runner)) puts 39 tests over the
target of 150 ms, besides the watchdog's own abort test, which passes 300 ms by design. The spike
([the report's "The spike"](cheaper-tests-report.md#the-spike)) proved changes for some; the human decided the rest
(2026-12-10), and the third design read refined them. Only the runner's list counts: the resume, `flags`, `carry`, and
SWD tests are under 150 ms there and stay as they are. Feature 4 splits:
- **4a**, the test-side changes. Each names its planted bug; a change without a prototype (items 9, 11, 13, the
  combinations) is an estimate until the author's prototype is measured on the runner, which comes first:
  - item 6, `the_inputs_are_the_same_on_every_run_and_their_ids_unique`: one test per encoding (`9788fdfbb`), with
    `encoding_inputs` (`ac22e5b09`, `inputs.rs`), one function for one encoding that `inputs` concatenates, built here
    and reused by 4b; the masks test's split stays out (0.13 s on the runner). Planted bug: rows rotated by a
    `RandomState` hash;
  - items 4, 5, the MSR (register) triples and counts tests and `ldr_immediate`'s counts: they read the committed
    inputs, parsed, instead of building them (`639e2d5a1`); MSR stays the class, the only one with triples left, and
    the counts' source stays the tool (`expect/tests.rs:153-154`). Planted bug: triples left not counted. The MSR
    tests remain over 150 ms (Ir 0.71: about 0.22 s and 0.18 s); their done waits on 4b's generator;
  - item 10, `stops::instructions_without_code_*` and `stops::chained_blocks_*`: `check_from` and `check_altered` run
    the reference and the translator interleaved on the cores they ran last, with no clone (`b254525bb`). Planted
    bug: the reference's core one deadline stale;
  - item 11, `cuts` `fixed::c1c00_at_block_cap_1` and `fixed::e843_2400_at_block_cap_1_r3_0`: one test per case and
    property, `ends_as_one_run` and `stops_as_cap_1` (`tests/cuts/cases.rs:643`). Planted bug: a stop at block cap 1
    that drops a pending flag write, which fails `ends_as_one_run`;
  - item 12, `fp_nocp`, `fp_nocp2`: the ISA harness copies the memory only for a completed outcome; an exception
    vector copies nothing and the next starts from a fresh memory (the human; no public API), the no-copy part of
    `76e1fd6b5` without the move-out of `d39bf4d2d`. Planted bug: NOCP raised as UNDEFINSTR;
  - item 13, `vectors-oracle`'s wild-SP test: one test per scenario (wild SP, stuck run, error header). Planted bug:
    a port error during the stuck run's wait taken as the stuck outcome. For `vectors-oracle` the done check is the
    test thread's CPU, read from `/proc/self/task/<tid>/stat` at the test's end, since the watchdog limits threads and
    the process CPU holds the watchdog's own polling; the lockup test, a single scenario, is in 4a only if its thread
    is over 150 ms;
  - the combinations tests: the test-only `Plan::allowed_words` (`plan/tree.rs`) computed once per distinct input
    where combinations share one (the human); the memo across combinations (`tree.rs:73-82`, `:438-449`) and the
    share left to save are measured first, against the 46 % the 0.28 s test needs. Planted bug: a word allowed for
    the wrong class;
  - item 9, the declared-reads rule (`rules/reads.rs`): a systematic word list in place of the seeded draws (the human,
    2026-12-10, after `specs/architecture/testing.md:232`): per encoding, each value of each of its own value fields,
    a register field cycling R0 to R12 and LR, the other fields at their test values; each word's state fixed from
    `VALUES`, `GES`, and `BASEPRIS`, with no random register or flag. The checks across words (a field read, untested,
    declared and never read) keep their meaning, every field value covered by construction; `WORDS`, `DRAWS`, and
    `rng.rs`, its last user gone, are deleted. Planted bug: a register field's declared read dropped from the facts.
- **4b**, the generator 2 to 4 times cheaper with byte-equal committed files (the human): `Plan::new`,
  `Rows::unpredictable` (its second plan and `forbidden_rows`), `Plan::grow`, `with_standing`, and the cover's loop
  over set bits; then, where one encoding still costs too much, the per-encoding split of the `committed` tests
  (`ac22e5b09`: the structure test per split class, the count check, on 4a's `encoding_inputs`). It takes the 21
  `committed` tests, the stack test, the two `unpredictable` tests, and the MSR tests' rest. A spike on the generator,
  measured on the runner, comes first, and 4b gets a design note of its own.
Done, for each: the test under 150 ms of CPU on the runner (the next section's method), and `./x gate` passes.

## The target, on the runner
The human (2026-12-10): the numbers come from the machine the limit matters on. The target is at most 150 ms of CPU
per unit test on GitHub's `ubuntu-24.04` runner, half the watchdog's 300 ms for the runner's own noise, in the gate's
parallel coverage run, the median of three runs, each test's CPU from `/usr/bin/time` as nextest's target runner (the
report's method). The runs happen in an ssh-runner session (the `ssh-runner` skill, `.github/workflows/ssh-runner-ubuntu.yml`)
on the branch under test, which needs no push. This replaces the 80 ms on the development machine and its estimated
ratio; part 1's list and the spike's profiles stand. First a baseline on the runner at `ci`'s tip, which shows which
tests are over the target there; 4a and 4b then take those.

## After the generator spike
The generator spike ([the report](cheaper-tests-report.md#the-generator-spike)) took 15 of the 24 generator-bound
tests under 150 ms on the runner; 9 stay over (strd 0.28 s, `b` 0.23 s, stack 0.18 s, and six at 0.16 s to 0.19 s).
The human decided (2026-12-10): 4b builds the seven algorithmic changes ([cheaper-generator.md](cheaper-generator.md)),
without the opt-level change to `sim-vectors-format`; a feature 4c redesigns the generator for the 9, from a spike of
its own (an ordered candidate structure across rows, the second plan derived from the first's pass).

## After 4a's build
The human (2026-12-10): the watchdog aborts at 300 ms, and 150 ms stays the aim, but a test up to 200 ms on the
runner (1.5 times headroom) is accepted, and only tests over 200 ms get more work. So:
- the declared-reads rule keeps its seeded draws, deterministic and the same on every run (0.16 s on the runner):
  the systematic list cost the same (Ir 0.98, the cost being the flush and the copies) and lost the witnesses of ten
  encodings (two fields sharing a register, RRX's carry, a nonzero Rn, RdHi), and `rng.rs` has other users;
- the combinations tests' `allowed_words` change does nothing (no combination shares an input; Ir 1.01); their rest
  is generator cost (`Plan::rest`, `stands`) and goes to 4c with the tests over 200 ms after 4b;
- item 11's planted bug is "a stop charges one cycle more", since the fixed cases keep their flags at 0;
- item 13's lockup test stays whole: its test thread takes 0.03 s.
