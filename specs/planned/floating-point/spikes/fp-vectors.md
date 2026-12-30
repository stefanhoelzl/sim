# Spike: FP vectors on the board

Status: done (2026-12-30), for feature 4 of [the milestone](../README.md). Board: NUCLEO-U575ZI-Q, `DBGMCU_IDCODE`
0x2001_6482, through its STLINK-V3, the core at 160 MHz. The code is throwaway: the FP parts of `vectors-runner`,
`vectors-protocol`, and `vectors-oracle` (`fpspike.rs`), the format's `fp.rs`, and the ISA tests' `fpspike.rs`. The
cases are in `fp-vectors/`: `words.txt`, the 90 that follow them, `follow.txt`, and the 48 of question 2, `ways.txt`.
`file:line` below is that of 2a5f265e9, before the spike.

The runner can step an FP instruction and give S0 to S31, FPSCR, and FPCA exactly, on each mechanism, with FPCCR at its
reset value. Sim gives the board's outcome but in three places: [the differences](#the-differences).

```text
 load:    CPACR on, FPCCR 0 ──► VLDM S0-S31, VMSR FPSCR, FPDSCR ──► the case's FPCCR and CPACR
 enter:   Halting: MSR CONTROL with FPCA │ Monitor: LSPACT = FPCA, EXC_RETURN.FType = NOT FPCA
 collect: keep EXC_RETURN ──► FPCCR 0 ──► CPACR on ──► VMRS, VSTM ──► CPACR 0 ──► Rust
```

## The answers
### 1. The start and the end of a case
- **Load,** before the MPU closes the runner's area: with ASPEN 0 the runner's own VLDM and VMSR make no context, so
  FPCA stays 0. CPACR comes last. After it no FP instruction of the runner runs until the collect; the compiled runner
  has none but the spike's own.
- **FPCA 1 on `Monitor`:** the launch frame lies at SP - 0x68, `EXC_RETURN` has FType 0, and FPCCR.LSPACT is 1. The
  return clears LSPACT, sets FPCA, and loads no FP word, also with CP10 off. So only the frame's basic 0x20 bytes are
  written.
- **FPCA 1 on `Halting` and `Bkpt`:** the trampoline's MSR CONTROL writes bit 2.
- **The end:** FPCA is NOT `EXC_RETURN.FType`. The registers are read the same way after a fault, so an outcome can have
  them.
- **By the debugger:** `DCRSR` 0x40 to 0x5F, 0x21, and CONTROL, with other values loaded by the runner first. Its reads
  after the step equal the runner's VSTM in every case that completed. It can't serve `Monitor`, and after a fault its
  CONTROL.FPCA is the handler's, 0. In batches of 48 cases it took 95 ms a case, the runner 7 ms.

48 cases, 24 instructions with FPCA 0 and 1, among them CP10 off, privileged only, NOCP, SVC, UDF, BKPT, and a VLDM that
faults, are the same on the route and on `Halting`, and on sim.

### 2. The step's frame
| Way | Cases of 48 that differ from the first way | Why |
|---|---|---|
| FPCCR at reset (ASPEN 1, LSPEN 1); the collect clears FPCCR before its first FP instruction | | the FP words are reserved and never written |
| the same, FPCCR not cleared | 47 | the collect's VMRS saves the context into the window, then reads the new FPSCR, FPDSCR's |
| LSPEN 0 | 29 | the entry stores S0 to S15 and FPSCR into the window |
| ASPEN 0, LSPEN 1 | 13 | no new context: FPCA stays 0, FPSCR isn't FPDSCR's |
| ASPEN 0, LSPEN 0 | 30 | both |
| the debugger clears FPCA before the NMI | 0 that complete; 6 of a fault or an SVC lose FPCA | `Halting` alone, 51 ms a case |

The first way is right. Leaving 0x68 bytes out of the comparison isn't needed and would hide stores: 0x20 bytes at the
frame's address are enough, which are now 0x48 lower. For the same reason the careful path has to read 0x6C bytes under
SP, not 0x24, and VLDR, VSTR, VLDM, and VSTM near SP need `Halting`: on `Monitor` such a store under the frame is lost.

### 3. CPACR and the existing vectors
- **None changes.** The 68 529 inputs, recorded again with CPACR 0 and then with CP10 and CP11 on, give
  `tests/vectors/results/` byte for byte both times. Why: among them are 9 words with the coprocessor field 10 or 11,
  each UNDEFINED with `hw1` 111x1111. A control shows that the switch works: VADD and VMOV then complete, VADD.F64
  raises UNDEFINSTR, and a word of CP1 still raises NOCP.
- **Per case:** CPACR is part of the case. It is written last at the load; the collect and the fault entry write 0, so
  `setup_check` compares the same setup as today, and an FP instruction in the runner's Rust code would fault.
- CP10 01 lets the privileged case run and gives NOCP to the unprivileged one, as sim does.

### 4. Repeats and time
- 188 words, 6 976 and 3 904 words of the space, and 4 096 VADD ran twice each on the route with no difference; the
  188, the 90 that follow them, and the 4 096 ran on `Halting` too, with none.

| ms a case, 4 096 cases | Integer | FP |
|---|---|---|
| `Monitor`, one memory pattern | 0.38 | 0.80 |
| `Monitor`, a new pattern each case | 1.48 | 1.89 |
| `Halting` | 5.9 | 6.3 |

- An FP case costs about 0.4 ms more. The spike moves 320 bytes more a case, in fixed tables; how much of the 0.4 ms
  that is wasn't measured. The design's 1.6 ms a debugger step isn't reached here, with integer cases either.
- **30 000 inputs:** 24 to 57 s if all go by `Monitor`, 190 s if all go by `Halting`, so 1 to 4 minutes; `--verify` runs
  each again on the debugger, about 3 minutes more. An estimate from the table, not a run.
- **The deadline is too short:** a batch has 1 ms a record (`board.rs:231`). A batch whose pattern changes with each
  case passes it, and counts as lost: 17.3 ms a case, and 1.48 with 5 ms a record. Ordering the cases by pattern helps
  too.

### 5. The formats
| | Integer case | FP case |
|---|---|---|
| input line | as it is; mean 115 bytes | the FP keys `s0` to `s31`, `fpscr`, `fpdscr`, `cp10`, `fpca`, each only where not its default: mean 18 bytes in the 188 words |
| outcome | as it is | `s<n>=`, `fpscr=`, `fpca=`: mean 12 bytes, up to 34 words for a VLDM into a new context |
| batch record | 128 bytes, 3 words of them free | 136 more: S0 to S31, FPSCR, and one word with FPDSCR's five bits, CP10, and FPCA |
| outcome record | as it is | a mask of 34 bits in two words, then the changed words: mean 14 bytes, at most 144 |

- **An integer case stays as it is only if** the hash's full line (`line.rs:189`) writes the FP keys of an FP case
  alone. Written always, they would change each of the 68 529 hashes.
- A bit of the mode word says that a batch has the FP part, in a table of its own; an integer batch then transfers and
  runs what it does today. The spike's tables have 160 bytes each way and 512 cases a batch.
- An outcome after an exception should hold the FP state: a VLDM's partial load shows only there.

## The differences
Each ran at least twice, once on each mechanism or, for the space's words, twice on the route. The rule in 1 is read off
the sampled words.

1. **UNDEFINSTR before NOCP.** With CP10 off, sim raises NOCP for each UNDEFINED word but VLLDM and VLSTM
  (`descriptions/fp.rs:1289`). The board raises NOCP only for a word that is an instruction of an FPv5 with double
  precision, or a transfer such as VMRS of any register; for every other word UNDEFINSTR. Of 6 976 words of the space
  of CP10 and CP11, 3 824 differ. All of `hw1` 1111110x differ, as do the unallocated words of 11111110, 11101110, and
  11101100, 11101101. With CP10 on, the 3 904 words of data processing and transfers agree.
2. **Negative fraction bits execute.** Sim raises UNDEFINSTR (`descriptions/fp.rs:953`). The board converts the 16-bit
   value with 32 - `imm4:i` fraction bits, 15 to 1: all 15 counts, in the four forms, 60 words, by one formula.
3. **An empty list makes a context.** VLDM and VSTM of no register are NOPs on both, but on the board with FPCA 0 they
  set FPCA and load FPSCR from FPDSCR, so the whole `ExecuteFPCheck` runs. Sim checks CP10 alone
  (`descriptions/fp.rs:304`). Eight cases: S and D lists, with writeback, unprivileged, and in an IT block that
  passes; one that fails makes none on either side.

An UNDEFINED word, a list past S31, and a VMOV to two equal registers make no context on either side.

## The words
CP10 is on and FPCA 1 where nothing is said; `=` means that sim gives the same. S0 and S1 are the operands, S2 the
destination and the addend. qN is 7fc00001, sN 7f800001, sN2 ffa00002, qN2 ffc12345. The flags are FPSCR's.

| Word | State | Board | Sim |
|---|---|---|---|
| VADD.F64, `ee30 0b00`; VCVT.F64.F32, `eeb7 0ac0` | CP10 off; on | NOCP; UNDEFINSTR | = |
| `ee80 0a40`, VDIV with op 1 | CP10 off | **UNDEFINSTR** | NOCP |
| `feb0 0a40`, unallocated | CP10 off; privileged only, from nPRIV | **UNDEFINSTR** | NOCP |
| `fc10 0a00` | CP10 off | **UNDEFINSTR** | NOCP |
| the last three | CP10 on; `feb0 0a40` skipped by IT | UNDEFINSTR; skipped | = |
| VADD.F16, `ee30 0900`, CP9 | CP10 off; on | NOCP | = |
| VMOV R2, R2, S0, S1, `ec52 2a10`; R2, R1, S31, `ec51 2a3f` | CP10 off; on | NOCP; UNDEFINSTR | = |
| VMOV PC, S0, `ee10 fa10`; VMOV SP, S0, `ee10 da10` | CP10 off; on | NOCP; UNDEFINSTR | = |
| VMRS of FPSID, `eef0 0a10`; of MVFR0, `eef7 0a10` | CP10 off; on | NOCP; UNDEFINSTR | = |
| VLDM, VSTM, empty, `ec90 0a00`, `ec80 0a00`, `ec90 0b00` | CP10 off; on | NOCP; NOP | = |
| the same three | FPCA 0, FPDSCR.DN 1 | **FPCA 1, FPSCR 02000000** | NOP |
| VLDM, VSTM of 4 from S30, `ec90 fa04`, `ec80 fa04` | CP10 off; on | NOCP; UNDEFINSTR | = |
| VLDM of D0 to D16, `ec90 0b22`; from D16, `ecd0 0b04` | CP10 off; on | NOCP; UNDEFINSTR | = |
| FLDMX, `ec90 0b03` | CP10 on | S0, S1 loaded | = |
| VLDM of the pc, `ec9f 0a02`, `ecbf 0a02` | CP10 off; on | NOCP; UNDEFINSTR | = |
| VCVT.F32.S16, `imm4:i` 17, `eeba 0a68` | CP10 off | NOCP | = |
| the same, S0 40112233 | CP10 on | **S0 3e88cc00** | UNDEFINSTR |
| VCVT.F32.U16, 31, `eebb 0a6f`, S0 40112233 | CP10 on | **S0 4588cc00** | UNDEFINSTR |
| VCVT.S16.F32, 17, `eebe 0a68`, S0 40112233 | CP10 on | **S0 00007fff, IOC** | UNDEFINSTR |
| VLLDM, VLSTM, `ec30 0a00`, `ec20 0a00` | CPACR read back 0; CP10 on; FPCA 0 and 1 | UNDEFINSTR | = |
| VSELEQ, VMAXNM, VMINNM, VCVTA, VRINTA, VRINTM | last in IT EQ, Z 1; Z 0 | executes; skipped | = |
| VMOV, VADD.F64 | IT fails, CP10 off | skipped, no NOCP | = |
| VLDM of 8 | faults after 1, 2, 5 | those loaded, the rest old | = |
| VLDM R0! of 8; of D registers; VLDR D0 | faults after 3; 3; 1 word | words loaded, R0 old | = |
| VLDMDB R0!; VLDM of 8 with FPCA 0 | faults at once; after 3 | none loaded; loaded, a new context | = |
| VLDM, VSTM | base not a multiple of 4 | UNALIGNED | = |
| VADD qN + qN2; qN + sN2; sN + sN2; 1 + sN2 | | qN; ffe00002, IOC; 7fc00001, IOC; ffe00002, IOC | = |
| VADD qN + sN2; inf - inf; VMUL inf × 0; VDIV 0 / 0 | DN; none | 7fc00000, IOC | = |
| VSUB 1 - 1 | RM | 80000000 | = |
| VADD 1 + 1ulp / 4; overflow | RN, RP, RM, RZ | rounded by RMode, IXC; inf, inf, max, max, OFC, IXC | = |
| VADD of subnormals | FZ | zero of its sign, IDC | = |
| VMUL min × 0.5 | FZ 0; 1 | 00400000, no flag; 0, UFC alone | = |
| VMUL 00ffffff × 0.5 | FZ 0; 1 | 00800000, UFC, IXC; 0, UFC alone | = |
| VCMP, VCMPE 1 with qN; VCMP subnormal with 0, FZ | | V, C; V, C, IOC; Z, C, IDC | = |
| VSQRT -1 | | 7fc00000, IOC | = |
| VCVT.F32.S32, #1, S0 01ffffff | RN, RP, RM, RZ | 4b800000, IXC, each: to nearest | = |
| VCVT.F32.S32, S0 01ffffff | RN, RP, RM, RZ | 4c000000, 4c000000, 4bffffff, 4bffffff | = |
| VCVT.S32.F32, #1; VCVTR; VRINTX | the four RModes | toward zero; by RMode; by RMode | = |
| VCVTB.F16.F32 3f801001 | RN, RP, RM, RZ | 3c01, 3c01, 3c00, 3c00 | = |
| VCVTT.F16.F32 qN; sN; inf; 65536; subnormals | AHP 0 | 7e00; 7e00, IOC; 7c00; 7c00, OFC, IXC; UFC, IXC | = |
| the same | AHP 1 | 0, IOC; 0, IOC; 7fff, IOC; 7c00; UFC, IXC | = |
| VCVTB.F16.F32 with a subnormal half; of a subnormal | FZ | 0002, UFC, IXC; 0, IDC | = |
| VCVTB.F32.F16 7c01; 7e01; fc00; 0001 | AHP 0 | 7fc02000, IOC; 7fc02000; -inf; 33800000 | = |
| the same | AHP 1; 0001 with FZ; 7e01 with DN | 47802000; 47c02000; c7800000; 33800000; 33800000; 7fc00000 | = |
| VMAXNM, VMINNM of 0 and -0, both orders | | 0; 80000000 | = |
| VMAXNM, VMINNM of 1 with qN, DN 0 and 1; qN with qN2; 1 with sN | | 1; qN; 7fc00001, IOC | = |
| VMAXNM, VMINNM of a subnormal and 0 | FZ | 0, IDC | = |
| VFMA, VFMS, VFNMA of inf × 0, addend qN, DN 0 and 1 | | 7fc00000, IOC: the default NaN | = |
| the same, addend sN | | 7fc00001, 7fc00001, ffc00001, IOC | = |
| VMLA of inf × 0, addend qN; sN | | qN, IOC; 7fc00001, IOC | = |
| VFMA of subnormals | FZ | 0, IDC | = |

## What feature 4 changes
- `vectors-runner/src/main.rs:251` stays; `:474` and `:483`, the launch frame and `EXC_RETURN`; `:739`, the collect's
  frame by FType; the load before `enter_case` and before `MON_PEND`.
- `vectors-runner/src/hw.rs:323` and `:361`, the capture at both entries, before any other use of the FPU.
- `vectors-protocol/src/lib.rs:117`, `:429`, `:456`, and `:515`, the FP part of the records, also of an exception's.
- `vectors-oracle/src/board.rs:231`, the deadline, and `:312` to `:314`, 0x6C bytes for an FP case.
- `sim-vectors-format/src/format/route.rs:45`, `near_sp` with `hw1` 0xECxx and 0xEDxx; `line.rs:91` and `:189`, the
  keys and the hash; `text.rs:138` and `:241`, the changes.
- `sim-vectors/src/cases.rs:29`, the second list of instructions.
- `sim-arch-armv8m/tests/isa/main.rs:539`, the vector's FP state.
- Sim, by the differences: `descriptions/fp.rs:304`, `:953`, and `:1289`.

## Not tried
- PRIMASK or FAULTMASK set, a stack limit, BASEPRI, and an open monitor in an FP case; WFI with a context.
- A launch by a real FP frame, which would need CP10 on and the 0x68 bytes left out.
- The bytes that a VSTM stored before its fault; the words of loads and stores of the space with CP10 on.
- The space holds one register choice a word, `Rn` or `Vn` 0 and `Rt` or `Vd` 2, `Vm` 0, so a rule that depends on
  others can be missed.
- Another board. Sim is the ISA tests' runner of single instructions, not a chip.

`./x hw` refuses a worktree outside CodeHydra's workspaces. The spike's `tools/hw/stage.py` named the session's
workspace to `ch lock run`, which no one had agreed; feature 4 doesn't take that.
