# Feature 4: the UNPREDICTABLE table against silicon

Status: agreed by the human (2026-12-07); rewritten on feature 3's plan from the decoder.
Milestone: [hw-oracle](README.md).

## Goal
The ISA vectors hold every UNPREDICTABLE value class of every field and every should-be field at its other value,
and the store-exclusive of capture-queue item 10, each with the board's outcome; the simulator's UNPREDICTABLE table
matches silicon. Done when the new rows are recorded on the board, `record --verify` finds no difference, the ISA
tests pass, `./x gate` passes, and capture-queue items 4, 5, and 10 are marked answered in
specs/hardware/capture-queue.md.

## Today
- A plan keeps only words that stand: `Plan::new` builds with `cases::stands`, "not UNPREDICTABLE at its place"
  (crates/sim-vectors/src/cases.rs:114-116), and `Plan::with_standing` takes another predicate (plan.rs:155, 188-191).
- A field's test values are its type's; own-value types list every value and keep those the decoder accepts given
  the earlier fields; the UNPREDICTABLE edges come from probing the verdict (plan-from-decoder.md, "The design").
- The should-be fields are 3a's `ShouldBe<V>` fields of `Encoding::fields()`, their value per bit
  (crates/sim-isa-armv8m/src/fields.rs); the decoder ignores them but in PLD (literal), LDM T2, LDMDB, STM T2, and
  STMDB, which read them (`ShouldBe::holds`).
- The simulator resolves each UNPREDICTABLE case by the M33's table (crates/sim-model-cortex-m/src/unpredictable.rs).
- Item 10's case, a misaligned STREX with the monitor in Exclusive state for its address, isn't an input: the
  misaligned STREX rows have the monitor in Open Access (inputs/strex.txt) and give UNALIGNED.
- The oracle routes WFI, BKPT, CPSID, and some MSRs by exact words
  (hardware/fw/host/vectors-oracle/src/record.rs:47-81), so a WFI with a should-be bit flipped would be stepped and
  retire.

## The rows
- **Forbidden values.** Per encoding, a plan built with the predicate "UNPREDICTABLE at its place"
  (`Plan::with_standing`), whose columns are the fields one at a time: for each field, one row per class of its type's
  values that makes the word UNPREDICTABLE, the other fields at a value where the word stands; not every
  combination. MRS and MSR get every SYSm the decoder rejects, IT the firstcond 1111.
- **Should-be fields.** Per encoding, one row per `ShouldBe<V>` field at its other value (all bits flipped), the other
  fields at a standing value; where a field has more than one bit, also one row per bit flipped alone.
- **Item 10.** STREX, STREXB, and STREXH misaligned by 1, 2, and 3, with the monitor in Exclusive state for that
  address and size.
- **Ids** name the field and class: `unpredictable-<field>-<class>`, `should-be-<field>[-<bit>]`. The rows join their
  encoding's class file, after its others.
- **Size.** The author counts the rows before recording; above 10 000 new inputs, the count goes to the human.

## The oracle
`route()` recognizes WFI, BKPT, CPSID, and the MSRs with their should-be bits masked (DDI0553 rB.z's encodings of
each). A unit test of vectors-oracle reads the committed inputs of the `wfi`, `bkpt`, `cps`, and `msr-register`
classes and finds each row on the route its instruction takes, so the masks and the inputs can't drift apart.

## The simulator
Where the board differs on a new row, the M33's UNPREDICTABLE table or the decode changes, each citing the board's
results file and the M33 TRM where it speaks (100230 r1p0-08 Appendix C), as the `nocp` change did. A difference that
needs more than a table entry or a decode change comes back to the human.

## Tests that decide "done"
- Oracle tests: the board's outcomes of the new rows, and the ISA tests on them.
- Unit tests (sim-vectors): the forbidden-value plan makes one row per UNPREDICTABLE class for an IT, an MRS, an
  MSR, a register-restricted store, and a bitfield; the should-be rows for a hint and LDM T2; the item-10 rows.
- The route test above; the capture-queue marks.

## Public API
None: the new rows are inputs, results, and expected lines in today's format, under new row names.

## Risks
- An UNPREDICTABLE word may hang the core or leave the runner's state; the oracle's lost-run and reset paths take
  it, and a row that fails `record` comes back to the human with its id.
- A should-be field whose other value the decoder reads (`ShouldBe::holds`) changes the instruction; its rows test that
  reading against silicon.
