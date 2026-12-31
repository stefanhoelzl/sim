# The milestone's mutation run

What the survivors of `./x mutants --base ef3676ad8` on 7d4455dca are, sorted as
[mutation testing](../../architecture/testing.md#mutation-testing) says: 299 mutants in the root workspace, of which 62
timed out, and 20 in `hardware/fw`, of features 1 to 7.

| Sort | Root | `hardware/fw` |
|---|---:|---:|
| caught now, by a new test, or, of a timeout, by an old one | 51 | 12 |
| equivalent, a skip with its reason beside the code | 129 | 3 |
| code that the mutant showed to have no effect, now gone | 47 | 0 |
| noise, or a mutant that no test here can decide, listed below | 72 | 5 |

**No survivor showed a fault.** The gaps that matter most stand first below. **The 62 timeouts:** the rerun timed none
out. A test catches 21, one lies in code that is gone, 23 are equivalent, and 17 are listed below.

## Per file
| File | Listed | Caught | A skip | Gone | Left |
|---|---:|---:|---:|---:|---:|
| `sim-arch-armv8m`: `costs.rs`, `reset.rs`, `descriptions/fp.rs` | 29 | 13 | 8 | 6 | 2 |
| `exceptions.rs` | 14 | 1 | 5 | 8 | 0 |
| `fpu.rs` | 32 | 6 | 14 | 10 | 2 |
| `softfloat.rs` | 34 | 9 | 21 | 4 | 0 |
| `translate/` | 55 | 16 | 35 | 4 | 0 |
| `sim-engine` | 11 | 0 | 8 | 0 | 3 |
| `sim-vectors`, `sim-vectors-format`, but the next line | 56 | 3 | 38 | 15 | 0 |
| `sim-vectors`: `rules/fp.rs` | 68 | 3 | 0 | 0 | 65 |
| `hardware/fw`: `board.rs`, `fp.rs` | 20 | 12 | 3 | 0 | 5 |

## The new tests
In `crates/sim-arch-armv8m/tests/exceptions/`:

| Test | Catches |
|---|---|
| `fp_frame::an_entry_reserves_its_frame_below_the_sp_of_the_same_block` | SP not stored before the FP entry's call, which only a chained block shows |
| `fp::a_conditional_msr_of_npriv_makes_the_next_fp_instruction_check_again` | the check that holds behind an MSR in an IT block |
| `lazy::a_save_behind_an_it_block_goes_back_outside_it`, `a_privileged_context_is_saved_with_cp10_for_privileged_code` | an old ITSTATE in its word behind a save; the save's privilege taken as unprivileged |
| `limits::the_flags_before_a_write_of_sp_below_its_limit_are_in_the_frame`, `ram_at_zero::an_entry_stores_the_context_into_its_frame` | flags dropped before a STKOF; the context's address not loaded |
| `fp_frame::every_byte_of_the_context_moves`, `clronret_clears_every_byte` | a move of the context one byte off, which the old values' zero bytes hid |
| `fp_frame::an_entry_from_handler_mode_goes_by_the_main_stack_s_limit`, `a_return_ignores_the_reserved_bits_of_its_value` | the limit by SPSEL alone; `FType` of a value one less |
| `lazy::a_word_that_cannot_execute_raises_where_the_table_executes_it`, `fp::a_list_at_sp_without_writeback_checks_no_limit`, a case of D17 in `a_list_of_no_register_is_a_nop_behind_the_check` | a word without code that raises nothing; a limit's check too many; an empty list past S31 |

In unit tests: the cold paths that a block counts, the facts of an FP word, a NaN narrowed with AHP 1
(`sim-arch-armv8m`); a rule's value with a shift, the first of two wrong values (`sim-vectors`, `-format`); a record's
part and step behind a full batch, a batch's options, a lockup, a header (`hardware/fw`).

## The code that is gone
In the core: a second alignment of an address (`fpu.rs`), and of a frame whose bit 2 nothing reads; the mask of a tail
chain's LR, whose bits the value has already; the entry decided at the end of a save, which the engine decides behind
the block; what `stack_above_limit` stored and put back; the P and U of a list that is UNDEFINED only by them; a shift
of a zero fraction. In the plan: conditions that changed no input, since every class's file is the committed one, byte
for byte.

## The mutants left
| Mutant | Why |
|---|---|
| `sim-vectors`, `rules/fp.rs`, 65 | noise: a test module, `#[cfg(test)]` in a file above it, where the tool doesn't see it. Proposed: `exclude-files` in `gamma.toml` |
| `board.rs:285`, 5: a wait's 1 ms, or 1 ms a record; `fpu.rs:92`: the `Debug` output | noise |
| `fpu.rs:142`, NOCP's second halfword as 0 | equivalent, every coprocessor's NOCP is one; a skip would silence the first halfword's. Not in the rerun, where its text changed |
| `reset.rs:39`, 2: fields that are 0 left out | equivalent; a skip holds for the whole struct, and would silence the same of the six other fields, which tests catch |
| `typed.rs:287`, 2: one value for a D register's field | equivalent, the choosers take it by its bank; a test catches two others of the kind |
| `translate/fp.rs:234`, the address not loaded before the words' test | no test decides it: in every run here ecx then holds no address of a memory, and the slow way gives the same outcome |
| `sim-engine`, `lib.rs:527`, 3: BMI2 and SSE4.1, each alone | not equivalent; a test needs a host without one of them |

## The rerun
The report's copy got each mutant's ID of the changed source, which also showed that no skip silences a mutant that a
test catches; two of `typed.rs:287` that the first run counted as killed survive by hand. Of 123 mutants in the root
workspace 49 were killed and 74 survived; of 17 in `hardware/fw` 12 and 5. A run on the lines that this sorting
changed, `--base 29c864eca`, killed 282 and left 3: two have a skip since, the third is `fpu.rs:142`. Three of the 74
are settled since: `translate/fp.rs:234` by a test, two of `typed.rs:287` by a skip.
