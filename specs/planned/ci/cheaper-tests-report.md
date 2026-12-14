# The slow unit tests, measured

Status: part 1 of [feature 4](cheaper-vector-tests.md), on `ci` at `767afe3e4`. It lists the unit tests at 150 ms or
more in run 1's coverage log, measures them on the development machine, sets the target, and proposes per test over
the target one change that keeps its verdict, with its planted bug. Part 2 of the note names each change.

## Method
- Run 1: the runner's coverage logs (`coverage.log`, `coverage-hardware-fw.log`), nextest's wall time per test.
- The development machine: an AMD Ryzen 7 7840U, 16 threads. The gate's coverage command, `cargo llvm-cov nextest`
  with the gate's packages and flags (`tools/gate/gate.py:135`) and `SIM_WATCHDOG_MARKS`, through `./x cargo`, three
  times per workspace. Every run passed every test.
- CPU per test: no hook of the watchdog exposes its reading, so nextest's target runner was `/usr/bin/time` around
  each test process (user plus system CPU, 10 ms resolution). That is the process's CPU: the test thread, the
  watchdog's thread, and the start. A trivial test reads 0.00 s, and `perf` (`./x perf record -e cycles:u`) puts
  95 % to 97 % of a `sim-vectors` test's samples on its test thread, so for those tests the process CPU is the
  watchdog's measure. For the `vectors-oracle` tests, which wait seconds of wall time, the watchdog's thread takes
  up to 89 % of the samples; their test-thread CPU is the process's user CPU times the test thread's share.
- Alone: each listed test three times, one after another, by the instrumented binary, with `/usr/bin/time`.
- Load: other sessions loaded the machine during every run, above 4 throughout. The load average on 16 threads was
  16 to 31 in sim's run 1, 21 to 28 in run 2, 16 to 23 in run 3, 10 to 14 in the `hardware/fw` runs, and 10 to 16
  in the runs alone. So "alone" means alone of the test's own run, not a quiet machine.
- Profiles: `./x perf record -e cycles:u` per test, flat (the container's perf unwinds no call chain, and callgrind
  meets the watchdog at 300 ms of CPU), grouped by module: the plan (`sim_vectors::plan`), the file format and
  rendering (`sim_vectors_format`), the simulator (`sim`, `sim-engine`, `sim-isa-armv8m`), and libc with the
  counting allocator (`sim_test_support`).

## The list, run 1 and the development machine
Run 1: wall time on the runner, in s. Dev: medians of three parallel coverage runs, wall time and CPU in s; alone:
the median of three runs alone, CPU in s. "over": over the [target](#the-ratio-and-the-target).

| Binary and test | Run 1 | Dev wall | Dev CPU | Alone CPU | |
|---|---|---|---|---|---|
| `sim-test-support` `watchdog::tests::a_test_past_300_ms_of_cpu_aborts_its_binary_with_its_full_name` | 0.583 | 0.588 | 0.38 | 0.40 | by design |
| `sim-vectors` `inputs::tests::committed::b` | 0.458 (aborted) | 0.252 | 0.22 | 0.20 | over |
| `sim-vectors` `plan::tests::stack::strd_immediate_t1::stays_inside_the_stack_window` | 0.416 (aborted) | 0.187 | 0.15 | 0.14 | over |
| `sim-vectors` `expect::tests::the_triples_no_row_can_show_are_named` | 0.410 (aborted) | 0.223 | 0.21 | 0.23 | over |
| `sim-vectors` `inputs::tests::committed::smlalbb_smlalbt_smlaltb_smlaltt` | 0.405 (aborted) | 0.188 | 0.16 | 0.16 | over |
| `sim-vectors` `inputs::tests::committed::strd_immediate` | 0.393 (aborted) | 0.299 | 0.29 | 0.32 | over |
| `sim-vectors` `inputs::tests::committed::smlabb_smlabt_smlatb_smlatt` | 0.305 | 0.182 | 0.15 | 0.13 | over |
| `sim-vectors` `plan::tree::tests::combinations::ldrd::registers` | 0.297 | 0.182 | 0.16 | 0.15 | over |
| `sim-vectors` `inputs::tests::committed::and_register` | 0.289 | 0.190 | 0.15 | 0.15 | over |
| `sim-vectors` `inputs::tests::the_inputs_are_the_same_on_every_run_and_their_ids_unique` | 0.276 | 0.171 | 0.16 | 0.19 | over |
| `sim-vectors` `plan::tree::tests::combinations::smlal::registers` | 0.273 | 0.156 | 0.13 | 0.14 | over |
| `sim-vectors` `inputs::tests::committed::adc_register` | 0.269 | 0.218 | 0.15 | 0.17 | over |
| `sim-vectors` `inputs::tests::committed::sbc_register` | 0.266 | 0.177 | 0.15 | 0.13 | over |
| `sim-vectors` `inputs::tests::committed::ldrd_immediate` | 0.265 | 0.192 | 0.16 | 0.18 | over |
| `sim-vectors` `inputs::tests::committed::rsb_register` | 0.260 | 0.165 | 0.14 | 0.12 | over |
| `sim-vectors` `inputs::tests::committed::bic_register` | 0.248 | 0.188 | 0.16 | 0.16 | over |
| `sim-vectors` `inputs::tests::committed::add_register` | 0.242 | 0.193 | 0.15 | 0.17 | over |
| `sim-vectors` `inputs::tests::committed::smmls_smmlsr` | 0.236 | 0.119 | 0.09 | 0.08 | over |
| `sim-vectors` `plan::unpredictable::tests::no_standing_or_foreign_word_is_among_the_unpredictable_rows` | 0.234 | 0.193 | 0.17 | 0.16 | over |
| `sim-vectors` `inputs::tests::committed::orr_register` | 0.233 | 0.151 | 0.13 | 0.14 | over |
| `sim-vectors` `plan::unpredictable::tests::the_cases_only_an_it_block_shows_have_their_rows` | 0.223 | 0.141 | 0.12 | 0.15 | over |
| `sim-vectors` `inputs::tests::committed::sub_register` | 0.222 | 0.181 | 0.13 | 0.15 | over |
| `sim-vectors` `inputs::tests::committed::eor_register` | 0.220 | 0.176 | 0.14 | 0.15 | over |
| `sim-vectors` `inputs::tests::committed::orn_register` | 0.214 | 0.147 | 0.11 | 0.14 | over |
| `sim-vectors` `expect::tests::msr_register::the_pairs_and_triples_are_counted` | 0.206 | 0.251 | 0.21 | 0.19 | over |
| `sim-vectors` `inputs::tests::committed::smlald_smlaldx` | 0.204 | 0.172 | 0.10 | 0.11 | over |
| `sim-isa-armv8m::isa` `fp_nocp` | 0.201 | 0.192 | 0.13 | 0.08 | over |
| `sim-vectors` `inputs::tests::committed::smlsld_smlsldx` | 0.198 | 0.130 | 0.10 | 0.10 | over |
| `sim-engine::cuts` `fixed::c1c00_at_block_cap_1` | 0.192 | 0.180 | 0.13 | 0.10 | over |
| `sim-isa-armv8m::isa` `fp_nocp2` | 0.192 | 0.187 | 0.13 | 0.08 | over |
| `sim-vectors` `inputs::tests::committed::pkhbt_pkhtb` | 0.192 | 0.106 | 0.08 | 0.07 |  |
| `sim-engine::cuts` `fixed::e843_2400_at_block_cap_1_r3_0` | 0.188 | 0.145 | 0.11 | 0.12 | over |
| `sim-engine::unit` `stops::instructions_without_code_stop_at_each_of_their_boundaries` | 0.188 | 0.219 | 0.19 | 0.21 | over |
| `sim-vectors` `inputs::tests::an_inputs_masks_and_pattern_are_its_cases` | 0.188 | 0.149 | 0.09 | 0.07 | over |
| `sim-vectors` `inputs::tests::committed::smmla_smmlar` | 0.181 | 0.104 | 0.07 | 0.09 |  |
| `sim-vectors` `inputs::tests::committed::smlawb_smlawt` | 0.174 | 0.128 | 0.08 | 0.09 |  |
| `sim-vectors` `plan::tests::an_access_at_a_pages_end_begins_there_with_its_immediate` | 0.171 | 0.116 | 0.09 | 0.08 | over |
| `sim-vectors` `inputs::tests::committed::msr_register` | 0.170 | 0.129 | 0.10 | 0.13 | over |
| `sim-vectors` `reads::reserved_hint_t2::the_declared_reads_are_the_translators` | 0.170 | 0.181 | 0.16 | 0.20 | over |
| `sim-engine::unit` `stops::chained_blocks_stop_at_each_of_their_boundaries` | 0.169 | 0.180 | 0.14 | 0.14 | over |
| `sim-vectors` `expect::tests::ldr_immediate::the_pairs_and_triples_are_counted` | 0.167 | 0.159 | 0.10 | 0.08 | over |
| `sim-vectors` `inputs::tests::committed::smlad_smladx` | 0.164 | 0.116 | 0.08 | 0.08 |  |
| `sim-vectors` `inputs::tests::committed::smlsd_smlsdx` | 0.161 | 0.128 | 0.08 | 0.08 |  |
| `sim-vectors` `plan::unpredictable::tests::the_ids_stay_unique_with_the_rows_past_the_plan` | 0.161 | 0.099 | 0.07 | 0.09 |  |
| `sim-vectors` `plan::tree::tests::combinations::smlal::pairs` | 0.153 | 0.092 | 0.06 | 0.05 |  |

The `hardware/fw` tests, with the process CPU and the test thread's estimate (the user CPU times its share of the
samples). The six `vectors-oracle` tests at 0.08 s of process CPU or less are under the target without it.

| Binary and test | Run 1 | Dev wall | Dev CPU, process | Test thread | |
|---|---|---|---|---|---|
| `vectors-oracle` `tests::a_port_error_around_a_wild_sp_a_stuck_run_or_an_error_fails_the_record` | 5.465 | 5.496 | 0.64 | 0.16 | over |
| `vectors-oracle` `tests::a_port_error_around_a_lockup_fails_the_record` | 4.371 | 3.895 | 0.38 | 0.05 | |
| `vectors-oracle` `tests::a_halting_run_lost_twice_fails_with_its_id` | 2.022 | 2.035 | 0.17 | 0.01 | |
| `vectors-oracle` `tests::a_board_that_answers_wrong_fails_with_what_it_answered` | 1.562 | 1.577 | 0.12 | 0.01 | |
| `vectors-oracle` `tests::a_port_error_in_the_selftests_bkpt_fails_it` | 1.492 | 1.539 | 0.20 | 0.11 | over |
| `fw-host` `swd::wire::tests::an_idle_packet_clocks_its_cycles_with_swdio_low_in_one_word_each_way` | 0.154 | 0.123 | 0.11 | 0.10 | over |

The load ratio, parallel CPU against alone CPU, has a median of 1.0 (0.77 to 1.63): with the machine loaded either
way and a process per test, the parallel run costs a test no CPU of its own.

## The ratio and the target
- The ratio: run 1's wall time against the development machine's parallel CPU, over the 39 tests of `sim` that
  passed in run 1, has a median of 1.8 (0.82 to 2.62). The runner's wall time bounds its CPU from above, so the ratio
  errs high. The spread is the runner's noise: `msr_register::the_pairs_and_triples_are_counted` gives 0.98 while
  the same work in `the_triples_no_row_can_show_are_named` aborted past 300 ms.
- The target: 300 ms / (2 x 1.8) = 83 ms, taken as **80 ms of CPU in the development machine's parallel coverage
  run**. It is an estimate from one run; feature 3's later runs add samples. At the widest ratio seen, 2.62, 80 ms is
  210 ms on the runner. The five aborted tests read 0.15 s to 0.29 s here, so their runner ratio was at least 1.0 to
  2.0, inside that range.
- Over the target: 37 of `sim`'s 44 listed tests (the watchdog's own test exceeds by design) and 3 of the 12 of
  `hardware/fw`: 40 tests.
- Not on the list but over the target here: 24 tests at 85 ms to 120 ms in runs 2 and 3, under 150 ms in run 1:
  16 of `sim-engine::unit` `stops::a_resume_with_any_flags_is_exact::*`, `stops::flags::{strex,stlex}::*`,
  `stops::a_spent_budget_at_an_exit_to_an_unmapped_target_is_spent_before_the_fault::*`, `sim-engine::cuts`
  `carry::*`, and `sim-isa-armv8m::isa` `undefined::second::t32`, `msr_register::second::t1`. The note's list leaves
  them out; part 2 decides.
- A build change alone falls short: `sim-vectors-format` at opt-level 2, `sim` and `sim-test-support` at 1 (as
  `Cargo.toml:141-151` does for three crates), set by `--config` in two parallel runs, took 0 % to 22 % (median
  about 10 %) off the listed tests, none of the 37 over the target under it but `smmls_smmlsr`, `smlsld_smlsldx`,
  `ldr_immediate::the_pairs_and_triples_are_counted`, and `an_inputs_masks_and_pattern_are_its_cases`.

## Profiles and proposals
Each item: the tests, their profile, the change, the planted bug the changed test fails for, and an estimate.

1. **The per-class `committed` tests**, one encoding: `strd_immediate` (0.29 s), `smlalbb_*`, `smlabb_*`,
   `ldrd_immediate`, `rsb_register`, `orn_register`, `smmls_smmlsr`, `smlald_smlaldx`, `smlsld_smlsldx`,
   `msr_register`. Profile: the plan 45 % to 69 % (`Cover::picks`'s closure 16 % and `Cover::row` 9 % in
   `strd_immediate`, `plan::tree`, `plan::choose`), the rendering 9 % (`Insn::from_word`), the simulator's tables
   8 %, libc and the counting allocator 10 %. The file comparison doesn't show. Change: a cheaper greedy cover,
   each combination's score of missing pairs kept up to date as rows are added instead of the scan of every
   combination in `Cover::pick` (`plan/cover.rs:488`); the committed files stay byte-equal. Planted bug: `pick`
   takes the later of two combinations at a tie (`score <= s` to `score < s`); the test fails at the first line that
   differs. Estimate: `strd_immediate` needs the plan at a third of its cost; a profile with call chains, on the
   host, measures the cover's share first.
2. **The per-class `committed` tests**, several encodings: `b` (T1 240 lines, T2 132, T3 255, T4 68), and
   `and_register`, `adc_register`, `sbc_register`, `bic_register`, `orr_register`, `sub_register`, `eor_register`
   (T1 280 to 305, T2 667 to 669), `add_register` (T1 280, T2 316, T3 667). Profile: as item 1. Change: one test per
   encoding, comparing that encoding's lines; `inputs` builds each encoding's plan on its own (`inputs.rs:62`).
   Planted bug: one row of T4 of `b` changed; `committed::b::t4` fails. Estimate: `b` T3 about 0.08 s; the 667-line
   encodings stay over, at the cost of `rsb_register` (0.14 s), so they need item 1 too.
3. `plan::tests::stack::strd_immediate_t1::stays_inside_the_stack_window` (0.15 s). Profile: the plan 82 %
   (`Cover::picks` 28 %, `Cover::row` 13 %). Change: item 1's cover, which this test's cost is. Planted bug:
   `Plan::added` ignores the U bit, so a subtracting offset adds; a case leaves the stack window.
4. `expect::tests::the_triples_no_row_can_show_are_named` (0.21 s). Profile: the plan 31 %, the format 16 %, the
   simulator 22 %; `inputs` and `expect` each build every plan of MSR (register). Change: the class CMP (register),
   whose T3 has triples shown and left (`specs/planned/fast-tests/fast-vector-tests.md:120` at `983c36404`), its inputs read from the committed
   `tests/vectors/inputs/cmp-register.txt`, which `committed::cmp_register` guards. Planted bug: a triple no row can
   show counted as shown; `e.triples.left` is 0 and the test fails. Estimate: one plan build of `cmp-register`, about
   0.05 s.
5. `expect::tests::msr_register::the_pairs_and_triples_are_counted` (0.21 s) and
   `expect::tests::ldr_immediate::the_pairs_and_triples_are_counted` (0.10 s). Profile: as item 4. Change: the
   inputs read from the committed file, not generated, which halves the plan builds; `msr_register` also becomes a
   `cmp_register` case, its counts from the committed files (`./x vectors expect`), never from a run. Planted bug: a
   pair counted twice, `shown` one higher. Estimate: about 0.05 s each.
6. `inputs::tests::the_inputs_are_the_same_on_every_run_and_their_ids_unique` (0.16 s) and
   `inputs::tests::an_inputs_masks_and_pattern_are_its_cases` (0.09 s), each over CMP (register) and LDR
   (immediate). Profile: the plan 58 % to 62 %. Change: one test per class. Planted bug: the plan's rows taken in a
   `HashSet`'s order, so a second run differs; for the masks, every CMP row's masks `(0, 0)`. Estimate: 0.08 s and
   0.05 s for the larger halves.
7. `plan::tree::tests::combinations::ldrd::registers` (0.16 s) and `smlal::registers` (0.13 s). Profile: the plan
   56 % to 61 % (`plan::choose` 21 % to 28 %), the `registers` check 11 % to 15 %. Change: item 1's cover; each test
   is one encoding and one part already. Planted bug: a register field's rotation skips one register, so `registers`
   names a missing value.
8. `plan::unpredictable::tests::no_standing_or_foreign_word_is_among_the_unpredictable_rows` (0.17 s, five
   encodings), `the_cases_only_an_it_block_shows_have_their_rows` (0.12 s, six encodings), and
   `plan::tests::an_access_at_a_pages_end_begins_there_with_its_immediate` (0.09 s, 15 encodings). Profile: the plan
   37 % to 58 %, the format 6 % to 12 %. Change: one test per encoding (`test_each!`). Planted bug: an
   `unpredictable-` row of LDRD (immediate) T1 whose word stands; the `left` count of ADD (register) T2's PC write
   one higher; STRD's subtracting offset taken as an add (12 for `0xFFFF_FFF4`).
9. `reads::reserved_hint_t2::the_declared_reads_are_the_translators` (0.16 s). Profile: libc and the allocator 35 %
   (`memmove` 19 %), the simulator 33 %. Each word's run writes the 20 KB of the data and stack windows back
   (`rules/reads.rs`). Change: write back only the bytes the last run changed. Planted bug: a field the translator
   doesn't read declared as read; "declared, never read".
10. `sim-engine::unit` `stops::instructions_without_code_stop_at_each_of_their_boundaries` (0.19 s) and
    `stops::chained_blocks_stop_at_each_of_their_boundaries` (0.14 s). Profile: libc 54 % to 59 % (`memmove` 24 %,
    `memcmp` 9 %): `check_from` (`tests/unit/stops.rs:207`) runs from a copy of the start core per deadline and
    compares each end. Change: one test per program, three each. Planted bug: a stop at the code-free IT
    boundary one instruction late. Estimate: the 50-NOP program has 2 550 deadlines against 190 and 190, so its
    test stays about 0.14 s; its copy of the core is the next cost.
11. `sim-engine::cuts` `fixed::c1c00_at_block_cap_1` (0.13 s) and `fixed::e843_2400_at_block_cap_1_r3_0` (0.11 s),
    at opt-level 1 already. Profile: the simulator 58 % to 61 %, the format 6 % to 10 %. `cases::check` checks two
    properties, each on its own translator (`tests/cuts/cases.rs:643`). Change: one test per case and property,
    `ends_as_one_run` and `stops_as_cap_1`. Planted bug: a stop at block cap 1 that drops a pending flag write.
    Estimate: about half each.
12. `sim-isa-armv8m::isa` `fp_nocp` and `fp_nocp2` (0.13 s each, 300 vectors). Profile: `memmove` 68 % to 76 %:
    each vector copies the AN505 bus, 4 MiB of RAM, for its run (`tests/isa/main.rs:1076`) and again for the
    memory after (`:1466`). Change: move the bus out of the finished core, and copy it for the memory after only on
    a completed outcome. Planted bug: an FP instruction without its NOCP fault; the vector's outcome differs.
    Estimate: under 0.04 s.
13. `vectors-oracle` `tests::a_port_error_around_a_wild_sp_a_stuck_run_or_an_error_fails_the_record` (0.16 s on
    its thread). Profile: the watchdog's thread 62 % of the samples over 5.5 s of wall time; the test thread runs
    three scenarios, each failing at each port access. Change: one test per scenario (wild SP, stuck run, error
    header). Planted bug: a port error during the stuck run's wait taken as the stuck outcome.
14. `vectors-oracle` `tests::a_port_error_in_the_selftests_bkpt_fails_it` (0.11 s on its thread). Profile: the
    format 48 % (`Memory::byte`, the files' parsing per run). Change: two tests, the port error at the first and at
    the second half of the accesses. Planted bug: a port error at the BKPT's halt check ignored.
15. `fw-host` `swd::wire::tests::an_idle_packet_clocks_its_cycles_with_swdio_low_in_one_word_each_way` (0.10 s).
    Profile: the PIO and wire model 71 %, a step per clock. Change: one test per count. Planted bug: the idle count
    cut to 16 bits; the 70 000 test fails. Estimate: the 70 000 test keeps nearly all the cost, about the target;
    a smaller count above 65 535 is a question for the human.

## The spike
The spike of [part 2's second design read](cheaper-vector-tests.md#after-the-second-design-read), on the throwaway
branch `ci-feature-4-spike` from `ci` at `f6fb5c3fc`. Every prototype is a commit of its own; none is for merging.

### Method
- Call chains: callgrind (the host's valgrind 3.22, the one `./x bench` runs) on test binaries built like the gate's
  (`-C instrument-coverage`, the gate's opt-levels) in a scratch target directory, with the watchdog's limits raised in
  an uncommitted local edit for that build only. `./x perf record --call-graph dwarf` and `--call-graph fp` are
  refused in the container (`perf_event_paranoid` 2), and the host's perf has no build for its kernel. A share below
  is of the test thread's instructions (Ir), inclusive. Callgrind's `calloc` writes every byte, so it overstates a
  fresh bus: the ISA harness's numbers are CPU only.
- CPU: the report's method, three parallel coverage runs after the prototypes, the median. The load average was 14 to
  45 (the report's: 10 to 31), and tests no prototype touched read about 20 % higher than in the report
  (`stack::strd_immediate_t1` 0.15 s to 0.18 s): a number under 80 ms here is under it on the report's machine too,
  one just over it is not proven either way. "Before" is the report's dev CPU, else one run at `f6fb5c3fc` the same day.
- Ir ratio: the test thread's instructions after against before, which no load moves.

### The profiles
| Test | Where the instructions go |
|---|---|
| `committed::strd_immediate` | `Rows::unpredictable` 48 % (a second plan, `Plan::unpredictable`, 17 %; `forbidden_rows` 30 %), `Rows::of` 33 % (`Cover::rows` 31 %, of it `pick`'s `with` term 13 %), `Plan::new` 14 %, `Insn::from_word` 7 %, `to_text` 4 % |
| `committed::and_register`, `b` | `Rows::unpredictable` 37 % to 38 %, `Cover::rows` 15 %, `Plan::others` 15 % to 18 %, `Plan::new` 9 % to 20 %, `to_text` 8 % to 16 % |
| `stack::strd_immediate_t1` | `Cover::rows` 65 % (`with` 27 %, the scan 15 %, `holds` 4 %), `Plan::new` 29 % |
| `combinations::{ldrd,smlal}::registers` | the check's test-only `Plan::allowed_words` 54 % to 65 %, `Cover::rows` 8 % to 27 %, `Plan::new` 10 % to 14 % |
| items 4, 5 (MSR (register)) | `expect` 45 %, `inputs` 40 %: two plan builds of MSR T1 |
| item 6 | `Cover::rows` 42 %, `Plan::new` 17 %, `Rows::unpredictable` 16 %, two runs of each class |
| item 9 | `memcpy` 53 %: `Context::empty_table` on the flush of each run 35 %, the 20 KB write-back and copy the rest |
| item 10, the stop tests of the 24 | `Core::clone` 46 % to 49 % (`Code::new` 22 %, the bus 24 %) |
| `cuts` `carry::*` | `differing_field` 83 %: both states' pretty `Debug` forms on every comparison |
| ISA `fp_nocp`, `second::*` | the bus clone 47 % to 54 % (twice per completed vector), the vectors' parsing 11 % to 20 % |
| item 15 | the wire's per-clock step at opt-level 0: `observe`, `swclk` 3 times a clock, `rx.extend(drain(..))` 12 % |

### The changes, measured
CPU in s, before and after; "Ir": after against before.

| Test | Prototype | Before | After | Ir | Planted bug, fails |
|---|---|---|---|---|---|
| `committed::*`, one encoding | `baf799af8`, `cdc7aa20c` `plan/cover.rs` | 0.29 (strd) | 0.35, aborted in 2 runs of 3 | 0.95 | `with` of one level per column: 5 `committed` tests |
| `committed::b`, `and_register`, `add_register` | `ac22e5b09` `inputs.rs`, `inputs/tests.rs` | 0.22, 0.15, 0.15 | `b_t3` 0.23, `and_register_t2` 0.17, `add_register_t3` 0.15, the rest 0.01 to 0.02 | 0.81 (`b_t3`) | a B T4 row changed: `b_t4`; a stray line in `b.txt`: `b::is_its_header_and_one_block_per_encoding` |
| `stack::strd_immediate_t1` | the cover | 0.15 | 0.19 | 0.89 | as the cover |
| `combinations::{ldrd,smlal}::registers` | the cover | 0.16, 0.13 | 0.20, 0.17 | 0.98, 0.99 | as the cover |
| item 6, same on every run | `9788fdfbb` `inputs/tests.rs`: a test per encoding | 0.16 | 7 tests, 0.01 to 0.07 | 0.31 (`cmp_register_t3`) | rows rotated by a `RandomState` hash: all 7 |
| item 6, masks | `9788fdfbb`: a test per class | 0.09 | 0.05, 0.05 | 0.50 | not run |
| items 4, 5 | `639e2d5a1` `expect/tests.rs`: the committed inputs, parsed | 0.21, 0.21, 0.10 | 0.17, 0.17, 0.07 (`ldr_immediate`) | 0.71 | triples left not counted: both MSR tests |
| item 9 | `7bacaaf83` `rules/reads.rs`: write-back where changed, an explicit flush, each memory copied once | 0.16 | 0.19 | 0.83 | each run's memory taken as the first's: 29 `reads` tests |
| item 10, `instructions_without_code` | `b254525bb` `tests/unit/stops.rs`: `check_from` and `check_altered` run the reference and the translator interleaved, each on the core it ran last, no clone | 0.19 | 0.08 | 0.40 | the reference one deadline stale: 123 `stops` tests |
| item 10, `chained_blocks` | the same | 0.14 | 0.09 | 0.37 | the same |
| `a_resume_with_any_flags_is_exact::*` (16) | the same | 0.09 to 0.11 | 0.09 to 0.11, 15 over | 0.52 | the same |
| `flags::{strex,stlex}::ram_exclusive` | the same | 0.11 | 0.10, 0.11 | 0.66 | the same |
| `a_spent_budget_*::{b_w,bx}` | the same | 0.10 | 0.07 | 0.35 | the same |
| `cuts` `carry::*` (3 over) | `f41dce889` `tests/cuts/cases.rs`: `differing_field` returns at once for equal states | 0.08 to 0.10 | 0.03 | 0.17 | the restored carry inverted (`flags.rs:352`): 17 `carry` tests |
| item 12, `fp_nocp`, `fp_nocp2` | `76e1fd6b5`, `d39bf4d2d` `tests/isa/main.rs`: no copy after an exception, the completed bus moved out of the dropped core | 0.13 | 0.07 | - | NOCP raised as UNDEFINSTR: both; the last vector's regions kept over a fresh memory: the reverse-order test |
| ISA `undefined::second::t32`, `msr_register::second::t1` | the same | 0.11 | 0.12 (alone 0.07 to 0.12 by load) | - | the run's bus swapped for a fresh one: 2 tests |
| item 15 | `a294b3960` `swd/wire.rs` (test-only): SWCLK read once a clock, RX drained only when it holds a word | 0.11 | 0.11 | 0.82 | RX drained only past one word: 2 tests; the idle count cut to 16 bits: the 70 000 test |

Proven under 80 ms: 11 tests, all of item 6 (9 tests where there were 2), `ldr_immediate`'s counts, `fp_nocp`,
`fp_nocp2`, the 50-NOP test at 0.08, and of the 24 the two spent-budget tests and the three carry tests. The split
committed tests under it are the encodings that were cheap already.

### What the read assumed and the spike found
- The cover's candidate never fires: every pick of these plans pins a masked column, so skipping `table` and `with`
  left the Ir unchanged (1.00). A loop over the set bits in place of the `bits` iterator takes 5 % (strd) to 11 %
  (stack) off. The cover is 15 % to 31 % of a `committed` test: no cover change gets one under 80 ms.
- The per-encoding split isolates the cost, it doesn't cut it: of `b` 0.22 s, T3 alone is 0.23 s; of `and_register`,
  T2 alone is 0.17 s; the 667-line encodings are 0.15 s to 0.17 s alone.
- CMP (register) has no triple left: `./x vectors expect` in a scratch root gives `triples 400 of 400 (0 left)`; of
  every class only MSR (register) has triples left (`398 of 784`). The triples tests stay on MSR; the counts' source
  is the tool, as `expect/tests.rs:153-154` says.
- Item 9's flush is a third of its cost, and no test needs it: without the explicit flush all 932 `reads` tests pass,
  in half the time.
- The stop tests' clones are gone (Ir 0.37 to 0.52), but the CPU of the 16 resume tests didn't follow: the rest is a
  `memcpy` inside `Engine::run` (30 % of the Ir) and the translators' setup.

### Questions for the human
1. The plan build: a `committed` test of one large encoding (strd 0.25 alone, `b` T3, the 667-line T2 and T3 at
   0.10 to 0.17 alone), the stack test, the two `unpredictable` tests, and the MSR `expect` tests cost one or two plan
   builds of one encoding, `Plan::new`, the design, and the second plan of `Rows::unpredictable`. Under 80 ms takes a
   generator 2 to 4 times cheaper with byte-equal files (`Plan::grow`, `with_standing`, `forbidden_rows`), or a home
   for these checks outside the unit tests' limits (a test class run in release, as `bench` is). Which?
2. The combinations tests: the check's own `allowed_words` (test-only) is 54 % to 65 %; a cheaper one, per distinct
   classes of the combinations, is a test-side change not yet built. Build it?
3. Item 9: keep a fresh translation per run (then a cheaper flush in `sim-engine`, product code, or one test per
   word with "declared, never read" a test of its own), or drop the flush, which no test needs?
4. The resume tests (16) and two `flags` tests: one test per program of `RESUMED` (9) is the next split, not yet
   built; or a cheaper copy inside `Engine::run`, product code. Which?
5. Item 15: the step at opt-level 0 is the floor; an opt-level for `fw-host` in the test build (as `sim-vectors` has)
   is a build change. Allowed?
6. The ISA `second::*` tests: with no copy, they read 0.07 to 0.12 by load; the next step is one test per half of a
   class's vectors, a change to `run_files!`. Allowed?
7. The load: three runs at a load of 14 to 45 put unchanged tests 20 % over the report's numbers; the target's
   margin of 2 holds for the runner's noise, not for this machine's. Should part 3's numbers come from a quiet
   machine?

## The baseline on the runner
The [target](cheaper-vector-tests.md#the-target-on-the-runner)'s baseline at `608f75692`, in an ssh-runner session.

- The runner: GitHub's `ubuntu-24.04`, `nproc` 4, an Intel Xeon 6975P-C. The load average (`uptime`) was 0.3 at the
  start of run 1 and 4.0 to 5.1 at the end of each workspace's run: the runs' own tests.
- The command: the gate's coverage command per workspace (`tools/gate/gate.py:135`), its packages, flags,
  `CARGO_TARGET_DIR`, and `SIM_WATCHDOG_MARKS`, through `./x cargo`, the root workspace and then `hardware/fw`.
  `./x cargo` puts only `cargo-llvm-cov` on PATH; `./x cargo nextest --version` installed nextest beside it first.
- CPU per test: the [method](#method), `/usr/bin/time` as nextest's target runner, user plus system CPU of the process,
  10 ms resolution. Three runs, one after another on one runner; the median, min, and max per test.
- The watchdog's limits: raised in a scratch copy of the tree only. There `watch` in
  `crates/sim-test-support/src/watchdog.rs` took 3600 s of CPU and of wall time where `SIM_WATCHDOG_MARKS` is set,
  `LIMITS` otherwise; the watchdog's abort test removes that variable from its child and kept its 300 ms. Every run
  passed every test: 7539 in the root workspace, 568 in `hardware/fw`.
- `vectors-oracle`: the process CPU is the test thread's and the watchdog thread's, the
  [list](#the-list-run-1-and-the-development-machine)'s case. The two over the target wait 5.4 s and 3.9 s of wall
  time; on the development machine their test threads took 0.16 s of 0.64 s and 0.05 s of 0.38 s. The runner gives
  no split: their marks below are of the process CPU.

Every test over 100 ms of CPU on the runner, CPU in s. "over": a median over 150 ms.

| Binary and test | Median | Min | Max | |
|---|---|---|---|---|
| `sim-vectors` `inputs::tests::committed::strd_immediate` | 0.55 | 0.53 | 0.55 | over |
| `sim-vectors` `inputs::tests::committed::b` | 0.37 | 0.37 | 0.39 | over |
| `sim-vectors` `plan::tests::stack::strd_immediate_t1::stays_inside_the_stack_window` | 0.34 | 0.34 | 0.35 | over |
| `sim-test-support` `watchdog::tests::a_test_past_300_ms_of_cpu_aborts_its_binary_with_its_full_name` | 0.33 | 0.33 | 0.33 | over |
| `sim-vectors` `inputs::tests::committed::smlalbb_smlalbt_smlaltb_smlaltt` | 0.32 | 0.31 | 0.32 | over |
| `sim-vectors` `expect::tests::the_triples_no_row_can_show_are_named` | 0.31 | 0.30 | 0.32 | over |
| `vectors-oracle` `tests::a_port_error_around_a_wild_sp_a_stuck_run_or_an_error_fails_the_record` | 0.30 | 0.29 | 0.34 | over |
| `sim-vectors` `inputs::tests::committed::smlabb_smlabt_smlatb_smlatt` | 0.28 | 0.28 | 0.29 | over |
| `sim-vectors` `plan::tree::tests::combinations::ldrd::registers` | 0.28 | 0.28 | 0.28 | over |
| `sim-vectors` `inputs::tests::committed::ldrd_immediate` | 0.27 | 0.27 | 0.28 | over |
| `sim-vectors` `plan::tree::tests::combinations::smlal::registers` | 0.27 | 0.25 | 0.29 | over |
| `sim-vectors` `expect::tests::msr_register::the_pairs_and_triples_are_counted` | 0.26 | 0.25 | 0.32 | over |
| `sim-vectors` `inputs::tests::the_inputs_are_the_same_on_every_run_and_their_ids_unique` | 0.26 | 0.25 | 0.26 | over |
| `sim-vectors` `inputs::tests::committed::sbc_register` | 0.24 | 0.24 | 0.26 | over |
| `sim-vectors` `inputs::tests::committed::and_register` | 0.24 | 0.24 | 0.24 | over |
| `sim-vectors` `inputs::tests::committed::adc_register` | 0.24 | 0.24 | 0.24 | over |
| `sim-vectors` `plan::unpredictable::tests::no_standing_or_foreign_word_is_among_the_unpredictable_rows` | 0.24 | 0.23 | 0.26 | over |
| `sim-vectors` `inputs::tests::committed::rsb_register` | 0.23 | 0.22 | 0.24 | over |
| `sim-vectors` `inputs::tests::committed::eor_register` | 0.23 | 0.21 | 0.23 | over |
| `sim-vectors` `inputs::tests::committed::sub_register` | 0.22 | 0.22 | 0.23 | over |
| `sim-vectors` `inputs::tests::committed::bic_register` | 0.22 | 0.21 | 0.26 | over |
| `sim-vectors` `inputs::tests::committed::add_register` | 0.22 | 0.21 | 0.24 | over |
| `sim-vectors` `inputs::tests::committed::orr_register` | 0.21 | 0.20 | 0.22 | over |
| `sim-vectors` `inputs::tests::committed::orn_register` | 0.20 | 0.20 | 0.21 | over |
| `sim-vectors` `plan::unpredictable::tests::the_cases_only_an_it_block_shows_have_their_rows` | 0.18 | 0.18 | 0.21 | over |
| `sim-isa-armv8m` `isa` `fp_nocp` | 0.18 | 0.12 | 0.18 | over |
| `vectors-oracle` `tests::a_port_error_around_a_lockup_fails_the_record` | 0.18 | 0.18 | 0.24 | over |
| `sim-vectors` `inputs::tests::committed::smlsld_smlsldx` | 0.18 | 0.17 | 0.18 | over |
| `sim-vectors` `inputs::tests::committed::smlald_smlaldx` | 0.18 | 0.17 | 0.18 | over |
| `sim-engine` `unit` `stops::instructions_without_code_stop_at_each_of_their_boundaries` | 0.18 | 0.17 | 0.18 | over |
| `sim-engine` `cuts` `fixed::c1c00_at_block_cap_1` | 0.17 | 0.17 | 0.18 | over |
| `sim-engine` `cuts` `fixed::e843_2400_at_block_cap_1_r3_0` | 0.17 | 0.17 | 0.17 | over |
| `sim-vectors` `inputs::tests::committed::pkhbt_pkhtb` | 0.17 | 0.15 | 0.17 | over |
| `sim-isa-armv8m` `isa` `fp_nocp2` | 0.17 | 0.12 | 0.18 | over |
| `sim-vectors` `inputs::tests::committed::smmls_smmlsr` | 0.16 | 0.16 | 0.17 | over |
| `sim-vectors` `reads::reserved_hint_t2::the_declared_reads_are_the_translators` | 0.16 | 0.16 | 0.16 | over |
| `sim-engine` `unit` `stops::chained_blocks_stop_at_each_of_their_boundaries` | 0.16 | 0.15 | 0.16 | over |
| `sim-vectors` `inputs::tests::committed::smmla_smmlar` | 0.16 | 0.15 | 0.16 | over |
| `sim-vectors` `inputs::tests::committed::smlawb_smlawt` | 0.16 | 0.15 | 0.16 | over |
| `sim-vectors` `expect::tests::ldr_immediate::the_pairs_and_triples_are_counted` | 0.16 | 0.13 | 0.17 | over |
| `sim-vectors` `plan::tests::an_access_at_a_pages_end_begins_there_with_its_immediate` | 0.15 | 0.15 | 0.16 |  |
| `sim-vectors` `inputs::tests::committed::msr_register` | 0.15 | 0.15 | 0.16 |  |
| `sim-vectors` `inputs::tests::committed::smlsd_smlsdx` | 0.15 | 0.15 | 0.15 |  |
| `sim-vectors` `inputs::tests::committed::smlad_smladx` | 0.15 | 0.15 | 0.15 |  |
| `sim-vectors` `plan::unpredictable::tests::the_ids_stay_unique_with_the_rows_past_the_plan` | 0.14 | 0.14 | 0.15 |  |
| `fw-host` `swd::wire::tests::an_idle_packet_clocks_its_cycles_with_swdio_low_in_one_word_each_way` | 0.14 | 0.14 | 0.15 |  |
| `sim-vectors` `plan::tree::tests::combinations::smlal::cases` | 0.14 | 0.14 | 0.14 |  |
| `sim-vectors` `inputs::tests::an_encodings_inputs_are_its_standing_rows_in_order` | 0.13 | 0.13 | 0.13 |  |
| `sim-engine` `cuts` `fixed::c1c00_at_block_cap_1_one_run` | 0.13 | 0.13 | 0.13 |  |
| `sim-vectors` `inputs::tests::an_inputs_masks_and_pattern_are_its_cases` | 0.13 | 0.11 | 0.15 |  |
| `sim-vectors` `expect::tests::add_immediate::the_pairs_and_triples_are_counted` | 0.13 | 0.11 | 0.15 |  |
| `sim-vectors` `plan::tree::tests::combinations::smlal::pairs` | 0.12 | 0.12 | 0.14 |  |
| `sim-engine` `unit` `stops::a_spent_budget_at_an_exit_to_an_unmapped_target_is_spent_before_the_fault::bx` | 0.12 | 0.12 | 0.14 |  |
| `sim-vectors` `inputs::tests::committed::mov_movs_register_shifted_register` | 0.12 | 0.12 | 0.13 |  |
| `sim-engine` `unit` `stops::a_spent_budget_at_an_exit_to_an_unmapped_target_is_spent_before_the_fault::b_w` | 0.12 | 0.12 | 0.13 |  |
| `sim-vectors` `inputs::tests::committed::usat` | 0.12 | 0.12 | 0.12 |  |
| `sim-vectors` `plan::tests::a_row_without_effect_shows_no_pair_of_other_columns` | 0.12 | 0.11 | 0.12 |  |
| `sim-vectors` `items::tests::committed::strd_immediate::words_classify` | 0.11 | 0.11 | 0.12 |  |
| `sim-vectors` `inputs::tests::committed::smlal` | 0.11 | 0.11 | 0.12 |  |
| `sim-vectors` `reads::b_t3::its_rows_at_an_offset_are_accesses` | 0.11 | 0.11 | 0.11 |  |
| `sim-vectors` `plan::tree::tests::combinations::mla::registers` | 0.11 | 0.11 | 0.11 |  |
| `sim-vectors` `inputs::tests::committed::umaal` | 0.11 | 0.11 | 0.11 |  |
| `sim-vectors` `inputs::tests::committed::ssat` | 0.11 | 0.11 | 0.11 |  |
| `sim-vectors` `design::tests::the_orthogonal_array_holds_seventeen_columns_of_sixteen_levels_in_256_rows` | 0.11 | 0.10 | 0.12 |  |
| `sim-vectors` `reads::b_t3::its_rows_in_it_blocks_have_an_effect` | 0.11 | 0.10 | 0.11 |  |
| `sim-engine` `unit` `stops::a_resume_with_any_flags_is_exact::nzcv_1100` | 0.11 | 0.10 | 0.11 |  |
| `sim-engine` `unit` `stops::a_resume_with_any_flags_is_exact::nzcv_1011` | 0.11 | 0.10 | 0.11 |  |
| `sim-engine` `unit` `stops::a_resume_with_any_flags_is_exact::nzcv_0101` | 0.11 | 0.10 | 0.11 |  |
| `sim-engine` `unit` `stops::a_resume_with_any_flags_is_exact::nzcv_0001` | 0.11 | 0.10 | 0.11 |  |
| `vectors-oracle` `tests::a_port_error_in_the_selftests_bkpt_fails_it` | 0.11 | 0.10 | 0.11 |  |

Tests over 150 ms, 40 of 8107: `sim-vectors` 31, `sim-engine` 4 (`unit` 2, `cuts` 2), `sim-isa-armv8m` 2 (`isa`),
`vectors-oracle` 2 (process CPU), `sim-test-support` 1 (the watchdog's abort test, over by design), the rest 0.

The runner takes 1.7 to 2.3 times the development machine's CPU per test: `committed::strd_immediate` 0.55 s against
the spike's 0.29 s, `committed::b` 0.37 s against 0.22 s, `stack::strd_immediate_t1` 0.34 s against 0.15 s.

## The generator spike
The spike of part 3's 4b ([the note](cheaper-vector-tests.md#part-3-the-changes-on-the-runners-list)): the generator
cheaper with every committed file under `tests/vectors` byte-equal, on the throwaway branch `ci-feature-4b-spike` from
`ci` at `a4e98de28`. Each prototype is a commit of its own; a failed one is reverted by the next commit. None is for
merging. After each kept change every `sim-vectors` test passed, the 219 `committed` tests among them, and clippy was
clean.

### Method
- Profiles and Ir: [the spike's method](#method-1), callgrind 3.22 of the host on the `sim-vectors` test binary built
  with `-C instrument-coverage --cfg coverage` and the gate's opt-levels, in a scratch copy of the tree whose watchdog
  took 3600 s; `--separate-threads=yes`, the test thread's Ir; one binary per commit.
- The profiled tests: `committed::strd_immediate` (strd), `committed::b` (b), `committed::and_register` (and, a 667-line
  encoding), `stack::strd_immediate_t1` (stack), and the `unpredictable` tests
  `no_standing_or_foreign_word_is_among_the_unpredictable_rows` (unp1) and
  `the_cases_only_an_it_block_shows_have_their_rows` (unp2).
- The runner: [the baseline's method](#the-baseline-on-the-runner) at the branch's tip `77fd466d7`, the root workspace,
  three runs one after another on one `ubuntu-24.04` runner (load average 4.9 to 5.2 at each run's end); every run
  passed every test.

### The profiles before
Shares of the test thread's Ir, inclusive, at `a4e98de28`:
- strd: `Rows::unpredictable` 48 % (its second plan, `Plan::unpredictable`, 17 %; `forbidden_rows` 30 %, of it the
  candidates' row built before `own` 11 % and `own`'s `fixes` 10 %), `Cover::rows` 31 % (`pick` inlined in
  `Cover::row` 26 %), `Plan::new` 14 %, `Insn::from_word` 7 % and `to_text` 4 % (both of `sim-vectors-format`, at
  opt-level 0).
- b: `Plan::others` 18 % (each candidate of `it-undefined-*` prepares its case, and none is UNDEFINED), the standing
  predicate per candidate in `Plan::candidates` 8 %, `Insn::from_word` 11 %, `to_text` 8 %.
- and: `forbidden_rows` 23 %, `to_text` 16 %, `Plan::others` 15 % (`prepare` 11 %), `Cover::rows` 15 %.
- stack: `Cover::rows` 65 %, `Plan::new` 29 % (`edges_at` 12 %).
- unp1, unp2: `Plan::unpredictable` and `forbidden_rows` as in strd; `reach`'s pairs of the second plan 9 %.

### The changes, measured
Ir: after the change against before it, per test (strd, b, and, stack, unp1, unp2).

| Commit | Mechanism | Ir |
|---|---|---|
| `68ba06778` | An other row's word is decided from the row's word and levels, without preparing its case: the case's instruction is the row's word. | 0.99, 0.97, 0.90, 0.98, 1.00, 1.00 |
| `1f63d5718` | A row past the plan (`field_rows`, `place_rows`, `flipped_row`) tests its combination's word before it builds the row. | 0.89, 1.02, 0.92, 1.00, 0.83, 1.03 |
| `946be6b93` | Whether a combination's word stands at a place is decided once per combination and place. | 0.97, 0.87, 0.97, 1.00, 0.95, 0.90 |
| `2a2d51ddf` | The cover's pick passes over a combination whose missing pairs plus the most the pins add can't beat the best so far. | 0.96, 0.95, 1.00, 0.93, 1.00, 1.00 |
| `5239f5a65` | A plan of UNPREDICTABLE words keeps no pairs: only a design reads them. | 0.92, 0.90, 0.93, 1.00, 0.87, 0.85 |
| `87f0c9f5d` | `sim-vectors-format` at opt-level 2 in test builds, as `sim-vectors` is (a build change). | 0.90, 0.87, 0.80, 0.98, 0.88, 0.94 |
| `2cdeb6ec0` | The pick reads each combination's levels from flat arrays built once per cover. | 0.90, 1.04, 1.01, 0.84, 1.00, 1.00 |
| `cdd502003` | A field's edges with the later fields at their last values are found only where it has some at their first. | 0.97, 0.98, 1.00, 0.97, 0.96, 0.97 |
| all | | **0.59, 0.65, 0.60, 0.72, 0.57, 0.72** |

Measured and reverted:
- `e51b449d1`, the pick walking the combinations from the most missing pairs down: 1.18, 1.09, 1.02, 1.31. The first
  combination that shows every pair it can ends today's scan in order; the walk must see every one that can reach it.
- `16b6bd736`, the pick passing over a block of 32 combinations whose bound can't beat the best: 1.04, 1.01, 1.00,
  1.06. Of the stack test's array rows, the best stays at 0 to 4 where the bound of the pins is 2 to 5: no block falls
  under it.
- `2f1e517e5`, `fixes` seeking an executing choice among a field's test values before its edges: 1.00. The edges were
  found already, by the plan's pass.
- `8317a1974`, the translator's verdict asked once per thread, in a map: 1.05 to 1.11. A map's lookup costs more than
  the verdicts it saves.

### What the profiles say now
- The cover's pick is still a scan of every combination per row: 2 689 per array row of the stack test, about half of
  them holding the pins; 714 000 visits for 381 rows. No exact bound prunes it.
- strd at the tip: `Cover::rows` 34 %, `Rows::unpredictable` 38 % (the second plan 16 %, `own` 14 %), `Plan::new`
  22 %; `edges_at` and the probes' map 13 % over both plans.

### The runner's numbers
CPU in s, the median of three runs (min to max after); "before" is [the baseline](#the-baseline-on-the-runner); "over":
after, a median over 150 ms. Every `committed` test is `inputs::tests::committed::*`.

| Test | Before | After | |
|---|---|---|---|
| `committed::strd_immediate` | 0.55 | 0.28 (0.28 to 0.30) | over |
| `committed::b` | 0.37 | 0.23 (0.22 to 0.25) | over |
| `stack::strd_immediate_t1::stays_inside_the_stack_window` | 0.34 | 0.18 (0.17 to 0.18) | over |
| `committed::smlalbb_smlalbt_smlaltb_smlaltt` | 0.32 | 0.19 (0.16 to 0.19) | over |
| `committed::smlabb_smlabt_smlatb_smlatt` | 0.28 | 0.17 (0.16 to 0.17) | over |
| `committed::ldrd_immediate` | 0.27 | 0.16 (0.16 to 0.17) | over |
| `committed::sbc_register` | 0.24 | 0.15 (0.15 to 0.16) | |
| `committed::and_register` | 0.24 | 0.16 (0.15 to 0.16) | over |
| `committed::adc_register` | 0.24 | 0.18 (0.16 to 0.18) | over |
| `unpredictable::tests::no_standing_or_foreign_word_is_among_the_unpredictable_rows` | 0.24 | 0.16 (0.14 to 0.17) | over |
| `committed::rsb_register` | 0.23 | 0.15 (0.14 to 0.16) | |
| `committed::eor_register` | 0.23 | 0.15 (0.14 to 0.15) | |
| `committed::sub_register` | 0.22 | 0.14 | |
| `committed::bic_register` | 0.22 | 0.15 (0.14 to 0.16) | |
| `committed::add_register` | 0.22 | 0.15 | |
| `committed::orr_register` | 0.21 | 0.12 (0.12 to 0.15) | |
| `committed::orn_register` | 0.20 | 0.14 (0.13 to 0.14) | |
| `unpredictable::tests::the_cases_only_an_it_block_shows_have_their_rows` | 0.18 | 0.15 (0.12 to 0.16) | |
| `committed::smlsld_smlsldx` | 0.18 | 0.12 (0.11 to 0.12) | |
| `committed::smlald_smlaldx` | 0.18 | 0.12 | |
| `committed::pkhbt_pkhtb` | 0.17 | 0.09 | |
| `committed::smmls_smmlsr` | 0.16 | 0.10 (0.10 to 0.11) | |
| `committed::smmla_smmlar` | 0.16 | 0.10 | |
| `committed::smlawb_smlawt` | 0.16 | 0.10 | |

Under 150 ms: 15 of these 24 (the list has 21 `committed` tests, the stack test, and the two `unpredictable` tests).
Eight are at 0.14 to 0.15, within the 10 ms resolution of the target. The runner's CPU fell more than the Ir (strd 0.51
against 0.59): the process's start and the watchdog's thread are in the CPU, not in the test thread's Ir.

The per-encoding split of `ac22e5b09` on top of the tip, three runs the same way: of `b`, T3 0.21 (0.21 to 0.23), T1,
T2, and T4 0.00 to 0.02; of `and_register`, T2 0.15 (0.13 to 0.15), T1 0.00; of `add_register`, T3 0.12. It takes
`and_register` under the target and leaves `b` T3 over. The split exists for these three classes only; the other
tests over the target are one encoding each (strd, LDRD, the stack test) or classes it doesn't split yet.

### Over the target, and what it would take
Nine stay over: strd 0.28, `b` 0.23 (T3 0.21 split), smlalbb 0.19, `adc_register` 0.18, the stack test 0.18, smlabb
0.17, `ldrd_immediate` 0.16, `and_register` 0.16 (0.15 split), and unp1 0.16.
- The 0.15 to 0.19 group (seven tests) needs another 0.8 to 0.9 of the Ir: the per-encoding split where a class has
  several encodings (smlalbb, smlabb, `adc_register`, `and_register`), and for the rest the next cuts below.
- strd and `b` T3 need about half their Ir again. No change measured here comes near: what is left is the cover's scan
  (34 % of strd, 41 % of the stack test), the second plan and `own` (30 %), and `Plan::new`'s pass (22 %), each
  without repeated work an exact change removes. Candidates, none built: a design whose pick keeps its candidates
  ordered across rows (the scan is the same order every row, its scores only fall); the second plan built from the
  first plan's pass, its words' verdicts and edges shared in one structure rather than a map; the probes' and edges'
  `BTreeMap`s replaced by a map of cheaper lookups (each lookup is 290 Ir, as much as a third of a verdict). Each
  must keep every file byte-equal, and each is a design change of the generator, not a spike's.
- Else the human's other branch of question 1 in [the spike](#questions-for-the-human): a home for these checks
  outside the unit tests' limits.

## Feature 4b on the runner
Feature 4b's seven changes as built (without the opt-level change), the root workspace's coverage command on
`ubuntu-24.04`, three runs, the median CPU in s; 4a's MSR change on top.
- Over 200 ms, to 4c: `committed::strd_immediate` 0.32, `combinations::ldrd::registers` 0.26, `committed::b` 0.24,
  `combinations::smlal::registers` 0.23.
- Over 150 ms, at most 200 ms: `smlalbb` 0.20, `stack::strd_immediate_t1` 0.19, `smlabb`, `sbc_register`,
  `ldrd_immediate`, `add_register` 0.17, `sub_register`, `rsb_register`, `bic_register`, `and_register`,
  `adc_register`, `unpredictable` `no_standing_or_foreign_word_*`, MSR `the_pairs_and_triples_are_counted` 0.16.
- At most 150 ms: the `unpredictable` `the_cases_only_an_it_block_shows_*`, `orn_register`, `eor_register` 0.15,
  `orr_register`, `committed::msr_register` 0.14, `smlsld`, `smlald` 0.13, `smmls`, `smlawb` 0.11, `smmla` 0.10,
  `pkhbt` 0.09.

## The redesign spike
The spike of feature 4c ([the note](cheaper-vector-tests.md#after-the-generator-spike)): the generator redesigned for
the tests the generator spike left over, every committed file under `tests/vectors` byte-equal, on the throwaway
branch `ci-feature-4c-spike` from `77fd466d7` with `87f0c9f5d` reverted (`09dc4c3d7`, no opt-level change). Each
prototype is a commit of its own, none for merging. After each, every `sim-vectors` test passed (1715, the 219
`committed` among them) and clippy was clean. The lead set the threshold to 200 ms during the spike, 150 ms the aim.

### Method
- Ir: [the generator spike's method](#method-2), the test thread's Ir under callgrind at `09dc4c3d7` (base) and after
  each change. Profiled: strd, `b`, the stack test, `adc_register` (adc), unp1, and the two
  `combinations::{ldrd,smlal}::registers` tests (ldrd-c, smlal-c).
- Cycles: `./x perf stat -e cycles:u` and `perf record`, the least of 5 to 9 runs on the loaded development machine.
- The runner: [the baseline's method](#the-baseline-on-the-runner), `ubuntu-24.04`, three runs one after another of
  the root workspace (load average 4.6 to 5.7 at each run's end), every test passing, at `e59ffb2c7` (mid) and at
  `2b2205e2c` (the tip); then three more at the tip with the per-encoding split (`ac22e5b09`) applied.

### The changes, measured
Ir of the step, per test (strd, b, stack, adc, unp1, ldrd-c, smlal-c); "-" not measured.

| Commit | Mechanism, and why it is exact | Ir |
|---|---|---|
| `0b0789acb` | An input's line is written into one string, and `Insn::from_word` takes the halfwords without an array's map (`sim-vectors-format` runs at opt-level 0). The text and the halfwords are those of the code before, field by field. | 0.89, 0.87, 0.98, 0.79, 0.88, -, - |
| `d6314949b`, `0e87d55ea` | The cover's pick ranks the holders of its pins by their score capped at `most`, then by their place from the row's number on, walking a bit set per level. The scan before kept the first strictly best and stopped at the first reaching `most`: that is the first in its order of the most capped scores. | 0.90, 0.98, 0.84, 1.00, 1.00, -, - |
| (same) | Each masked level's missing pairs per combination are counted where a pick first pins it and kept by `take`. The `with` term summed the table over a combination's field levels; the same pairs counted per pin. | (in the row above) |
| `45feb5bf4` | The plan's memos (probes, edges, choices, fixes, facts) are an open table of a fixed hash. They are read only by lookups, so no order is seen. | 0.91, 0.95, 0.95, 0.95, 0.86, -, - |
| `819e308b9` | Rows::unpredictable's second plan shares the first's entry per word: whether the tables find the encoding, the verdict at each of the three places, and each standing's probe, in one lookup. The predicates read the same verdict `cases::stands` asks (`stands_by`, `unpredictable_by`, `executes_by`). | 0.92, 0.93, 1.00, 0.93, 0.88, 0.92, 0.96 |
| `bcfc923d0` | `allowed_words` keeps its memos in the open table, the later classes numbered once per combination, and gives each word once. Its one reader builds sets of values. | -, -, -, -, -, 0.67, 0.79 |
| `ea4372580` | A register field's choices come from bit sets of the free and the held registers. Group by group, the n-th free register in order, then the first of each held value, as the loops chose. | 0.99, 1.00, 0.99, 0.97, 0.97, 0.81, 0.76 |
| `e59ffb2c7` | A row's and a combination's pairs are walked over the set bits by a closure, only the effect's column where there is one, with fewer vectors per combination. The order is `pairs_of_sets`'s and the filter `shows`'s. | 0.87, 0.85, 0.84, 0.92, 0.84, 0.93, 0.91 |
| `6fc1a9c92` | A row past the plan walks the combinations from its start, testing its pins as bits of the holders. Same order, same test. | 0.98, 0.94, 1.00, 0.97, 0.96, 1.00, 1.00 |
| `5fa21e0ed`, `cc4856359` | Whether a word needs an aligned pc is asked once per word; `fixes` keeps its scratch; a field's sorted test values are found once. | 0.96, 0.98, 0.99, 0.98, 0.92, 0.99, 1.00 |
| `d0f9be692` | `Group::of` by a match, `Bits::deposit` of adjacent bits by a shift, `Plan::insn` built in `sim-vectors`. Found by cycles: Ir hid them (7 % and 5 % of strd's cycles). | 0.94, 0.95, 0.97, 0.96, 0.88, 0.94, 0.98 |
| `2b2205e2c` | `meet_more` keeps each row's two registers and their groups per field pair, updated where a row changes. | 0.97, 1.00, 0.96, 0.98, 1.00, 0.98, 0.99 |
| all | | **0.49, 0.56, 0.59, 0.56, 0.42, 0.42, 0.50** |

Measured and dropped: the `with` term kept per masked level alone, with the scan unchanged (1.00 to 1.01): keeping
the counts cost what the sum saved; the scan's visits (2 689 a row, about 100 Ir each) were the cost.

### What the measurements say
- The runner's CPU falls less than the Ir: at `e59ffb2c7` strd's Ir is 0.61 of base and its CPU 0.25 s, against the
  generator spike's 0.28 s with the opt-level change. The work removed was cheap per instruction (iterator adapters,
  `sim-vectors-format` at opt-level 0); what stays is the translator's verdicts, the memos' lookups, and the
  allocator. Locally strd's cycles fell 397 M to 256 M (0.64) where its Ir fell 0.54.
- Ir hides hot spots: `perf record` on cycles put `Group::of` (from `meet`, 330 000 calls in the stack test) at 7 % of strd, under 1 %
  of its Ir.

### The runner's numbers
CPU in s, the median of three runs (min to max); "mid" is `e59ffb2c7`, one median. Over 150 ms: "150"; over 200 ms:
none.

| Test | Generator spike | Mid | Tip | |
|---|---|---|---|---|
| `committed::strd_immediate` | 0.28 | 0.25 | 0.19 (0.18 to 0.20) | 150 |
| `committed::b` | 0.23 | 0.23 | 0.17 (0.14 to 0.17) | 150 |
| `combinations::ldrd::registers` | 0.26 | 0.19 | 0.16 (0.16 to 0.17) | 150 |
| `combinations::smlal::registers` | 0.23 | 0.16 | 0.13 (0.12 to 0.13) | |
| `committed::smlalbb_smlalbt_smlaltb_smlaltt` | 0.19 | 0.15 | 0.12 (0.12 to 0.13) | |
| `stack::strd_immediate_t1::stays_inside_the_stack_window` | 0.18 | 0.17 | 0.12 | |
| `unpredictable::tests::no_standing_or_foreign_word_is_among_the_unpredictable_rows` | 0.16 | 0.14 | 0.12 (0.09 to 0.12) | |
| `unpredictable::tests::the_cases_only_an_it_block_shows_have_their_rows` | 0.15 | 0.14 | 0.12 | |
| `committed::sbc_register` | 0.15 | 0.15 | 0.11 (0.09 to 0.12) | |
| `committed::smlabb_smlabt_smlatb_smlatt` | 0.17 | 0.14 | 0.10 (0.10 to 0.11) | |
| `committed::ldrd_immediate` | 0.16 | 0.14 | 0.10 | |
| `committed::and_register` | 0.16 | 0.14 | 0.10 (0.08 to 0.11) | |
| `committed::adc_register` | 0.18 | 0.14 | 0.10 (0.10 to 0.11) | |
| `committed::rsb_register` | 0.15 | 0.14 | 0.10 (0.10 to 0.11) | |
| `committed::add_register` | 0.15 | 0.14 | 0.10 | |
| `committed::sub_register` | 0.14 | 0.13 | 0.10 (0.09 to 0.12) | |
| `committed::eor_register`, `bic_register`, `orr_register`, `orn_register` | 0.12 to 0.15 | 0.13 | 0.10 (0.09 to 0.10) | |
| `committed::smlsld_smlsldx`, `smlald_smlaldx` | 0.12 | 0.10 | 0.08 | |
| `committed::smlawb_smlawt`, `smmls_smmlsr`, `smmla_smmlar`, `pkhbt_pkhtb` | 0.09 to 0.10 | 0.08 to 0.09 | 0.05 to 0.07 | |

All 24 plan-build tests and the two combinations tests are under 200 ms; 23 of the 24 under 150 ms, and the
combinations tests 1 of 2. Over 150 ms: strd 0.19, `b` 0.17, ldrd-c 0.16. With the per-encoding split, `b` T3 is
0.16 (0.16 to 0.17), the other encodings of `b`, `and_register`, and `add_register` 0.00 to 0.10; strd is one
encoding.

### Over 150 ms, and what it would take
- strd needs another 0.8 of its CPU; `b` T3 and ldrd-c 0.9. strd's cycles are spread: the cover (the pick's walk 9 %,
  `take` 5 %), the two plans' passes and edges, `fixes`, the memos' lookups, the allocator; no part over 10 %.
- The next cuts, none built: the pick's walk over the holders bounded by each combination's score plus its pins'
  most (exact where the bound is strictly below the best); the level bit sets and `holders` built once per encoding
  for both plans; fewer vectors per row in `finish` and `choose`; `edges` shared as a slice, not cloned.
- Outside this spike's tests, the runner's root run still has over 200 ms only the watchdog's own abort test and
  `expect::tests::the_triples_no_row_can_show_are_named` (0.21), MSR (register)'s two plan builds; its counts test
  is 0.17.

## Feature 4c on the runner
Feature 4c's eleven changes as built ([the note](generator-redesign.md)),
[the baseline's method](#the-baseline-on-the-runner): `ubuntu-24.04`, `nproc` 4, an AMD EPYC 9V74 (the baseline's was an Intel Xeon 6975P-C), the gate's coverage command
for both workspaces, three runs one after another (load average 4.4 to 5.1 at each workspace's end), every test
passing: 7558 in the root workspace, 570 in `hardware/fw`. CPU in s, the median of three runs (min to max).
- Over 200 ms: the watchdog's own abort test 0.35; `vectors-oracle`
  `a_port_error_around_a_stuck_run_fails_the_record` 0.32 (0.31 to 0.32) and
  `a_port_error_around_a_lockup_fails_the_record` 0.25 (0.23 to 0.29): the process CPU, the test thread's and the watchdog thread's, as in the baseline (0.30 there).
- Over 150 ms, at most 200 ms: `vectors-oracle` `a_port_error_in_the_selftests_bkpt_fails_it` 0.16.
- `sim-vectors`, every test at most 150 ms: the cover's new `the_ranked_pick_is_the_plain_scans_for_strd` 0.15
  (0.14 to 0.15), `reads::reserved_hint_t2` 0.13, `committed::b` 0.08, `committed::strd_immediate` 0.07,
  `expect` `msr_register` 0.07, `the_triples_no_row_can_show_are_named` 0.06, `combinations::ldrd::registers` 0.06,
  `combinations::smlal::registers` 0.05, `smlalbb` 0.05, the stack test 0.04, the other `committed` tests 0.05 or
  less.
- Locally, `committed::strd_immediate`'s cycles fell from 132 M after change 2 to 74 M at the tip (0.56).
