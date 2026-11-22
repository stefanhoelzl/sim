# Floating-point execution and stack-limit checks

Crates: `sim-cortex-m`, `sim-isa-thumb`, `sim-machine`
Read first: [engine](engine.md), [the core and machine](core-machine.md),
[the Thumb front-end](../../crates/sim-isa-thumb/README.md)

How the Cortex-M33 core runs FPv5 single-precision instructions, raises NOCP, preserves FP state lazily, and
checks stack limits. The front-end translates FP instructions into integer IR and pure soft-float helpers, so
blocks hold no float values. One byte of core state, `fp_ready`, lets a block skip all FP permission work
after its first check. Stack limits cost nothing until firmware sets one. Four of the five STM32CubeU5
acceptance examples run FP instructions on the boot path, in `HAL_RCC_GetSysClockFreq` after the switch to the
PLL; Zephyr writes the stack limits in `z_cstart`.

```text
 FP instruction in a block
   │
   ├─ first FP instruction of the block ─► GetReg(fp_ready) ── 1 ──────────────┐
   │                                            │ 0                            │
   │                                            ▼                              │
   │                         Helper FpCheck (core): NOCP? PreserveFPState,     │
   │                         FPCA := 1, FPSCR := FPDSCR, fp_ready := 1         │
   │                                                                           ▼
   ├─ moves, loads, stores, sign, VSEL, VMRS, VMSR ──────────────► integer IR on S0-S31, FPSCR
   └─ arithmetic, compare, convert, round ───────────────────────► pure FP helper (soft float)

 SP write (with Config::stack_limits) ─► value >= splim ? ── yes ─► continue
                                                          └ no ──► Helper StackCheck ─► STKOF
```

## Concepts
- **S registers and FPSCR**: `I32` fields of the core's register block, front-end state fields 24 to 56.
  `D[n]` is `S[2n+1]:S[2n]`; a 64-bit access is two words.
- **`fp_ready`** (state field 57, read-only for blocks): 1 only when no FP instruction needs `FpCheck`: `CP10`
  permits the current privilege, `FPCCR.LSPACT` is 0, and `CONTROL.FPCA` is 1 or `FPCCR.ASPEN` is 0.
- **`FpCheck`**: the core helper that does `CheckDecodeFaults` and `ExecuteFPCheck`: `NOCP`, lazy preservation,
  and a new FP context.
- **Pure FP helper**: a helper per FP operation and variant that computes its result and the new FPSCR and
  writes no state.
- **`splim`** (state field 58, read-only for blocks): the limit of the stack that r13 holds.
- **`stack_limits`**: the sticky translation `Config` bit that says whether any limit went non-zero since
  reset.
- **`StackCheck`**: the cold core helper that decides STKOF for an SP write below `splim`.

## How it works
### Floating-point state
- `CONTROL.FPCA`, FPCCR, FPCAR, FPDSCR, and CPACR are core-only; generated code never reads them.
- The core clears `fp_ready` on every write to CPACR or FPCCR, on every change of CONTROL or of the mode (MSR,
  DCRSR, exception entry, return, and tail chain), at reset, and on snapshot restore (the field isn't
  serialized).
- Only `FpCheck` sets `fp_ready` to 1, with the `FpChecked` token that only it can build. `fp_ready` and
  `CONTROL` (FPCA, nPRIV) are private to `registers.rs`; its setters and its mode change clear `fp_ready`.
  `CPACR.CP10`, `FPCCR.LSPACT`, and `FPCCR.ASPEN` are fields of the core's register list: every hardware
  write of FPCCR goes through `Pe::set_fpccr_flag`, which clears `fp_ready`, and the guest's CPACR and FPCCR
  write methods defer the clear to the next `on_event` (`fp_changed`).
- A clear that wasn't needed costs one helper call. Nobody can write a missing clear.

### First FP instruction of a block
The front-end emits the `fp_ready` test at the first FP instruction of a block, and at the first one after a
label that could skip an earlier test. Later FP instructions skip it. That's safe because everything that can
clear the byte ends the block first: a CPACR or FPCCR store is a non-pure core-window write, MSR CONTROL is a
`WriteSpecial` helper that ends the block, and exception entry and return happen between blocks.

`FpCheck(kind)`:
1. `CheckCPEnabled(10)` with the current privilege. If denied: `UFSR.NOCP` and a UsageFault at the instruction.
2. `kind` is `CpOnly` (an encoding that's UNDEFINED next): return; the block traps UNDEFINED.
3. `PreserveFPState` if LSPACT holds 1 (below).
4. If ASPEN is 1 and FPCA is 0: `FPCA := 1` and `FPSCR := FPDSCR`, a new FP context.
5. `fp_ready` := 1.

`FpCheck` writes state fields, so the front-end reads FPSCR, `fp_ready`, and every other cached field again
after it.

### Lazy preservation
`PreserveFPState` (`exception/lazy_fp.rs`) transcribes DDI0553 rB.z §E2.1.331 p.2058-2059:
- It checks CP10 with the privilege recorded at reservation (`FPCCR.USER`). A denial sets UFSR.NOCP and follows
  the route of the faults below.
- Unless SPLIMVIOL holds 1 or the check failed, it stores S0 to S15 at FPCAR + 4i, FPSCR at FPCAR + 0x40, and
  the 0x44 slot, each with the recorded privilege, through the bus-master path like stacking. Each store stops
  at the first fault.
- The address checks of these stores take `ExecutionPriority()` as -1 when FPCCR.HFRDY is 0. That matters only
  for MPU checks, which v1 doesn't enforce, so only bus faults occur.
- A MemManage fault sets MMFSR.MLSPERR, a BusFault BFSR.LSPERR with BFAR as for stacking, a NOCP UFSR.NOCP,
  before the fault's routing.
- `TakePreserveFPException` [DDI0553 rB.z §E2.1.401 p.2079-2080] routes each fault by the original fault, not
  its escalation by the current priority: a DebugMonitor event while MONRDY is 0 has no effect; the target becomes
  HardFault when its `*RDY` bit is 0, and `HFSR.FORCED` holds 1; the core pends an enabled fault that beats the execution priority,
  and the instruction ends; otherwise, with HFRDY 0, the core locks up at the current priority (PC
  0xEFFFFFFE) and the instruction ends; otherwise the core pends the fault, takes it after the current handler returns,
  and the instruction continues.
- When the instruction ends, `FpCheck` returns `Trap::Abandoned`: `LSPACT` stays set, FPCA and FPSCR stay
  unchanged, `fp_ready` stays 0, and the return address is the FP instruction. `on_event` then takes the
  pended exception; FPCA = 0 keeps that entry from reserving a redundant FP frame. The M33 restarts an
  interrupted lazy save after the preempting exception [100230 r1p0-08 §6.2.4 p.52], and running the
  instruction again gives the same result, because LSPACT is still set.
- When it continues, LSPACT goes to 0 and the S registers keep their values: `InvalidateFPRegs` is a no-op
  without TS.

### Exception entry and return
- `PushStack` reserves the extended frame when FPCA is 1: 0x68 bytes, S0 to S15 at 0x20, FPSCR at 0x60. With
  LSPEN 1 it calls `UpdateFPCCR`, which records FPCAR, LSPACT, USER, THREAD, the `*RDY` bits, and SPLIMVIOL
  [DDI0553 rB.z §E2.1.418 p.2086-2087]; with LSPEN 0 it stacks at once after `CheckCPEnabled`.
- The EXC_RETURN FType is the inverse of FPCA: 0xFFFFFFA0, 0xFFFFFFA8, or 0xFFFFFFAC with an FP frame, 0xFFFFFFB0,
  0xFFFFFFB8, or 0xFFFFFFBC without. `ActivateException` clears FPCA.
- Exception return with FType 0 clears LSPACT, or unstacks S0 to S15 and FPSCR after `CheckCPEnabled`; then
  `FPCA := NOT FType`. CLRONRET clears S0 to S15 and FPSCR with no CP check on v8.0 [DDI0553 rB.z §E2.1.121
  p.1972]. Unstacking isn't limit-checked.

### Stack limits
- The limits are `msplim`, `psplim`, and `splim` in `registers.rs`, written only through the `StackLimits`
  type, so `splim` always equals the limit of the stack in use. Every change of the selected stack goes
  through `change_control` or `change_mode`, which swap r13 and select the limit.
- MSR and DCRSR write a limit through `write_limit` (bits 2:0 cleared), which sets the sticky
  `stack_limits` cell of the core's `Model` for a non-zero value. Setting it changes the translation `Config` and flushes the code
  cache once. Reset clears the limits and the bit.
- With the bit set, every instruction that writes SP compares its check value with `splim` before its first
  access and calls `StackCheck` only when the value is below. Data processing checks the new SP; writeback
  forms check the lower of the old and the new SP. The front-end emission is in the
  [`sim-isa-thumb` rustdoc](../../crates/sim-isa-thumb/README.md).
- `StackCheck` (cold, called only when the value is below `splim`) evaluates `ViolatesSPLim`, which ignores
  violations at negative requested priority (`IsReqExcPriNeg`) when `CCR.STKOFHFNMIGN` is 1. On a violation it
  returns `Trap::Usage(StackOverflow)`: `UFSR.STKOF` holds 1, the trap PC is the instruction, SP isn't written,
  and no access happened. `Ok(0)` means the violation has no effect.
- Exception entry checks the limit as the pseudocode does (`_SP` with `excEntry`); stores below the limit
  don't run and the core records SPLIMVIOL for lazy preservation. STKOF and stacking faults on entry follow the
  `PushStack` and `ExceptionTaken` order.
- `splim` and the sticky bit go into a snapshot with the core; the banked limits are data. `fp_ready` isn't
  serialized and reads 0 after a restore.

The checked instructions, each with SP as destination or as written-back base:
- ADD and SUB SP (immediate, register, ADDW, SUBW), MOV SP, Rm (16 and 32 bit), and ADD SP, Rm (16-bit high
  register): the check takes the new SP.
- Writeback forms, pre- and post-indexed: `STR` and `LDR` with B, H, SB, and SH variants, LDRD and STRD, PUSH and
  POP, STM, STMDB, LDM, and LDMDB, and VPUSH, VPOP, VSTM, and VLDM: the check takes the lower of the old and the new SP,
  so every access lies at or over the checked value.

Rules from the architecture [DDI0553 rB.z §B3.21 p.116-117]:
- The check fires on the SP write, not on an access.
- An instruction that raises STKOF does no access below the limit; accesses over the limit are
  IMPLEMENTATION DEFINED. The simulator does no access at all.
- A store that accesses below the limit while writing back an SP value over it gives an UNKNOWN STKOF.
- DIVBYZERO and SP writes don't combine in one instruction.

## Details and edge cases
- Order of faults of one FP instruction: `INVSTATE` before NOCP and UNDEFINED; FPB breakpoints and BKPT before
  decode faults; NOCP before UNDEFINED; `FpCheck` before every access, so NOCP before UNALIGNED, MemManage,
  BusFault, and STKOF.
- STKOF of an instruction comes after its decode faults and before its memory faults.
- `FpCheck` doesn't make work due. A fault it pends without preempting becomes due only when the execution
  priority drops, the fault's enable goes to 1, or its priority changes; each of these is a non-pure core-window write,
  an MSR or CPS that ends the block, or happens between blocks. A preempting fault ends the block through
  `Abandoned`.
- The pure FP helpers and `StackCheck` never end a block and never make work due.
- VMSR is a plain `SetReg` of FPSCR. CPACR, FPCCR, and FPSCR aren't translation inputs; CPACR writes only clear
  `fp_ready`.
- Not checked against the limit: `MSR` to SP or to the limits, unstacking, exception return, and `LDR` with SP as
  destination. Raising a limit over SP faults only at the next SP write.
- UNPREDICTABLE *RDY combinations (an `*RDY` bit 1 with HFRDY 0, written by software) follow the pseudocode as
  written for the bits as set, with a trace warning.
- The evaluator calls the same `sim_isa_thumb::fp` functions through its helper hook, so it isn't an
  independent oracle for FP arithmetic; the L1 oracle vectors are.
- The debugger: `DCRSR` writes to CONTROL clear `fp_ready`; DCRSR writes to MSPLIM and PSPLIM set the sticky bit.
- `fp_ready` is state, not part of the entry state; chaining needs nothing new.

## Guarantees
- Blocks hold no float or vector values, so every block keeps the int-only slow-path adapters.
- Blocks without FP instructions pay nothing for FP; firmware that never sets a stack limit pays nothing for
  stack-limit checks.
- A missing `fp_ready` clear and a forgotten SP check of a writeback form don't compile.
- Tests: the L1 vector classes `fp_move`, `fp_ldst`, `fp_arith`, `fp_mac`, `fp_sqrt`, `fp_cmp`, the
  `fp_cvt` classes, `fp_rint`, `fp_v8`, `fp_nocp`, `fp_context`, and `stkof` (L1 format 2 adds the S registers, FPSCR,
  and fixed CPACR, FPDSCR, FPCA, and limits) run through the evaluator, the JIT, and the interpreter. Core tests
  cover lazy preservation (`exception/lazy_fp/tests.rs`), and `sim-machine`'s `stack_limit.rs` covers the flush
  and STKOF on a machine.

## Performance
- A pure FP helper call costs about 550 to 750 host instructions: the adapter, the machine's core-call
  bookkeeping, and the soft float. Native host FP would cost 1 to 5. The corpus runs a few hundred FP
  instructions per boot, and no benchmark (S1 to S4) contains one.
- With stack limits set, an SP write costs one compare and one not-taken branch, plus one load of `splim` per
  block.
- Cycles: the FP cost classes take the Cortex-M4 FPU timings (`approx:m4`): 1 cycle for data processing, moves,
  VMRS, and VMSR; 3 for the multiply-accumulate families; 14 for VDIV and VSQRT; VLDR.32 and VSTR.32 2,
  .64 3; VLDM, VSTM, VPUSH, and VPOP 1 + N for .32 and 1 + 2N for .64 [100166 r0p1-04 §7.2.3 p.67-68].

## Limits
- `FpCheck` charges no cycles; the about 17 cycles of a lazy preservation aren't modeled.
- Out-of-order completion of FP instructions isn't modeled.
- CP0 to CP7 and CDE encodings raise NOCP; the hardware behavior isn't captured yet.
- The Arm-specific NaN, flush-to-zero, and half-precision corners rest on QEMU and wait for hardware
  capture.
- Faster FP paths are future work: [planned FP paths](../planned/fp-and-stack-limit.md).

## Decisions
- FP arithmetic runs in pure helpers with an exact soft float, not native host FP. Why: `FPSCR` flags,
  flush-to-zero, and NaN handling must be exact, and blocks then hold no float values. Host FP differs exactly
  there: x86 has another default NaN (0xFFC00000 against 0x7FC00000) and propagates the first NaN operand
  where Arm prefers a signaling NaN; x86 flushes after rounding where Arm flushes before and sets IDC and UFC;
  the cumulative flags and the rounding mode would need MXCSR access, which Cranelift doesn't model; VFMA
  needs host FMA; and AArch64 hosts would need inline assembly to read FPSR, a host-specific path for one of
  four host targets.
- One `fp_ready` byte instead of a permission test per FP instruction. Why: blocks pay one test, and only the
  core's writers invalidate it.
- `FpCheck` doesn't make work due. Why: every way a pended fault becomes due already ends the block.
- The stack-limit bit is sticky. Why: the Zephyr kernel writes PSPLIM = 0 at each context switch, and a non-sticky bit
  would flush the code cache each time.
- Writeback forms check the lower of the old and the new SP. Why: no access then lies below the checked value;
  QEMU checks the same address.
- No limit check for `LDR` with SP as destination, and no access at all on an instruction STKOF. Why: both are
  IMPLEMENTATION DEFINED, and QEMU behaves the same.
- The lazy-preservation cycles aren't charged. Why: a helper can't charge cycles mid-block, and the case is
  rare.
- CP0 to CP7 and CDE raise NOCP. Why: the pseudocode says so, and QEMU does the same.
