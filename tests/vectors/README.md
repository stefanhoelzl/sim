# ISA vectors

Single-instruction regression vectors for the Thumb front-end (the ISA tests, specs/architecture/testing.md).
Each vector is one T32 instruction (Armv8-M Mainline + DSP; FP later) run from a given state; every stored
outcome was produced identically by **both** oracles, Unicorn and QEMU 11.

Protected path: add-only. New vectors go into new files (`./x vectors gen ... --out <new file>`), stored files
are never edited.

## Layout

| Path | Content |
|---|---|
| `thumb/<class>.json`, `thumb/<class>-seed<N>.json` | agreeing vectors of one encoding class; `<class>.json` is the first generator run, `-seed<N>` files are additional runs of the same class with another seed (add-only, like every vector file) |
| `disagreements/<id>.json` | cases where the oracles disagree (shrunk), one file each |
| `hw-capture-queue/<class>-seed<N>.jsonl` | one file per generator run and class (only if it recorded new disagreements), one line per disagreement: input for a hardware golden capture; never appended to, `gen` refuses to overwrite it |

## File format (`thumb/*.json`, format 1)

SingleStepTests style: a header plus a list of tests, one test per line.

```json
{"format":1,"class":"dp_imm","isa":"armv8m.main+dsp","seed":1,"oracles":["unicorn","qemu"],"tests":[
{"name":"dp_imm/0000 ADD_imm_T3 f102 0301","encoding":"ADD_imm_T3","insn":"f102 0301",
 "initial":{"regs":[...16...],"xpsr":16777216,"mem":[{"addr":270565376,"data":"78563412"}],
  "exclusive":{"addr":270565376,"size":4}},
 "outcome":{"final":{"regs":[...16...],"xpsr":2164260864,"writes":[{"addr":270565376,"data":"00"}]}}}
]}
```

Test fields:
- `name`: `<class>/<index> <encoding> <insn>`; `encoding`: name of the encoding in the generator table
  (crates/sim-harness/src/l1/classes.rs, ARM ARM encoding names, e.g. `LDR_imm_T4`).
- `insn`: instruction halfwords in hex, first halfword first (`"4408"`, `"f102 0301"`). In memory each halfword
  is little-endian, the first one at the lower address.
- `initial` (state before the instruction):
  - `regs`: r0-r15 as unsigned integers; `regs[15]` is the address of the instruction (halfword aligned).
  - `xpsr`: N Z C V Q = bits 31..27, IT[1:0] = bits 26:25, T = bit 24 (always 1), GE[3:0] = bits 19:16,
    IT[7:2] = bits 15:10, IPSR = 0.
  - `mem` (optional): memory blocks `{addr, data}` (`data` = hex bytes from `addr` upwards). They contain every
    byte the instruction reads or writes (widened to aligned words). Memory outside the blocks is not part of
    the test; the oracles hold it at zero. The instruction bytes are written at `regs[15]` after the blocks
    (a block overlapping the instruction already contains its bytes).
  - `exclusive` (optional): the local exclusive monitor is in Exclusive Access state for `{addr, size}`
    (as after `LDREX{B,H}` of that address and size). Absent = Open Access.
- `outcome`: either
  - `{"final": {"regs", "xpsr", "writes"}}`: the instruction completed. `regs[15]` is the next PC (branch
    target or `pc + size`); `writes` (optional) lists the bytes inside the initial blocks whose value changed,
    as runs `{addr, data}`. A store of an unchanged value is not visible.
  - `{"exception": kind}`: the instruction raised an exception. The state after exception entry is not
    compared. Kinds: `undef_instr`, `inv_state`, `inv_pc`, `no_cp`, `unaligned`, `div_by_zero`,
    `stack_overflow` (usage faults), `bus_fault`, `mem_manage`, `secure_fault`, `svc`, `bkpt`,
    `{"other": "..."}`.

Fixed context (not stored): Secure state, Thread mode, privileged, MSP selected, no FP context, CCR at reset
(`UNALIGN_TRP` = `DIV_0_TRP` = 0), no MPU/SAU regions. Memory map (shared by both oracles, inside the Secure
alias of the AN505 SSRAM): code window `0x1010_0000+128K`, data window `0x1020_0000+64K`, stack window
`0x1030_0000+4K`; see `l1::oracle::layout`.

Format 2 (`"format":2`, add-only; specs/architecture/fp-and-stack-limit.md §9.1): a test's `initial` may carry
`fp` `{"s": [32 words] = S0-S31, "fpscr"}` and `fixed` `{cpacr, fpdscr, control_fpca (bool), msplim, psplim}`,
all optional; unknown `fixed` fields are rejected. A `final` outcome carries `fp` exactly when `initial` had it
(exception outcomes carry no final state). Defaults: with `fp` present, CPACR = 0x00F0_0000 (CP10/CP11 full
access) and an active FP context (`control_fpca` = true: CONTROL.FPCA and, since the oracles run in Secure state,
CONTROL.SFPA, so the first FP instruction does not replace FPSCR by FPDSCR; `control_fpca` = false gives an
inactive context, so FPSCR := FPDSCR); without `fp` the format 1 context (CPACR 0, FPDSCR 0, FPCA 0, limits 0).
FPCCR at reset (ASPEN, LSPEN). Format 1 files stay valid; a format 1 file with `fp` or `fixed` in `initial`,
or `fp` in `final`, is rejected. Oracles: QEMU sets CPACR and FPDSCR through the SCS, D0-D15 and FPSCR through GDB registers,
CONTROL/MSPLIM/PSPLIM by MSR; Unicorn sets S0-S31, FPSCR and the same MSRs but cannot set CPACR or FPDSCR, so
vectors that need them come from QEMU alone. CCR.STKOFHFNMIGN is not a field: QEMU 11 has it RAZ/WI and Unicorn
has no SCS (probe specs/archive/reviews/2026-10-30-fp-p0-probes.md at 922dd838).

Consuming a vector (front-end / IR evaluator tests): set r0-r15 and xPSR, load `mem` then `insn` at PC, set the
monitor, execute exactly one instruction, compare registers, xPSR and the changed bytes of the blocks (or the
exception kind).

## Disagreement records (`disagreements/*.json`, `hw-capture-queue/*.jsonl`)

`{"id", "class", "encoding", "insn", "initial", "outcomes": {"qemu": outcome, "unicorn": outcome}}`, with
`initial` shrunk: operand registers and APSR/GE flags are simplified while the disagreement persists
(registers that hold addresses are kept). The queue line is
`{"id", "class", "encoding", "insn", "file", "reason"}`. A human captures the case on U5 silicon; the capture
decides the expected outcome.

## Generator (`./x vectors gen --class <name|a,b|all> --count N --seed S [--out FILE] [--records N]`)

- Per class, encodings are picked uniformly; field values are random bits, rejected until the encoding's
  validity rule accepts them.
- Operands: r0-r12 and LR are edge-biased (0, 1, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFF, byte/halfword
  boundaries, edges ± 1..5, small values, uniform random); NZCVQ and GE random (carry-in variations);
  base registers point into the data window (90 % word-aligned), index registers are small (incl. negative),
  branch-target registers point into the code window (90 % with the Thumb bit). SP is a word-aligned stack
  address, PC a random halfword in the code window. RNG: `SplitMix64(seed ^ fnv1a(class))`.
- Memory: the instruction first runs on Unicorn with random probe windows around PC (±4 KiB), the data
  area (±9 KiB) and SP (±4 KiB); the bytes it touched become the vector's blocks. Candidates touching memory
  outside the windows are dropped ("rejected"), and so are candidates on which the oracles agree on a bus,
  memory-management or secure fault: those depend on the oracle platform's memory map, not on the
  instruction (the model tests cover them).
- **UNPREDICTABLE rule**: every encoding has a validity predicate that rejects what the Armv8-M ARM marks
  UNPREDICTABLE / CONSTRAINED UNPREDICTABLE (crates/sim-cortex-m/spec/ref/instruction-set.md §3): SP/PC where not allowed
  (`BadReg`), `RdHi == RdLo`, `Rt == Rt2`, writeback into a transferred register, LDM/STM with too few
  registers or the base in the list with writeback, `P == M == 1`, inconsistent duplicated register fields
  (CLZ/REV/RBIT), replicated modified immediates with a zero byte, `lsb + width > 32`, `msb < lsb`, invalid IT
  masks/conditions, MSR mask 00, reserved SYSm values. Field values that decode as another instruction are
  left to that instruction's encoding. Should-be bits always hold their required value. ITSTATE is non-zero
  only in the `it` class (any position, or last position for branches).
- Exclusives: the monitor is set (70 %) only to exactly the store's address and size, because both oracles
  tag the monitor with address and value while the M33 does not (TRM C.9); the open-monitor case is
  generated too.
- Shrinking: on disagreement, operand registers are replaced by simpler values (fewer set bits, then smaller)
  and flags are cleared while the disagreement persists. At most `--records` (default 2) disagreements per
  encoding and run are shrunk and recorded; all are counted.

`./x vectors check` re-runs every stored vector on both oracles and reports the first mismatch per file (oracle
regression, e.g. after an oracle version bump).

## Oracles

- **Unicorn 2.1.3** (`oracle-unicorn`, GPLv2, QEMU 5.0 core): `UC_MODE_THUMB | UC_MODE_MCLASS`, CPU model
  Cortex-M33. One instruction = `emu_start(pc, until = pc + size, count = 1)`; the `until` address is needed
  because Unicorn's instruction count does not stop inside IT blocks. Exceptions are intercepted by the
  interrupt hook (not delivered). Unicorn reports a fault of the *next* instruction (INVSTATE after `BX` to
  an even address, unmapped fetch after a branch) as part of the run; the adapter attributes an exception to
  the instruction only if PC did not move (SVC excepted). With all memory mapped and no MPU, a data abort
  can only be an alignment fault and is reported as `unaligned`.
- **QEMU 11.1.2** (`qemu-system-arm -M mps2-an505`, Cortex-M33), driven through its **gdbstub** over a
  private Unix socket, chosen over a bare-metal stub with semihosting because the debugger sets every
  register (incl. xPSR with ITSTATE) and memory directly and single-steps exactly one instruction: no guest
  code loads state, no register is clobbered, nothing in a stub can mask a fault. A fault is detected by
  exception entry (IPSR != 0 after the step, handlers are `b .` loops) and classified from CFSR/HFSR/SFSR;
  then `monitor system_reset` (RAM is preserved) returns to Thread mode. Memory written by a step (blocks and
  the exception stack frame area) is zeroed before the next one.
- Both adapters establish the exclusive monitor with a prelude instruction at `0x1000_8000` (`CLREX`, or
  `LDREX{B,H} r0, [r0]`) before setting the registers.
- Both oracles derive from QEMU, so agreement is evidence, not proof; disagreements and the M33-specific
  behavior listed in crates/sim-cortex-m/spec/ref/instruction-set.md §3 are settled by hardware captures.

### Known disagreements (Unicorn = QEMU 5)

- SP[1:0] are written as given by `MOV SP, Rm`, `ADD/SUB SP` and base writeback to SP (M33 and QEMU 11:
  RAZ/WI).
- No alignment check for LDRD/STRD, LDM/STM/PUSH/POP and LDA/STL (M33 and QEMU 11: UNALIGNED usage fault).
