# Report: the FP programs on the board

Status: feature 5 of the [floating-point milestone](README.md), design note [fp-programs.md](fp-programs.md). Recorded
on 2026-12-31 on a NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` 0x2001_6482, that of the ISA vectors.

## Summary
- **146 programs,** 96 by hand and 50 of the sweep. Every claim holds on the board, and sim gives the board's whole
  outcome of each.
- **Of feature 3's choices** the board confirms all but one: a *RDY bit without HFRDY. Four more places of sim change.
- **Today's 721 programs,** their results, expected lines, and hashes are unchanged, byte for byte.

## The recording
| Round | What | Programs | Time |
|---|---|---:|---:|
| 1 | the self-test and `fp-lazy`, the lockups in a save among them | 17 | 10.9 s |
| 2 | the other seven groups | 113 | 67.1 s |
| 3 | 16 new programs, and 17 whose text changed | 33 | 17.1 s |

Each ran twice, without a difference. The debugger writes and reads S0 to S31 and FPSCR with CP10 off and a save
pending.

| Group | Programs | Group | Programs |
|---|---:|---|---:|
| `sweep-fp` | 50 | `fp-return` | 18 |
| `fp-access` | 8 | `fp-chain` | 10 |
| `fp-entry` | 20 | `fp-switch` | 3 |
| `fp-lazy` | 17 | `fp-choices` | 20 |

## The differences
| Program | Board | Sim before | Now |
|---|---|---|---|
| `fp-choices/bfrdy-alone`, `ufrdy-alone` | HardFault with FORCED | lockup | a *RDY bit counts with HFRDY alone; `lazy::a_fault_that_preempts_is_taken_now` and `a_fault_that_no_hard_fault_could_take_locks_up` gain it. An enabled BusFault would tell this rule from others, which no program can make |
| `fp-entry/refused-below`, `refused-inside` | STKOF | STKOF and NOCP | STKOF; `fp_frame::an_entry_below_the_limit_records_nocp_beside_stkof` is now `..._records_stkof_alone` |
| `sweep-fp/fpcar-thread`, `-handler` | a narrow store writes 0 to the other bytes | keeps them | as the board; a new test, `fp::a_narrow_store_to_fpcar_and_fpccr_writes_what_the_board_s_does` |
| `sweep-fp/fpccr-thread`, `-handler`, `narrow-fpccr` | SPLIMVIOL, bit 9, goes with byte 0 | with byte 1 | as the board; the same test |
| `limit-basic-8`, `-16`, `-24`, `limit-fp-8`, `limit-inside`, `-at-once`, `refused-inside` | an entry below the stack limit stores the return address and the xPSR where they lie at or above it, and no other word | none | as the board ([decision](fp-programs.md#decisions)); `derived::an_entry_below_the_limit_sets_sp_to_it_and_takes_stkof` changes, and four tests are new, for each stack, from a handler, with an FP frame, and of an asynchronous exception |
| 13 of round 2, such as `fp-return/loaded` | interrupt 95 pending | none | the U5's, driven by FPSCR's flags but IXC [RM0456 r7 §15.3.3 p.655]; the programs no longer set them, and sim has no such line |
| `fp-return/invpc` | R1 and R12 not loaded | loaded | UNKNOWN by the manual; the program sets them |

## The claims that changed after the recording
A claim is worked out from the manual before the board runs. These three changed after round 2, to the board's outcome,
which the manual permits:

| Program | Claim before | Claim now | What permits it |
|---|---|---|---|
| `fp-choices/bfrdy-alone` | lockup | BKPT 3, in `HardFault` | BFRDY 1 with HFRDY 0 is UNPREDICTABLE [DDI0553 rB.z §E2.1.401 p.2079 line 16] |
| `fp-choices/ufrdy-alone` | lockup | BKPT 3, in `HardFault` | UFRDY 1 with HFRDY 0 is UNPREDICTABLE [§E2.1.401 p.2079 line 18] |
| `fp-entry/refused-below` | BKPT 3 with NOCP and STKOF | BKPT 3 with STKOF | after STKOF the entry may abandon the rest of its stacking, so its check of CP10 too [§B3.19 RVNSK p.108] |

## The coverage by the replay alone
Regions of sim's code that the replay reaches, on the board's outcomes: `fpu.rs` 204 of 267, `exceptions.rs` 419 of 483,
`translate/exception.rs` 890 of 923, `translate/fp.rs` 384 of 408. What it doesn't reach:

| Code | Why | Held by |
|---|---|---|
| the lockup at an entry and at a return | no program reaches it ([note](fp-programs.md#how)) | `fp_frame::an_entry_that_locks_up_ends_the_context`, `a_return_that_locks_up_leaves_fpca_by_the_frame` |
| a derived fault that doesn't beat the original | not of the FP context | `derived::a_derived_hard_fault_of_a_hard_fault_entry_takes_the_original` |
| the stores in place, of a frame and of the save | sim makes them in a memory of 64 KiB or more; the replay's windows are smaller | `fp_frame::an_entry_without_lazy_stacking_stores_the_context`, `lazy::a_save_that_succeeds` |
| `NoFpu` | the board has its FPU | `fp_frame::a_core_without_an_fpu_ignores_ftype`, the ISA tests |
| an address without a register | the rules of a text | `fp::an_access_that_reaches_no_register_is_a_bus_fault` |
| MMFSR, `DebugMonitor`, VMOV of a constant, the tests' setters, panics | not of the FP context | the exceptions' and the ISA tests |
