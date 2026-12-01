# ISA vectors

Single-instruction regression vectors of the Armv8-M instruction set (the ISA tests, specs/architecture/testing.md).
Each vector is one T32 instruction (Armv8-M Mainline with the DSP extension) run from a given state; every stored
outcome was produced identically by **both** oracles, Unicorn and QEMU 11, except where a rule of the generator sets
it from DDI0553 (`ruled`, BKPT's): one oracle gives it, the other's outcome is in the vector and recorded as a
disagreement.

Protected path: add-only, except a regeneration the human decides (the integer vectors, vectors-and-speed feature
3; BKPT's, in place, vectors-and-speed feature 4). New vectors go into new files (`./x vectors gen ... --out <new
file>`, or another seed); `gen` never overwrites a file.

## Layout

| Path | Content |
|---|---|
| `thumb/<class>.json` | format 3: the agreeing vectors of one class, a described instruction (`add-immediate.json` for `ADD (immediate)`) or `undefined`; the generator writes them |
| `thumb/fp_*.json`, `thumb/stkof.json` | format 2: the vectors of the FP and stack-limit classes of the legacy generator, kept until a feature that describes those instructions regenerates them |
| `disagreements/<id>.json` | the cases where the oracles disagree (shrunk), one file each |
| `hw-capture-queue/<class>-seed<N>.jsonl` | one file per generator run and class with new disagreements, a line per disagreement: input for a hardware capture; never appended to, `gen` refuses to overwrite it |

The records and queue files of the legacy generator (`<class>` with `_`) stay with their earlier state format.

## File format 3 (`thumb/<class>.json`)

SingleStepTests style: a header, then one vector per line.

```json
{"format":3,"class":"ADD (immediate)","isa":"armv8m.main+dsp","seed":1,"oracles":["unicorn","qemu"],"tests":[
{"name":"add-immediate/0000 T3 f102 0301","encoding":"T3","insn":"f102 0301",
 "initial":{"regs":[...16...],"xpsr":16777216,"msp":271583232,"psp":271582208,"primask":0,"faultmask":0,
  "basepri":32,"control":1,"mem":[{"addr":270565376,"data":"78563412"}],"exclusive":{"addr":270565376,"size":4}},
 "outcome":{"final":{"regs":[...16...],"xpsr":2164260864,"msp":271583232,"psp":271582208,"primask":0,
  "faultmask":0,"basepri":32,"control":1,"writes":[{"addr":270565376,"data":"00"}]}}}
]}
```

- `name`: `<class file>/<index> <encoding> <insn>`; `encoding`: the encoding's name in the decode tables (`T3`), or
  `T16` and `T32` for an undefined word.
- `insn`: the halfwords in hex, the first first (`"4408"`, `"f102 0301"`); in memory each halfword is
  little-endian, the first at the lower address.
- `initial`, the state before the instruction:
  - `regs`: R0 to R15; R13 is the stack pointer CONTROL.SPSEL selects (the parser rejects a file where it isn't),
    R15 the instruction's address.
  - `xpsr`: N Z C V Q at bits 31:27, IT\[1:0\] at 26:25, T (always 1) at 24, GE\[3:0\] at 19:16, IT\[7:2\] at 15:10,
    IPSR 0.
  - `msp`, `psp`: both stack pointers, multiples of 4 in the stack window.
  - `primask`, `faultmask`: bit 0; 1 only in a case that completes without an exception.
  - `basepri`: bits 7:4 (4 priority bits); `control`: nPRIV (bit 0) and SPSEL (bit 1).
  - `mem` (optional): blocks `{addr, data}` (`data` in hex from `addr` upwards) with every byte the instruction
    reads or writes, widened to aligned words; the rest of the memory is zero. The instruction is written at R15
    after the blocks.
  - `exclusive` (optional): the local monitor in Exclusive Access state for `{addr, size}`, as after a
    load-exclusive of that address and size; absent, Open Access.
- `outcome`: either `{"final": {...}}`, the instruction completed: `regs` (R15 the next pc), `xpsr`, the special
  registers and stack pointers as in `initial`, and `writes` (optional), the changed bytes of the initial blocks as
  runs; or `{"exception": kind}`, the exception the instruction raised, before any escalation; the state after the
  exception entry isn't compared. Kinds: `undef_instr`, `inv_state`, `inv_pc`, `no_cp`, `unaligned`, `div_by_zero`,
  `stack_overflow`, `bus_fault`, `mem_manage`, `secure_fault`, `svc`, `bkpt`, `{"other": "..."}`.
- `ruled` (optional): `{"rule", "others": {oracle: outcome}}`, where a rule of the generator set `outcome` from
  DDI0553 because the oracles disagree: `rule` names it (`<instruction> <encoding>: <reason>`), `others` holds what
  each oracle that doesn't give `outcome` gave.

Fixed context (not stored): Thread mode, the event register set, MSPLIM and PSPLIM 0, no FP context, CCR at reset (`UNALIGN_TRP` and
`DIV_0_TRP` 0), no MPU or SAU regions. Memory map (both oracles, in the Secure alias of the AN505 SSRAM): code window
`0x1010_0000 + 128K`, data window `0x1020_0000 + 64K`, stack window `0x1030_0000 + 4K`, prelude at `0x1000_8000`
(`sim_vectors::oracle::layout`).

Consuming a vector: set R0 to R15, the xPSR, the special registers, and both stack pointers; load `mem`, then `insn`
at the pc; set the monitor; run exactly one instruction; compare the registers, the xPSR, the special registers, the
stack pointers, and the changed bytes of the blocks, or the exception's kind.

Formats 1 and 2, the legacy generator's, have no special registers and no stack pointers but R13 (privileged, on the
main stack, CONTROL 0); format 2 adds a state's FP registers and fixed context (specs/architecture/fp-and-stack-limit.md
§9.1 at 922dd838). This generator reads neither: `check` skips their files with a line each.

## Disagreement records (`disagreements/*.json`, `hw-capture-queue/*.jsonl`)

`{"id", "class", "encoding", "insn", "initial", "outcomes": {"qemu": outcome, "unicorn": outcome}}`, with `initial`
shrunk: the operand registers, the APSR and GE flags, and the special registers simplified while the oracles still
disagree (the registers that hold addresses are kept). The queue line is `{"id", "class", "encoding", "insn", "file",
"reason"}`. A human captures the case on U5 silicon; the capture decides the outcome.

## Generator (`./x vectors gen --class <slug|a,b|all> [--random N] [--seed S] [--root DIR] [--out FILE] [--records N]`)

`crates/sim-vectors` (the generator, the format, the QEMU oracle, the commands) and `crates/sim-vectors-unicorn`
(the Unicorn oracle and the binary, the GPL side apart); `./x vectors list` lists the classes.

- The classes are the decode tables' instructions (`Isa::INSTRUCTIONS`), and `undefined`, the words no encoding
  matches; `--class all` leaves out WFI (the human, 2026-11-30): no case completes on both oracles, since Unicorn
  completes WFI on its own and QEMU's PE sleeps unless an interrupt is pending, which needs an NVIC write Unicorn
  doesn't map.
- The generator's own rules (`sim_vectors::rules`), one per encoding and written from DDI0553 rB.z for a PE without
  the Security Extension and the FPU, give each encoding's fields and their value classes (a register: r0-r7,
  r8-r12, SP, LR, PC; a condition; a shift type with its amount; a modified immediate's forms; an immediate's 0, all
  ones, and another; a register list; a set of values such as SYSm), when a word is UNPREDICTABLE (anywhere, or in an
  IT block), when it writes the pc, the roles of its registers, and an outcome DDI0553 gives where the oracles
  disagree on every case. A test compares them with the translator's.
- A rule's outcome: BKPT's is `bkpt`, the HardFault with HFSR.DEBUGEVT it escalates to with halting debug and
  DebugMonitor off [DDI0553 rB.z §B13.4.1 RDVCR], which Unicorn gives and QEMU doesn't (a FORCED HardFault). Where
  the oracles disagree and one gives it, the case is a vector with that outcome and `ruled`, and a disagreement,
  counted and recorded as any other.
- Per encoding and position (outside an IT block, and 1 to 4 instructions of a block left), the cases are rows of
  field classes that cover every pair of two fields' classes, and `--random` (default 2) more in random classes; an
  undefined word's space gets 16 random words per position. A word is redrawn within its classes until the tables
  find this encoding for it and the rules let it stand there (a pc write only last in an IT block; no case of the
  Security Extension's instructions, such as BXNS, BLXNS, VLLDM, VLSTM).
- The state: R0 to R12 and LR edge-biased (0, 1, the sign bits, 0xFFFFFFFF, shift amounts 31 to 33, byte and
  halfword boundaries, these ± 1 to 5, small values, random bits); a base register in the data window (90 % word
  aligned), an index small, a branch target in the code window (90 % with the Thumb bit), a value written to SP a
  multiple of 4; the pc a halfword in the code window (a word for LDRD (literal)); ITSTATE one an IT instruction
  produces; NZCVQ and GE random; BASEPRI and CONTROL random within what this ISA keeps; a value MSR writes to
  CONTROL without its FPCA and SFPA bits. RNG: `SplitMix64(seed ^ fnv1a(class name))`.
- Memory: a case first runs on Unicorn without memory blocks; the bytes it touched, of random windows around the pc
  (±4 KiB), the data window (±9 KiB), and R13 (±4 KiB), become the vector's blocks. A case is dropped that touches
  memory outside the windows, that both oracles fault with a bus, memory-management, or secure fault (the oracles'
  memory map, not the instruction), or that loads the pc from an address that isn't a multiple of 4 (UNPREDICTABLE).
- PRIMASK and FAULTMASK: a case that completed with them 0 on both oracles runs again with them drawn (50 % each).
  QEMU aborts on a lockup (FAULTMASK with a fault) and escalates an SVC that PRIMASK masks.
- Exclusives: the monitor of a store-exclusive is set (70 %) only for its own address and size, because both oracles
  tag the monitor with both and the M33 with neither (FAILED_APPROACHES.md); CLREX and the load-exclusives get one
  anywhere in the data window or none.
- An unaligned STREX, STREXH, STLEX, or STLEXH whose condition passes raises UNALIGNED: the alignment check precedes
  the monitor's [DDI0553 rB.z §E2.1.125 p.1976, §B7.6 p.228]. Both oracles check the monitor first and complete, so
  the case isn't stored: `gen` lists it (`unexpected ..., not Exception(Unaligned)`; the human, 2026-12-01). The
  vectors stored before are overridden in the ISA tests (`OVERRIDES`). An unaligned load-exclusive raises UNALIGNED
  on both and is a vector.
- An undefined word must raise UNDEFINSTR, or NOCP in the coprocessor space: a word the oracles agree on anything
  else isn't stored, `gen` lists it (`unexpected ...`): an instruction the tables miss, or one the oracles decode
  where DDI0553 has none.
- Shrinking: on a disagreement, the operand registers are replaced by simpler values (fewer set bits, then smaller),
  the flags and special registers cleared, while the disagreement persists. At most `--records` (default 2)
  disagreements per encoding and run are shrunk and recorded; all are counted.

`./x vectors check` runs every stored vector of format 3 on both oracles and reports each oracle's first mismatch per
file (an oracle regression, after a version bump); it skips the files of formats 1 and 2 with a line each. An oracle
in a vector's `ruled.others` must give the outcome stored there, the others `outcome`.

## Oracles

- **Unicorn 2.1.3** (`sim-vectors-unicorn`, GPLv2, a QEMU 5.0 core): `UC_MODE_THUMB | UC_MODE_MCLASS`, the
  Cortex-M33 model. Each step restores the context saved after the engine's creation (privileged Thread mode; the
  register API leaves CONTROL's cached privilege stale), runs the prelude, writes the registers, and runs until the
  address after the instruction (the instruction count doesn't stop inside an IT block). Exceptions are caught by
  the interrupt hook, not delivered; Unicorn reports a fault of the *next* instruction too (INVSTATE after `BX` to an
  even address), so an exception counts only if the pc didn't move, SVC excepted. With all memory mapped and no MPU,
  a data abort is an alignment fault. The special registers are read in Handler mode, where Unicorn's register API
  reads them unprivileged too.
- **QEMU 11.1.2** (`qemu-system-arm -M mps2-an505`, a Cortex-M33), driven through its gdbstub on an abstract Unix
  socket of its own: the debugger writes the core registers (ITSTATE included) and memory and steps exactly one
  instruction. It can't write the special registers (target/arm/gdbstub.c:419-422), so the prelude sets them and the
  debugger reads them back (the `m-system` feature). A fault shows as an exception entry (IPSR not 0), classified
  from CFSR, HFSR, and SFSR; `monitor system_reset` (RAM kept) then returns to Thread mode, as it does before a step
  that follows one that dropped the privilege. The memory a step wrote is zeroed before the next.
- The prelude, at `0x1000_8000`: SEV, so the event register is set (QEMU's would otherwise carry over from the last
  step: an exception entry sets it, only a reset clears it), MSR MSPLIM and PSPLIM 0 (no limit of an earlier case
  holds), MSP, PSP, PRIMASK, BASEPRI, FAULTMASK, and CONTROL last (once it drops the privilege an MSR does nothing),
  then CLREX or a load-exclusive of the monitor's size from its address; R13 is written after it.
- WFE: QEMU models the event register (without the SEV its WFE sleeps); on Unicorn WFE is a YIELD and SEV a no-op
  (unicorn op_helper.c:311-333), so its agreement on WFE says nothing about the event register.
- Both oracles derive from QEMU, so agreement is evidence, not proof; disagreements and the M33-specific behavior
  of specs/hardware/cortex-m33/ref/instruction-set.md are settled by hardware captures.

### Known disagreements

- Unicorn (QEMU 5) writes SP\[1:0\] as given by `MOV SP, Rm`, `ADD`/`SUB SP`, `MSR MSP`/`PSP`, and base writeback to
  SP (the M33 and QEMU 11: RAZ/WI).
- Unicorn checks no alignment for LDRD/STRD, LDM/STM/PUSH/POP, and LDA/STL (the M33 and QEMU 11: an UNALIGNED
  fault), and clears ITSTATE at an ISB in an IT block.
- QEMU 11's single step of YIELD runs the next instruction too, and its PLDW (immediate) writes the pc.

### Known oracle gap: undefined words both oracles execute

QEMU's decoders (both oracles' cores) accept words that DDI0553 rB.z's encoding tables leave unallocated, and that
the pinned `arm-none-eabi-objdump` shows as `<UNDEFINED>`: in the 16-bit miscellaneous space (`b6xx` but CPS, `b7xx`,
`b8xx`, `bab7`), and 32-bit words such as `eb8a 2431`, `f2ec 3903`, `fa1e c76b`, `e833 f30d`, and an LDRH (register)
`f839 008c` with bits 11:6 of its second halfword not 000000. About a third of the `undefined` class's draws are such
words (68 of 160 at seed 1). They aren't stored (the human, 2026-11-30): `gen` lists each as `unexpected`. The
translator raises UNDEFINSTR for them, as DDI0553 has it.
