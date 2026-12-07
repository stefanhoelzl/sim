# Feature 4: the UNPREDICTABLE table against silicon

Status: agreed by the human (2026-12-07); the design read's findings and the human's decisions on them are folded in.
Milestone: [hw-oracle](README.md).

## Goal
The ISA vectors hold every UNPREDICTABLE value class of every field, the cases that depend on the place in an IT
block, every should-be field at its other value, and the store-exclusive of capture-queue item 10, each with the
board's outcome; the simulator's UNPREDICTABLE table matches silicon. Done when the new rows are recorded on the
board, `record --verify` finds no difference, the ISA tests pass, `./x gate` passes, and capture-queue items 4, 5, and
10 are marked answered in specs/hardware/capture-queue.md.

## Today
- A plan keeps only words that stand: `Plan::new` builds with `cases::stands`, "not UNPREDICTABLE at its place"
  (crates/sim-vectors/src/cases.rs:114-116); `Plan::with_standing` takes another predicate (plan.rs:194-195).
  `Rows::of` (inputs.rs:23-31) builds the pairwise design, the triples, and the other rows, and `expect` accepts only
  inputs that are rows of `Plan::new` (expect.rs:86-88, 142-157).
- Own-value types keep only the values the decoder accepts (plan/choose.rs:241-246; plan/tree.rs:262-265), so no
  rejected SYSm, no IT firstcond 1111, and no forbidden MSR mask is ever chosen; the combinations are probed outside
  IT blocks only (choose.rs:304-318).
- The should-be fields are 3a's `ShouldBe<V>` fields (crates/sim-isa-armv8m/src/fields.rs); the M33 resolves each
  UNPREDICTABLE case by its table (crates/sim-model-cortex-m/src/unpredictable.rs:8-49), `Encoding` covering R13 and
  R15, SYSm, firstcond, and SP in a list as one case.
- The runner sets an Exclusive monitor with a load-exclusive of the input's size at its address (vectors-runner
  hw.rs:69-81, 256-266), which faults at a misaligned address; the M33 keeps one reservation for the whole address
  space (FAILED_APPROACHES.md:199-202).
- The oracle routes WFI, BKPT, CPSID, and some MSRs by masks that compare should-be bits
  (hardware/fw/host/vectors-oracle/src/record.rs:47-81).

## The rows
- **A row list of its own**, `Rows::unpredictable`, which `inputs` and `expect` both build: per encoding, a plan with
  the predicate "UNPREDICTABLE at its place" whose own-value types keep every value the tables find for the encoding,
  rejected ones included; from its combinations, one row per field and per UNPREDICTABLE class of that field, the
  field pinned (`chosen_row`, plan/tree.rs:539), accepted only where the same word with that field at a standing
  class stands, so the class is the field's own. Conditions that join fields (Rt = Rn with writeback, RdLo = RdHi)
  give a row each, pinned on the later field. Foreign words stay out (`cases::foreign`). The values the decoder
  rejects are one class, reserved, with a row per value; where the privilege matters to a value, a row per place
  (its neighbour's facts and its other fields of values of their own: MSR of `mask` 00 to MSP, to `BASEPRI_MAX`,
  and to the APSR, of `SYSm` 8 with `mask` 01 and 11).
- **Privilege.** Where the privilege changes what a row's word does, or what its neighbour does (the word with the
  field at the first other of its choices that executes), the row runs privileged with the registers it reads all
  ones, so that a write shows, and again unprivileged (`-unprivileged`).
- **The IT-block cases.** Each UNPREDICTABLE row also last in an IT block with a failing condition, so the board tells
  UNDEFINED after the condition test from UNDEFINED before it; and rows for the cases that only an IT block shows: a
  pc write not last, B T1, CBZ, CPS, IT, the barriers, and an unshifted MOV inside a block (unpredictable.rs:31-49).
- **Should-be fields.** Per encoding, one row per `ShouldBe<V>` field at its other value, and for a field of more than
  one bit, one per bit flipped alone; the other fields at a standing value; only words the tables find for the
  encoding.
- **Item 10.** STREX misaligned by 1, 2, and 3 and STREXH by 1 and 3, with the monitor `<that address>:1`, which the
  runner sets with an LDREXB (the human, 2026-12-07): the store-exclusive's alignment checked against an open
  reservation. No format or runner change.
- **Addresses.** A forbidden base or index of SP or the pc gets a value that keeps the access inside the data window,
  so the MPU guard doesn't fail the row; a row that still escapes comes back to the human with its id.
- **Ids** `unpredictable-<field>-<class>[-<other>-<value>][-it|-unprivileged]`, `should-be-<field>[-<bit>]`,
  `it-<case>`; the rows join their encoding's class file, after its others. About 4 000 to 5 000 new inputs (the
  design read's estimate); above 10 000, the count goes to the human.

## The oracle
`route()` moves into sim-vectors-format, which both workspaces use, with the masks of DDI0553 rB.z's encodings: CPS
`h & 0xFFF0 == 0xB670`; MSR hw1 `& 0xFFE0`, hw2 ignoring bits 13 and 9:8 and the mask bits 11:10; WFI hw1
`& 0xFFF0 == 0xF3A0`. A unit test in sim-vectors reads the committed inputs of the `wfi`, `bkpt`, `cps`, and
`msr-register` classes and finds each row on the route its instruction takes, the expected route from the class and
its fields (CPS's im, SYSm, the IT condition), not from `route()`.

## The simulator
Where the board differs on a new row, the M33's UNPREDICTABLE table or the decode changes, each citing the board's
results file and the M33 TRM where it speaks (100230 r1p0-08 Appendix C), as the `nocp` change did. Where silicon
splits a case the table resolves as one (`Encoding`: R13 and R15, SYSm, firstcond, SP in a list), a new case and its
resolution enter sim-isa-armv8m and sim-model-cortex-m, crate interfaces, reported in the diff read (the human,
2026-12-07). A change beyond the UNPREDICTABLE table or the decoder comes back to the human.

## Tests that decide "done"
- Oracle tests: the board's outcomes of the new rows, and the ISA tests on them.
- Unit tests (sim-vectors), their expected classes cited from DDI0553 rB.z (SYSm and the MSR mask §C2.4.125-126, IT
  §C2.4.66 p.644, CPS §C2.4.43 p.606), not from the decoder that picks the rows: the forbidden rows of an IT, an MRS,
  an MSR, a register-restricted store, a bitfield, a joint condition (Rt = Rn with writeback, RdLo = RdHi); the IT-block
  rows; the should-be rows of a hint and LDM T2; the item-10 rows; no standing or foreign word among them; unique ids;
  `expect` accepting them.
- The route test above; the capture-queue marks.
- Tests others wrote that change, handed over by the lead (AGENTS.md rule 3): inputs/tests.rs:21-33, the expect tests
  that pin the accepted rows, the route tests of vectors-oracle; stale docs:
  crates/sim-isa-armv8m/tests/isa/main.rs:21-22, tests/vectors/README.md's rows text.

## Public API
None: the new rows are inputs, results, and expected lines in today's format, under new row names.

## Risks
- An UNPREDICTABLE word may hang the core or leave the runner's state; the oracle's lost-run and reset paths take
  it, and a row that fails `record` comes back to the human with its id.
- UnalignedPcLoad and the misaligned LDRD (literal) stay untested (backlog).
