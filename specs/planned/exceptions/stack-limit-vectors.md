# Feature 4: the stack-limit vectors on the board

Status: design read done (2026-12-09), its eleven findings and the human's answer in: inputs as `key=value` against
defaults, which also carries the limits. Milestone: [exceptions](README.md); added by the human (2026-12-09), since the
emulator oracles are gone and `thumb/stkof.json` holds only their outcomes. Feature 5 checks the simulator against
these vectors. Designed against 50cc5c411. The pipeline is [tests/vectors/README.md](../../../tests/vectors/README.md)
and the hw-oracle milestone's (README (`specs/planned/hw-oracle/README.md` at `983c36404`)); the rules are
[registers-and-modes.md](../../hardware/cortex-m33/ref/registers-and-modes.md) section 7.

Oracle tests: 50cc5c411 `tests/vectors/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-vectors-format/src/format/tests.rs` `crates/sim-vectors-format/src/format/files/tests.rs`
`crates/sim-vectors-format/src/format/route/tests.rs` `crates/sim-vectors-format/src/tests.rs`
`hardware/fw/protocol/vectors-protocol/src/tests.rs` `hardware/fw/host/vectors-oracle/src/tests.rs`
`crates/sim-vectors/src/plan/tests.rs` `crates/sim-vectors/src/inputs/tests.rs` `crates/sim-vectors/src/expect/tests.rs`

## Goal
An input line names only what differs from a default state, and the ISA vectors show the stack limits: every word
that writes SP runs from states whose MSPLIM and PSPLIM tell the pseudocode's checks apart, and the board's outcome is
the expected one. Done when:
- an input line is `key=value` fields against the default state, the README's format says so, and the hash of an
  input is the hash of its filled state, so a change of a default steps every case again;
- an input's state holds MSPLIM and PSPLIM, and an outcome names a change of them (`msplim=`, `psplim=`), so the MSR
  rows that write them show the board's write (the backlog's `A-vectors-stack-limits`);
- each encoding that writes SP (below) has a column of the limit's levels, and MSR to MSP and PSP has it too, whose
  board rows show that MSR doesn't check [§B3.21 p.116];
- `inputs`, `record` on the NUCLEO-U575ZI-Q, and `expect` write every class's files, and the run answers, each recorded
  in registers-and-modes.md section 7 with its case's id: capture-queue item 23 (a writeback's check against the final
  value or against min(old, new)); LDR with SP as destination [§B3.21 p.116]; LDM's and POP's "SPLIM exception on
  invalid memory access" [§C2.4.76 p.662 lines 4-18];
- `thumb/stkof.json` and its harness's skip are gone (isa/main.rs:80-81); the README's row of the legacy files names
  the FP ones only;
- the simulator's ISA vectors pass but the rows whose expected outcome is `!stack_overflow`, which the harness skips
  with feature 5 as their reason, the skip feature 5 deletes; `./x gate` passes.

Out: the entry's limit check (an exception's frame below the limit), since an outcome `!<kind>` is the instruction's
exception before its entry and the entry's state isn't compared; whether a faulting instruction's accesses at or above
the limit happen [§B3.21 p.117], for the same reason; feature 5 records its choices for both. The FP and coprocessor
forms that check the limit (VLDM, VSTM, VPUSH, VPOP, LDC, STC) stay with the FP classes.

## How
- **The line:** `enc=<encoding>,i=<row>,insn=<halfwords>` and then, in a fixed order, a `key=value` for each part of
  the state that isn't its default: `r0` to `r15`, `xpsr`, `msp`, `psp`, `primask`, `faultmask`, `basepri`,
  `control`, `msplim`, `psplim`, `mem` (the pattern token), `mon` (the monitor). The defaults are one constant of
  `sim-vectors-format`, written down in the README: R0 to R14 the plan's markers (`MARKERS`, which move there from
  `sim_vectors::plan`), MSP and PSP the stack window's two values (case.rs:32-33), the limits 0, the rest 0. One writer
  gives one line per state: the fixed order, a field only where it differs, lower-case hex. The reader rejects an
  unknown, repeated, or out-of-order key, a limit not a multiple of 8, and an R13 that isn't the stack pointer SPSEL
  selects. `results/` and `expected/` keep their form; their lines name the case by its id, `<encoding> <row>`, as
  today.
- **The hash:** FNV-1a of 64 bits over the filled state's canonical bytes (`input_hash`, lib.rs:138), not the line's
  text, so a line written another way holds the same hash and a changed default changes every hash.
- **The new SP:** the limit's levels are set against the value the word writes to SP, which the plan computes from the
  row's fields, its values, and its memory: an immediate's add or subtract, a register's with its shift, a list's
  count, a writeback's offset, a load's word from the pattern. A test runs each SP-writing row on the translator and
  compares its SP with the plan's, as the facts' reads are compared today.
- **The limit's levels**, of the stack the word writes (`LookUpSPLim` [§E2.1.278 p.2036], by SPSEL), multiples of 8
  [§D1.2.177 p.1757], against SP before (`old`) and the value written (`new`), compared raw as `ViolatesSPLim` does
  [§E2.1.432, §E2.1.12 line 23], are 0, the reset value; the multiple of 8 at or below `new`, which passes, as "the stack
  may reach the limit" [§B3.21 p.115]; the next multiple of 8 above `new`, which faults; one with `old` < limit <= `new`
  where a multiple of 8 lies between them, which exists only for an increment (POP, LDM IA, STM IA, ADD SP, a positive
  index or writeback): item 23; one above both, a limit raised above SP [§B3.21 p.116]. A level a row can't hold (no
  multiple of 8 between, a value that wraps past 2^32) is a `never` with its reason, as `expect` names the others. The
  other stack's limit is the multiple of 8 just above its pointer, so a check of the wrong stack faults.
- **Which words:** derived in sim-vectors' `state_read` (plan/facts.rs:173-194) from the facts that exist: `sp_write`,
  or an access whose base is 13 with writeback, as `with_stack` derives SPSEL (facts.rs:63-81); and MSR to MSP and PSP
  by its SYSm. No new fact. MSR has the levels with SPSEL's levels once for each stack it writes, each the first
  design row whose `SYSm` names that stack (the human, 2026-12-10): MSP's rows named as every other encoding's, PSP's
  `limit-<level>-<stack>-to-psp` after them. The forms: ADD and SUB to SP (immediate and register), MOV to SP, PUSH, POP, LDM, LDMDB,
  STM, STMDB on SP, the writeback forms of LDR, LDRB, LDRH, LDRSB, LDRSH, LDRD, STR, STRB, STRH, and STRD with SP as
  base, LDR into SP.
- **The board:** a case with a limit other than 0 goes to the debugger's halting step (`route`), since the
  `DebugMonitor` step's frame would be stacked against the limit; ADD, SUB, and MOV to SP don't go there today
  (route.rs:43-62). The debugger writes MSPLIM and PSPLIM from the `Input` before the step, reads them into `Seen`
  after it, and sets both to 0 before the runner's NMI is pended, on every halting step, not only on the careful path
  (board.rs:286-308). The protocol's `Record` and the runner don't change. The fault's kind is the runner's: UFSR.STKOF
  is `stack_overflow` already (board.rs:389).
- **The simulator's harness:** reads the new line; `Initial` sets `msplim` and `psplim` through the `testing` seam; the
  outcome's `msplim=` and `psplim=` compare them; a row whose expected outcome is `!stack_overflow` is skipped with
  feature 5 as its reason. Only a limit check raises STKOF, and a row that passes on the board passes on a simulator
  that doesn't check, so the skip hides nothing else.

## Mechanisms
Adds the `key=value` line and its default state, the hash over the filled state, the two limits in the state, the
outcome, and the debugger's step, the plan's limit column and its computation of the new SP. Replaces and deletes: the
positional input line and its reader and writer, the hash over the line's text, the fixed context's limits,
`thumb/stkof.json`, its skip, and its row in the vectors' README.

## Invariants not enforced by types
- **`standing-modimm-expands`**: the modified immediate of a word the plan takes for the limit column expands
  (`T32ExpandImm`), since the decoder rejects one that doesn't as UNPREDICTABLE and no such word stands
  [DDI0553 rB.z §E2.1.399 p.2078]. No type carries it: the plan reads a field's raw bits by name (`Fields`), not the
  decoded instruction. Its exit: a typed read of the decoded modified immediate. The tests that check it from outside:
  `plan::limits::tests`, which compare each limit row's value written with the translator's.

## Public API
None; `sim-vectors-format` and the hardware crates are the tools'. The human decides each change of
`tests/vectors/inputs/` and `expected/` (the vectors' README, "Protected paths"): every `inputs/` file, rewritten in
the new form; in `expected/`, the SP-writing classes, whose rows renumber, and MSR's limit rows. Every `results/` line
changes, since every hash does.

## Oracle tests
The board is the oracle. As drafts the human agrees: the tests that build or read an input line, a hash, a route, or
the debugger's step, for the new line and the limits (the paths of the `Oracle tests:` line); the ISA harness's reader,
`Initial`, its outcome's two fields, and the skip of the `!stack_overflow` rows. The ids of the vectors that code cites
(sim-model-cortex-m/src/unpredictable.rs:23, translate/runs/cases.rs:94, translate/tests/verdicts.rs:37 and :165,
sim-engine/tests/unit/edges.rs:211) are checked after the renumbering.

## Tests that decide "done"
- The format: a state's line and back, the same line for the same state, a default left out, each rejection of the
  reader, and the hash the same for two lines of one state.
- The plan: the new SP of each SP-writing form equals the translator's; each form shows the levels it can hold with
  SPSEL's levels, the rest named as `never`; no other encoding has the column.
- The route of a limit other than 0 to the halting step; the mock debugger's write, read, and clear of the limits on
  every halting step (vectors-oracle's tests); the harness's skip of a `!stack_overflow` row and nothing else.
- The board's run: `record --verify` passes, and `expect` takes every outcome.
- The simulator's ISA vectors.

## Risks
- A whole re-record. Every hash changes, so `results/` is all new; the lead reads the `expected/` diff, where a change
  outside the limits' rows and the renumbered classes is the board's answer changing.
- On a faulting row the runner's HardFault entry stacks against the case's limit: SP becomes the limit and the stores
  below it are skipped [§B3.21 p.115], so the frame the runner reads was never stacked (runner main.rs:679-681); a
  `!kind` outcome doesn't read it.
- The time: about 64 000 inputs took 16 to 30 minutes; the added halting steps make that an estimate.
