# The milestone's mutation run

What the survivors of `./x mutants --base 53b89502d` on 3650bbf60 are, sorted as
[mutation testing](../../architecture/testing.md#mutation-testing) says. The run made 3 804 mutants in the root
workspace, of which 147 survived, and 532 in `hardware/fw`, of which 49 survived and 101 weren't built.

**No survivor showed a fault,** and no product code changed but for the skips' comments.

| Sort | Root | `hardware/fw` |
|---|---:|---:|
| a missing test, which now catches it | 58 | 42 |
| equivalent, a skip with its reason beside the code | 71 | 6 |
| equivalent, or noise, without a skip | 18 | 1 |
| not built | 0 | 101 |

## Per file
| File | Survivors | A new test | A skip | No skip |
|---|---:|---:|---:|---:|
| `sim-arch-armv8m`: `exceptions.rs` | 10 | 1 | 8 | 1 |
| `interrupts.rs` | 13 | 3 | 7 | 3 |
| `reset.rs` | 2 | 0 | 0 | 2 |
| `scs.rs` | 2 | 2 | 0 | 0 |
| `systick.rs` | 5 | 0 | 5 | 0 |
| `translate/exception.rs` | 9 | 4 | 4 | 1 |
| `sim-engine`: `lib.rs` | 1 | 0 | 1 | 0 |
| `native.rs` | 4 | 0 | 3 | 1 |
| `sim-model-cortex-m`: `lines.rs` | 3 | 2 | 1 | 0 |
| `sim-vectors-format`: `programs.rs` | 8 | 1 | 3 | 4 |
| `sim-vectors`: `programs/active.rs` | 7 | 2 | 4 | 1 |
| `programs/claim.rs` | 2 | 2 | 0 | 0 |
| `programs/cli.rs` | 2 | 2 | 0 | 0 |
| `programs/family.rs` | 9 | 5 | 4 | 0 |
| `programs/interrupts.rs` | 1 | 0 | 1 | 0 |
| `programs/levels.rs` | 13 | 8 | 5 | 0 |
| `programs/model.rs` | 19 | 8 | 11 | 0 |
| `programs/registers.rs` | 2 | 0 | 2 | 0 |
| `programs/rules.rs` | 15 | 10 | 2 | 3 |
| `programs/sweep.rs` | 19 | 8 | 9 | 2 |
| `programs/ticks.rs` | 1 | 0 | 1 | 0 |
| `vectors-oracle`: `programs.rs` | 49 | 42 | 6 | 1 |

## The new tests
**The core,** in `crates/sim-arch-armv8m/tests/exceptions/`:

| Test | Catches |
|---|---|
| `asynchronous::a_return_to_the_first_value_of_the_prefix_is_a_return` | the prefix of a return tested without its first value |
| `asynchronous::a_derived_exception_s_fetch_fault_charges_its_entry_once` | a cycle less where a derived exception's vector has the prefix |
| `interrupts::the_last_interrupt_of_a_core_with_33_is_taken_and_holds` | the word of the last interrupt left out of the choice |
| `interrupts::the_interrupts_debug_output_names_the_words_edges` | two of the debug output's four |
| `nvic::the_word_of_one_interrupt_past_a_word_is_built` | the second word of NVIC_ICERn and NVIC_ICPRn refused on such a core |
| `systick::a_frame_over_systick_s_registers_leaves_countflag` | the refused frames that begin in the space, moved up |
| `below_scs::a_frame_below_the_space_is_loaded_and_one_into_it_is_refused` | the refused frames with one more, which ends below the space |

The one of COUNTFLAG is new with SysTick: a load of SYST_CSR changes the state, so a frame over it that is loaded and then faults
isn't the same as one that is refused ([feature 4's report](nvic-report.md#the-tests), "Breakages").

**The lines,** in `crates/sim-model-cortex-m/src/lines.rs`: `a_line_is_handed_over_by_its_number` catches
both, a line's word and its bit. `a_pulse_is_its_own_line_s` holds a neighbor's pulse apart, and catches no survivor.

**The plan,** in `crates/sim-vectors/src/programs/edge_tests.rs`:

| Test | Catches |
|---|---|
| `an_instruction_s_address_ends_with_the_code_window`, `another_end_is_named_before_its_fault` | `claim.rs` |
| `the_first_foreign_file_is_named`, `a_result_of_another_name_isnt_the_program_s` | `cli.rs` |
| `the_bounds_of_the_rules_are_kept`, `a_program_s_head_has_its_order_and_an_error_its_line` | `rules.rs`: the bounds of a stack offset, of a number, of CONTROL, and of the NMI bits; the order of the head; the line of an error |
| `a_mask_holds_priority_0_and_no_mask_holds_none`, `a_pending_exception_is_taken_by_its_new_priority`, `interrupt_0_pends_as_an_interrupt`, `a_wfe_first_in_a_program_sleeps` | `model.rs`: the boosts at the priorities 0 and 0xFF, a pending exception's new priority, exception 16, the event register at the start |
| `a_set_and_a_clear_bit_together_toggle`, `no_load_of_icsr_is_claimed_whole`, `a_program_of_the_sweep_names_what_it_shows` | `sweep.rs` |
| `a_program_of_the_due_decision_names_what_it_shows`, `a_sequence_names_the_manual_s_example_where_it_is_one`, `a_disabled_interrupt_names_its_statements` | the statements that `family.rs`, `levels.rs`, and `active.rs` name |

**The format,** in `crates/sim-vectors-format/src/programs/tests.rs`: `a_last_block_of_ones_is_kept`.

**The oracle's program mode,** in `hardware/fw/host/vectors-oracle/src/programs/tests/edges.rs`, against the fake core:

| Test | Catches |
|---|---|
| `the_load_writes_each_special_register_to_its_byte` | 18: a start state's CONTROL and masks, which are 0 for every program |
| `the_collect_reads_the_windows_and_the_banks_alone` | a read past a window or a bank, or short of it |
| `the_scrub_zeroes_the_blocks_that_the_last_program_wrote` | the wrong blocks, or a word more |
| `the_setup_reads_the_clock_register` | the read of another address than the write's |
| `a_halt_waits_for_the_core`, `a_reset_is_named_before_a_halt_without_a_bkpt`, `a_fetch_outside_the_fences_fails` | an error too early, another one, or none |
| `the_fences_are_read_from_the_first_region_on` | the fences read from region 1 on, which the fake takes for region 0 |
| `a_program_after_one_that_reset_the_core_has_its_own_end` | the bits seen kept from the program before |
| `a_result_of_another_name_is_not_kept`, `the_selftest_runs_each_program_twice` | a result by its hash alone, a self-test without its second run |

## The equivalent mutants with a skip
Each reason stands beside its code, in 74 comments for the 77 mutants; by kind:

| Kind | Comments | Where |
|---|---:|---|
| the order of the statements that a program shows, a set, which only `list` prints | 14 | the plan's `shows` |
| another order that nothing sees: the least of a list, a lookup, bits that are joined | 5 | `levels.rs`, `model.rs`, `sweep.rs` |
| a shortcut in front of code that gives the same | 12 | `exceptions.rs`, `interrupts.rs`, `systick.rs`, `lines.rs`, `native.rs`, `rules.rs`, `sim-vectors-format` |
| a call's result that is nothing or unused, a bit of no exception beside it, or the default's own value | 8 | `exceptions.rs`, `interrupts.rs`, `systick.rs` |
| a value that no program, core, or board can have, or a bit that nothing reads | 35 | each file |

Among them is the rule that [feature 3a's report](asynchronous-exceptions-report.md) said would survive, the word
`exception` written only where an exception is due: its survivor is `due`'s test of the pending word, behind which `enter`
finds none.

## The survivors without a skip
A skip's comment holds for its whole statement or expression. Beside each of these mutants stand others of the same kind
that a test catches, and the skip would silence them too. So they stay in `survived-rerun.txt`, 19 in all:

| Mutant | Why it changes nothing |
|---|---|
| `exceptions.rs:242`, the word of SHPR1 to SHPR3 by a division by 5 | it differs for the exceptions 8, 12, and 13; of these only `DebugMonitor`, 12, is asked for, which can't pend whatever its priority |
| `interrupts.rs:69`, two | noise, the debug output: numbers from 496 on, which no core has |
| `interrupts.rs:159`, the count's words by a division by 31 | a word more, without an interrupt |
| `reset.rs:37`, two: the fields `execution_state` and `exception` left out | each is 0, as in the state of zeros behind them |
| `translate/exception.rs:573`, `FRAME - 4` as `FRAME / 4` | a frame that begins below the space and reaches into it loads the space's first word first, which has no register: UNSTKERR either way |
| `native.rs:972`, a load's operand | no load reads it. A skip stands at the parameter, but the tool places the mutant at the function's body |
| `sim-vectors-format`, `programs.rs:349` | four bytes shift the start value out of the word |
| `sim-vectors-format`, `programs.rs:405`, three | more blocks than were written, whose zeros are no change |
| `active.rs:30`, an interrupt's word by a division by 33 | the same word for each of the three interrupts of these programs |
| `rules.rs:226`, the ones below a narrow store's bytes | one bit more, which is none of those that a rule reads |
| `rules.rs:250`, a stack offset from 0x3FF on | an offset is a multiple of 4 |
| `rules.rs:314`, the needs of `WRAP` and `HOLD_COUNT` | a program with one has STOP_TIMER, which needs the same block. The tool takes no skip at a match's arm |
| `sweep.rs:702`, two: a width of 3 for 2, and of 2 for 1 | the bytes above are 0 in the value |
| `vectors-oracle`, `programs.rs:384` | bit 0 of a pc is 0 |

## The mutants not built
All 101 lie in `hardware/fw/host/vectors-oracle/src/main.rs`, the command line, and none elsewhere. cargo-gamma says "the
build this mutant belonged to could not be converged": it found no set of them that compiles. The file has no unit test
that could judge one: the binary is `test = false`, needs the board, and stands in `coverage-exempt-files`
([testing](../../architecture/testing.md#limits)). They are noise, of a file that no unit test covers. By the human's
decision (2026-12-24) the file is out of the mutation run: `exclude-files` in `hardware/fw/gamma.toml`. The same diff
then gives 431 mutants in place of 532, the others unchanged.

## How the rerun was made
`--survivors` selects mutants by the IDs of the full run's report. An ID changes with its code, and a skip withdraws it, so
the tool refuses the list once the source has changed. The report's copy in the author's worktree has each survivor's ID of
the changed source, found by its file, function, kind, and place, and a mutant with a skip as suppressed.
`cargo gamma list mutants` gave both, and showed that the skips silence no mutant that a test had caught.

The rerun, of the mutants without a skip: root 58 killed, 18 survived; `hardware/fw` 42 killed, 1 survived, 101 not
built.

## Left over
- **`--survivors` after a skip** needs the step above by hand. Exit 3, the backlog's `A-mutants-survivors-rerun`
  ([tooling.md](../../backlog/tooling.md)).
