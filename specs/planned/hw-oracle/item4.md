# Feature 3: item 4 and item 10

Status: proposed.
Milestone: [hw-oracle](README.md).

## Goal
The ISA vectors hold the CONSTRAINED UNPREDICTABLE encodings of capture-queue item 4 and the store-exclusive of item
10, each with the board's outcome, and the simulator matches them. Done when the new rows are recorded on the board,
`record --verify` finds no difference, the ISA tests pass, `./x gate` passes, and items 4, 5, and 10 are marked
answered in specs/hardware/capture-queue.md.

## What the vectors lack today
- The plan generates no UNPREDICTABLE value: a rule's function forbids it (crates/sim-vectors/src/rules.rs:15-20).
  So no IT has firstcond 1111 (`FIRSTCOND`, rules/table.rs:109-111, 1003-1009), no MRS or MSR has a SYSm outside
  the 16 the rules allow (`SYSM`, table.rs:113-115, 816-826), and no word sets a should-be bit to its other value: a
  pattern writes `(0)` and `(1)` at their value (rules.rs:11-13).
- The decode tables mark the should-be bits as fields of their own, `z1` to `z3` (for example
  crates/sim-isa-armv8m/src/descriptions/hints.rs:55-57, 83 uses), which the decoder ignores; the M33 resolves a
  word the decoder calls UNPREDICTABLE as UNDEFINSTR after its condition test
  (crates/sim-model-cortex-m/src/unpredictable.rs:15-18).
- CP0 to CP7 are in the `nocp` class already, and feature 2 settled them.
- Item 10's case, a misaligned STREX with the monitor in Exclusive state for its address, isn't an input: the three
  misaligned STREX rows have the monitor in Open Access (inputs/strex.txt:139-141), and give UNALIGNED.

## The rows
- A plan column "UNPREDICTABLE value", beside the plan's others: for IT, firstcond 1111 with each mask of one to
  four bits; for MRS and MSR, every SYSm the rules forbid (240 values each); for every encoding with should-be
  fields in the decode tables, one row per such field with the field at its other value. The rows of a value the
  plan forbids are kept apart from the plan's rule checks: their outcome is the board's, and no rule claims it.
- STREX, STREXB, and STREXH: rows misaligned by 1, 2, and 3 with the monitor in Exclusive state for that address and
  size, the case's monitor field set.
- Inputs grow by about 1 000 rows (the author counts them in the note's place before building).

## The oracle
- `route()` (hardware/fw/host/vectors-oracle/src/record.rs:47-81) recognizes WFI, BKPT, CPSID, and the MSRs by
  their encodings with the should-be fields masked, as the decode tables give them, so a WFI with a should-be bit
  flipped still takes the WFI route and --verify can't miss it.

## The simulator
Where the board differs from the simulator on the new rows, the model changes, each citing the board's results file
and the TRM where it speaks (100230 r1p0-08 Appendix C, the M33's UNPREDICTABLE behavior), as the `nocp` change did.
A difference that needs more than a resolution in the UNPREDICTABLE table or a decode change comes back to the human.

## Public API
None changes: the new rows are inputs, results, and expected lines in today's format.

## Tests that decide "done"
- Oracle tests: the board's outcomes of the new rows, and the ISA tests on them.
- Unit tests (sim-vectors): the plan makes the rows above, and only those, for an IT, an MRS, an MSR, a hint with
  should-be fields, and a STREX; `route()` routes a WFI with each should-be field flipped to the WFI route.

## Risks
- An UNPREDICTABLE word may hang the core or leave the runner's state; the oracle's lost-run and reset paths take
  it, and a row that fails `record` comes back to the human with its id.
- "Open monitor" means Open Access in the plan (`Monitor::Open`, rules.rs:241-243) but Exclusive state in the
  milestone's text; this note says "Exclusive state", and the milestone's text follows.
