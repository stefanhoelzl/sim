# Feature 5: the FP programs on the board

Status: built (2026-12-31), recorded in three rounds ([report](fp-programs-report.md)); its design read done, the
nineteen findings folded in, its [decision](#decisions) the human's. The deviations are marked "as built". Milestone:
[floating point](README.md). Builds on features 3 ([fp-context.md](fp-context.md)) and 4
([fp-vectors.md](fp-vectors.md)), whose FP state of a case it shares. The design it extends is [the board's
programs](../../architecture/board-programs.md).

Oracle tests: the board's outcomes, recorded by this feature under `tests/vectors/programs/results/`.

## Goal
Programs on the STM32U575 test the FPU's registers and the FP context across exceptions, as they test the interrupts.
Done when:
- the groups [below](#the-programs) are recorded, each claim holds, and the replay gives each outcome;
- each of [feature 3's choices](fp-context.md#how) has its program, and sim does what the board does;
- each labeled statement of the manual's sections on the FP context has its line in `rules.txt`;
- the regions of sim's FP context code that the replay alone reaches are measured, and each that it doesn't reach is
  named with its reason and its unit test;
- the lines of today's programs stay byte for byte, but that the replay's core has the FPU;
- `./x gate` passes.

## Public API
None. The programs' files are the project's own.

## How
- **A shared file of its own, `fp.inc`,** which includes `accesses.inc`, and so `common.inc`, since a text may include
  one file. It has the assembler's `.fpu`, the FPU's registers by name, and the macros below. A program's hash covers
  each shared file that it includes, with `accesses.inc` behind `fp.inc`; no hash of today moves. `common.inc`,
  `accesses.inc`, and `link.ld` stay, since a change of one records its programs again.
- **The macros** hold what the rules of a text keep from a program: VLDR, VSTR, VLDM, VSTM, VPUSH, and VPOP on the data
  window; S registers loaded from the program's image, and their log; CPACR with its barriers; the log of a frame's FP
  words by FType, which uses no FP register, since that would start a save; FPCAR in the data window or on the
  priority registers of unused interrupts; a stack limit; `EXC_RETURN` changed in a handler, and a frame built by hand;
  a thread switch that saves S16 to S31 and R4 to R9; and raw words for UNDEFINED ones.
- **The rules of a text** (`crates/sim-vectors/src/programs/rules.rs`) gain the FP instructions that reach no memory,
  the macros, CONTROL's FPCA for an FP program, and the need `fp`, which each of them gives.
- **A save that faults** has FPCAR on those priority registers, where the board gives a BusFault for an exception's
  frame (`frame/svc`). Not outside the windows: the board's MPU makes that a MemManage fault, which ends a record, and
  sim has no MPU. So no program has an access that faults in its middle, a VLDM's or a frame's whose first part is
  stored. The evidence for those is feature 4's spike and the unit tests.
- **Two items have no program,** as built, since each asks for the execution priority -1 where a program has it only
  in a handler that nothing but the NMI preempts:
  - a lockup at an entry with an FP frame. It asks for a fault of the entry at that priority, or for a vector that can't
    be read: the NMI isn't built, nor is VTOR. `fp_frame::an_entry_that_locks_up_ends_the_context` holds it;
    `fp-entry/lockup` and `masked-lockup` show the lockups that a program reaches.
  - FPCA after a return that locks up. It asks for FAULTMASK 1 behind the return, which clears it but at a return from
    HardFault, where MSR can't have set it. `fp_frame::a_return_that_locks_up_leaves_fpca_by_the_frame` holds it.
- **What else no program shows:** SHCSR isn't built, so a fault of a save is never taken as a BusFault or a UsageFault,
  and an entry never records BFRDY, MMRDY, or UFRDY 1. `rules.txt` names the unit tests. A store to FPCCR shows the
  escalated, the pended, and the locked-up outcomes.
- **The start state** gains S0 to S31, FPSCR, FPCAR, FPDSCR, and CPACR 0 and FPCCR 0xC0000000. The debugger's scrub
  writes them in this order: FPCCR, which ends a pending save; FPCAR and FPDSCR; S0 to S31 and FPSCR by `DCRSR`;
  CONTROL, which ends FPCA; CPACR last. By the manual `DCRSR` needs neither CP10 nor a finished save [DDI0553 rB.z
  §D1.2.34 p.1515-1516]; no spike tried its writes. As built, nothing turns
  CPACR on around them: the self-test runs its FP program, which ends with CP10 off and a save pending, reads the start
  state back behind it, and fails where a register differs. None did on the board.
- **The outcome** gains S0 to S31 and FPSCR beside the registers, and FPCCR, FPCAR, FPDSCR, and CPACR beside the system
  registers; FPCA is bit 2 of CONTROL, as it is there today. A line names only what differs from the start, so the lines
  of today stay.
- **As built, no program sets a cumulative flag of FPSCR but IXC,** and the rules refuse it: the others pend the U5's
  interrupt 95, the FPU's, through SYSCFG [RM0456 r7 §15.3.3 p.655], which isn't the core's.
- **UNKNOWN registers:** S0 to S15 and FPSCR are UNKNOWN after a save and after a refused return [§B3.19 p.110, §B3.22
  p.121]. A program whose end would hold them loads them before `END`, but those of `fp-choices`, which record what
  this board gives.
- **Claims:** a hand-written program gets the claims that a generated one has, with its faults, and gains the FP state
  at its end. A program of `fp-choices` claims its end alone.
- **The sweep's table** (`registers.rs`) gains a value for a register that reads a constant, MVFR0 to MVFR2, and samples
  for CPACR in which CP11 equals CP10, since unequal ones are UNKNOWN [§D1.2.14 p.1483]; CP0 to CP7 are RAZ/WI.
- **The replay's core** gets `Fpu::FPV5_SINGLE` for every program, since the board has its FPU in each. The design
  read ran today's programs so, and every outcome stays.
- **Recording** in two rounds by the lead, after feature 4's: the self-test, whose FP program ends in a handler with a
  save pending and CP10 off, then a program that locks up in a save and one behind it, and the save on the priority
  registers; then every new group with `--verify`. The note's report names the board.

## The programs
| Group | Shows |
|---|---|
| `sweep-fp`, generated | every field and lane of CPACR, FPCCR, FPCAR, FPDSCR, and MVFR0 to MVFR2, privileged, in a handler, and unprivileged |
| `fp-access` | NOCP by CPACR and privilege; a new context by ASPEN, with FPDSCR's modes; FPCA by MSR, MRS, and an FP instruction |
| `fp-entry` | the frame with FPCA 0 and 1, SP aligned to 8 and not; LSPEN 0 and 1; the fields that an entry records in FPCCR; FPCAR; S0 to S15 in the frame before and after the save; LSPEN 0 with CP10 refused, above the stack limit and below it; a lockup at an entry with an FP frame |
| `fp-lazy` | the save by each kind of FP instruction; none by a handler without one; a save that faults, LSPERR and NOCP: escalated, locked up, and pended, and then taken at the return; an exception between the entry and the save |
| `fp-return` | FType 0 and 1 with FPCA 0 and 1; LSPACT 1 and 0; CP10 refused for the mode returned to; INVPC and UNSTKERR with FType 0; FPCA after a return that locks up; S0 to S31 kept by a refused return; CLRONRET |
| `fp-chain` | a tail chain with an FP frame from each kind of exception; a derived fault of an entry with one; two nested handlers with contexts |
| `fp-switch` | two threads that PendSV switches as FreeRTOS does, one of them with and without a context |
| `fp-choices` | what the manual leaves open or contradicts: CLRONRET with CP10 off and with LSPACT 1; SPLIMVIOL with the limit inside the frame; a *RDY bit 1 with HFRDY 0; an entry with FPCA 1 and LSPACT 1, by LSPEN; whether the word behind FPSCR is written; an UNDEFINED FP word and an empty list with a save pending |

## Tests that decide "done"
- `expect` holds every claim, and the replay every outcome.
- `rules.txt` gains a line for each of the 112 labeled statements of §B3.19 to §B3.22, §B3.31, and §B3.33, since
  `tools/vectors/rules.py` holds whole sections: its programs, its test, or its reason. The lines of RPLBN (§B3.26) and
  RRJHJ (§B8.2) change. The tests of `rules.txt` take the new count and the files `fp`, `fp_frame`, and `lazy`.
- The self-test's FP program, and the start state read back.
- The bytes of today's `inputs/`, `expected/`, and `results/`, and today's hashes.

## Risks
- **The board may contradict a choice.** Then sim changes with this feature, in `exceptions.rs`, `fpu.rs`, and
  `translate/`, and the unit tests that hold the choice change with it, each named in the report.
- **A late arrival** isn't shown, since whether an exception arrives during the stacking is cycle timing.
- **UNKNOWN values of `fp-choices`** may differ on another board of the same chip.

## Mechanisms added, each with what it replaces
- `fp.inc`, the need `fp`, and the FP state of the start and the outcome: none replaced.
- The hash over each shared file: replaces the case of `accesses.inc` alone (`with_accesses`).
- One type of claim: replaces the hand-written programs' own. As built, for each of the 30 programs of today's table the
  old and the new type gave the same verdict with the same message on its recorded outcome, and on 8 469 with another
  end, one bit of a log word changed, a longer or shorter log, or another fault. Of the tests,
  `every_program_names_a_statement_and_has_its_claim`, `a_claim_has_its_end_and_its_log`,
  `another_end_is_named_before_its_fault`, the constant of the two tests of a claim, and the helper `log` of
  `edge_tests.rs` changed their type alone.

## The tests that changed
Each keeps its rule.
- **For the new state, need, registers, and shared file:** in `sim-vectors-format`, `a_program_starts_from_one_state`,
  `the_system_registers_start_at_reset_with_the_processor_clock`, `an_outcome_not_as_written_is_refused`,
  `an_expected_line_reads_back_as_written`, `a_program_that_includes_the_accesses_has_their_text_in_its_hash`, and the
  helper `ended`; in `sim-vectors`, `the_selftests_programs_keep_the_rules`,
  `the_shared_files_registers_are_the_tables`, `the_tables_registers_are_the_outcomes`, the groups of the expected
  outcomes, and `a_program_of_every_line_keeps_the_rules`; and of `coverage_tests.rs`,
  `every_register_has_each_access_in_each_mode`, `a_program_has_one_kind_of_fault`, `every_load_shows_its_lane`,
  `every_field_is_shown`, `every_statement_has_a_disposition`, `the_statements_tests_exist`, and
  `a_claim_is_open_where_the_manual_is_alone`.
- **For the scrub and the self-test,** in `vectors-oracle`: the helper `program_writes`,
  `a_program_sees_nothing_of_the_one_before`, `a_selftest_that_fails_says_which_program`,
  `the_selftest_names_the_programs_that_differ`, `the_selftest_runs_each_program_twice`, and the fake core, where
  R13 is the main stack pointer that the debugger writes, and VECTCLRACTIVE clears ICSR's VECTACTIVE and RETTOBASE.
- **For what the board shows,** in `sim-arch-armv8m`: `fp_frame::an_entry_below_the_limit_records_nocp_beside_stkof`,
  now `..._records_stkof_alone`; `lazy::a_fault_that_preempts_is_taken_now` and
  `a_fault_that_no_hard_fault_could_take_locks_up`, which gain a case; and
  `derived::an_entry_below_the_limit_sets_sp_to_it_and_takes_stkof`. The three tests on
  `derived::svc_with_a_usage_fault_left_pending` pass as they were; its doc alone changed.

## What it deletes
Nothing. `specs/architecture/board-programs.md` ("no FPU", the outcome) and `tests/vectors/README.md` change with it;
the human agrees the first's new text.

## Decisions
- **The protected files change as this note says** (the human, 2026-12-30): `fp.inc`, the eight groups, a self-test
  program, and lines of `rules.txt`. No existing program, result, or expected line changes.
- **Sim follows the board for an entry below the stack limit** (the human, 2026-12-31): the return address and the xPSR
  are stored where they lie at or above the limit, and no other word, of either frame, on either stack, and from either
  mode. Not "no word", the choice of the [exceptions milestone](../exceptions/derived-exceptions.md#how). Why: done is
  where sim does what the board does. A store of the two that faults records STKERR beside STKOF, and STKOF's UsageFault
  stays the one derived exception: the simulator's choice, the simplest, which no program shows.
- **The text of `specs/architecture/board-programs.md`** (the human, 2026-12-31).
- **Feature 5 follows feature 4** (the human, 2026-12-30). Why: the two share the FP state of a case.
