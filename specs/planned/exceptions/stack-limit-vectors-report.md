# Report: the stack-limit vectors on the board

Status: feature 4 of [exceptions](README.md), design note [stack-limit-vectors.md](stack-limit-vectors.md). The human
ran `record --verify` and `expect --class all` on the NUCLEO-U575ZI-Q; the results and the expected outcomes are in.

## Summary
- **The input line** is `key=value` fields against one default state (`sim_vectors_format::DEFAULT`, with `MARKERS`
  moved there); the hash of an input is FNV-1a of its full line, every key written, so it is the filled state's.
- **The limits** are in the state and the outcome (`msplim=`, `psplim=`); a case with a limit other than 0 takes the
  debugger's halting step, which writes them before the step, reads them after it, and sets them to 0 before the NMI,
  each write only where a limit isn't 0, since they are 0 at the BKPT.
- **The limit column:** 32 encodings of 22 classes have it, 366 rows, 18 levels named as never; every other input keeps
  its id and its state ([the rows](#the-rows)).
- **The board's runs** are in: `record --verify` on every input, then on the 2 446 inputs the diff read's fixes
  changed (99 limit rows of 9 classes, and by the SEE of `Rn` 1111 the inputs of 21 classes), every run twice, no
  failure, in 134.8 s; `expect --class all` of 68 513 cases. Of the 366 limit rows, 174 raise STKOF and 192 complete
  ([the checks](#the-checks)).
- **A model fix the second run showed:** PLD (register) of `Rm` 15 raises UNDEFINSTR and PLDW (register) of `Rm` 13
  executes, which the first run's rows hid; a PLD's index of 13 or 15 is UNPREDICTABLE in decoding now, so two
  pld-pldw-register rows (`T1 unpredictable-Rm-pc`, `-it`) changed their base and wait for the board.

## The rows
Each level but the reset value (`at`, `above`, `between`, `both`) with each of SPSEL's levels (`msp`, `psp`, `same`):
a row `limit-<level>-<stack>` after the encoding's others, the first design row whose word stands, writes a stack, has
an effect, moves SP (a decrement by 8 at least, so that `above` lies at or below SP), and holds the level. MSR
(register) has these rows once for each stack it writes, each from the design rows whose `SYSm` names that stack: to
MSP named as above, to PSP `limit-<level>-<stack>-to-psp` after them (the human, after the mutation run). The 18
nevers are `between`, which only an increment holds: SUB (SP minus immediate) T1 and T3, LDMDB T1, STMDB T1 and T2,
and STRD (immediate) T1, whose design rows write SP back downwards only. SUB (SP minus immediate) T2 holds `between`
with a subtraction that wraps past 0, a raw increment.

The plan's value written equals the translator's on every row that completes (`plan::limits::tests`). The forms are
those of the decoder's facts: besides the note's list, ADD (SP plus register) T1 and MOV (register) T3, which
write SP; LDRT with Rt 13 is UNPREDICTABLE [DDI0553 rB.z §C2.4.102 p.712], and its words with `Rn` 1111 are LDR
(literal) T2's ([the SEE](#the-see-of-rn-1111)); LDR (immediate) T2 and LDR (literal) T1 can't, their Rt being 3 bits.

## The checks
`./x gate` on b0206bc05 (feature 4's branch, squashed as 6ae1a3ffd) passes: `gate pass 328 s`, coverage at 100 % in both workspaces, neither the coverage timeout
of `strd_immediate` nor a port-error test of vectors-oracle hit; `./x check` passes. Earlier, `./x check` on the machine at a load of 29 aborted once
on `undefined::second::t32` and once on an engine test's 300 ms of CPU, both untouched by this feature.

## The SEE of Rn 1111
LDRT, LDRBT, LDRHT, LDRSBT, and LDRSHT decoded `Rn` 1111 as the literal form of their width themselves, and the decode
tables gave those words to them, their pattern fixing more bits than the literal form's; so the plan, which takes a
word where the tables find its encoding, and the vectors' `stands`, which asks only the translator's verdict, both kept
them. A pattern now names a SEE, a field value whose words are another encoding's (`Pattern::see`, the `encoding`
attribute's `Rn: Base<4>[4] != 0b1111`), and the tables give those words to the next pattern that matches them; of a
32-bit pattern the SEE lies in the first halfword. The encodings that decoded another encoding's words themselves take
it, each at `Rn` 1111, the literal form: the unprivileged loads, the register forms of LDR, LDRB, LDRH, LDRSB, and
LDRSH, the immediate and register forms of PLD, PLDW, and PLI, and the reserved hints of their shapes. The SEE
clauses the tables resolve by their most fixed bits stay so (a SEE of a more specific pattern, as LDR (immediate)'s
`Rn` 1111 of LDR (literal)), and so do those of instructions not described, which decode as UNDEFINED (B's `cond`
1110 and 1111, IT's `mask` 0000, MOV (register) T2's `op` 11, LDRD's and STRD's P and W 0). The decode cost holds:
`./x bench`'s windows are unchanged, `+0.00 %` each.

## Departures from the note
- The debugger writes the limits before the step only where they aren't 0, and clears them after it only where it read
  them other than 0, where the note says every halting step: they are 0 at the BKPT, since a reset, each step, and the
  runner's NMI and fault entry clear them (vectors-runner's hw.rs, `nmi_collect` and `fault_entry`).
- The limit's levels are rows of their own with each of SPSEL's levels, not a column of the covering design with pairs
  against every other column: a level's holding depends on the value written, which the design's levels don't fix, so a
  design row could claim a pair it doesn't show. The design's rows and their names stay, and `expected/` doesn't
  renumber; the new rows are added.
- R13 has no key of the line (the human, after the board's run): the reader derives it from CONTROL.SPSEL, MSP, and PSP.
  The full line the hash takes still names it, and every hash of `results/` matched the regenerated inputs: `expect
  --class all` took every result without a new `record`, and wrote `expected/` byte for byte again.

## The drafts
Uncommitted, for the human to agree, each the new line or the limits in another author's test or a protected path:
- `tests/vectors/inputs/`: every file in the new line, regenerated by `./x vectors inputs --class all`; every case but
  the 378 new rows keeps its id and its state, checked by converting the old lines.
- `tests/vectors/README.md`: the new line, its defaults, the hash, the limits, the limit column, and the debugger's
  step; `tests/vectors/thumb/stkof.json` deleted, the README's row of the legacy files the FP ones only.
- `crates/sim-isa-armv8m/tests/isa/main.rs`: the limits set and compared, the `!stack_overflow` rows skipped with
  feature 5 as the reason and a test of it, `stkof.json` out of the skipped files, its example lines in the new form.
- `crates/sim-vectors-format/src/format/{tests,files/tests,route/tests}.rs`: the state's limits, the lines in the new
  form, the hash of the full line, the reader's new rejections, and the route of a limit other than 0.
- `hardware/fw/host/vectors-oracle/src/tests.rs`: the lines in the new form, `Step` in place of the careful flag, the
  fake's read of a written register, the debugger's words with the limits, and a test of the limits' write, read, and
  clear.
- `crates/sim-vectors/src/{cli,expect,items}/tests.rs`: the outcome's limits, and the committed words read by the
  format's reader.
