# Feature 4: the UNPREDICTABLE table against silicon

Status: proposed; built on feature 3's plan from the decoder, and its note follows that plan's design.
Milestone: [hw-oracle](README.md).

## Goal
The ISA vectors hold every UNPREDICTABLE value class of every field and every should-be field at its other value,
and the store-exclusive of capture-queue item 10, each with the board's outcome; the simulator's UNPREDICTABLE table
matches silicon. Done when the new rows are recorded on the board, `record --verify` finds no difference, the ISA
tests pass, `./x gate` passes, and items 4, 5, and 10 are marked answered in specs/hardware/capture-queue.md.

## What the vectors lack today
- The plan generates no UNPREDICTABLE value: a rule's function forbids it (crates/sim-vectors/src/rules.rs:15-20).
  So no IT has firstcond 1111 (`FIRSTCOND`, rules/table.rs:109-111, 1003-1009), no MRS or MSR has a SYSm outside
  the 16 the rules allow (`SYSM`, table.rs:113-115, 816-826), no register field takes a value that makes its
  encoding UNPREDICTABLE, and no word sets a should-be bit to its other value: a pattern writes `(0)` and `(1)` at
  their value (rules.rs:11-13).
- The decode tables mark the should-be bits as fields of their own, `z1` to `z3` (for example
  crates/sim-isa-armv8m/src/descriptions/hints.rs:55-57, 83 uses), which the decoder ignores; the M33 resolves a
  word the decoder calls UNPREDICTABLE as UNDEFINSTR after its condition test
  (crates/sim-model-cortex-m/src/unpredictable.rs:15-18), with the cases of the M33 TRM in that table.
- CP0 to CP7 are in the `nocp` class already, and feature 2 settled them.
- Item 10's case, a misaligned STREX with the monitor in Exclusive state for its address, isn't an input: the three
  misaligned STREX rows have the monitor in Open Access (inputs/strex.txt:139-141), and give UNALIGNED.

## The rows
- One row per UNPREDICTABLE value class of each field of each encoding (for example Rn = 15, Rd = 13, firstcond
  1111, a SYSm outside the allowed ones), not every combination; for MRS and MSR every SYSm the decode forbids.
- For every encoding with should-be fields, one row per field at its other value, the fields from the decode tables.
- STREX, STREXB, and STREXH misaligned by 1, 2, and 3 with the monitor in Exclusive state for that address and size.
- The author counts the rows before building; above about 10 000 new inputs, the count goes back to the human.

## The oracle
`route()` (hardware/fw/host/vectors-oracle/src/record.rs:47-81) recognizes WFI, BKPT, CPSID, and the MSRs by their
encodings with the should-be fields masked, so a WFI with a should-be bit flipped still takes the WFI route.

## The simulator
Where the board differs on the new rows, the UNPREDICTABLE table or the decode changes, each citing the board's
results file and the M33 TRM where it speaks (100230 r1p0-08 Appendix C), as the `nocp` change did. A difference that
needs more comes back to the human.

## Public API
None changes: the new rows are inputs, results, and expected lines in today's format.

## Risks
- An UNPREDICTABLE word may hang the core or leave the runner's state; the oracle's lost-run and reset paths take
  it, and a row that fails `record` comes back to the human with its id.
