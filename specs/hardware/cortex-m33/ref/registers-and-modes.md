# Core registers, modes and privilege (Armv8-M Mainline, Cortex-M33)

Scope v1: Main Extension + DSP + FPv5, Security Extension absent (`TZ-later:` notes mark the
differences). Memory-mapped (SCS) registers: system-registers.md. Exceptions: exception-model.md.
Conventions: README.md.

## 1. Register set
- General-purpose R0-R12, SP = R13, LR = R14, PC = R15; special-purpose PRIMASK (1 bit), BASEPRI
  (8 bit), FAULTMASK (1 bit), CONTROL, MSPLIM, PSPLIM, XPSR (APSR + IPSR + EPSR), FPSCR, and VPR
  (MVE only, absent on M33); everything else is memory-mapped [DDI0553 rB.z §B3.3 p.71].
- M33 core register summary (same set, banking with TZ) [100230 r1p0-08 §2.6 p.26-28].
- Reading PC in an instruction gives the current instruction address + 4 [DDI0553 rB.z §B3.3 p.72].
  `_RName[RNamesPC]` holds the raw address; the +4 is added by the access functions
  [DDI0553 rB.z §E2.1.10 p.1931].
- Warm reset: LR = 0xFFFFFFFF (Main Extension), PC = reset vector [DDI0553 rB.z §B3.3 p.71]
  [DDI0553 rB.z §E2.1.402 p.2080].
- CPS/MSR changes to special registers (except CONTROL) are visible to the next instruction and do
  not affect earlier ones [DDI0553 rB.z §B3.3 p.72]. CONTROL changes are only guaranteed after a
  context synchronization event (ISB, exception entry/return) [DDI0553 rB.z §B3.4 p.73]. Simulator:
  applying CONTROL writes immediately is a permitted outcome; note it in code.
- Unallocated values in register fields map to an allocated value, a combination, or no effect
  [DDI0553 rB.z §B3.3 p.72].
- TZ-later: SP, PRIMASK, BASEPRI, FAULTMASK, parts of CONTROL, MSPLIM/PSPLIM are banked; SYSm[7]
  selects the _NS instance from Secure state [DDI0553 rB.z §B3.7 p.77].

## 2. Modes and privilege
- Two modes: Thread (selected at reset) and Handler (all exceptions) [DDI0553 rB.z §B3.1 p.69].
- `CurrentMode()`: Thread iff IPSR.Exception = 0 [DDI0553 rB.z §E2.1.81 p.1950].
- Handler is always privileged; Thread is unprivileged when CONTROL.nPRIV = 1
  [DDI0553 rB.z §B3.2 p.70]; `CurrentModeIsPrivileged` [DDI0553 rB.z §E2.1.82 p.1951].
- M33 states: Thumb and Debug; Handler always privileged [100230 r1p0-08 §2.2 p.23].
- PPB/SCS space is privileged-only in the default map [100230 r1p0-08 §2.4 p.24].
- TZ-later: four combinations per Security state; reset goes to Secure state when TZ is present,
  Non-secure otherwise [DDI0553 rB.z §B3.6 p.76] [100230 r1p0-08 §2.2 p.22].

## 3. CONTROL
- Fields: nPRIV [0], SPSEL [1], FPCA [2], SFPA [3] (TZ-later; RES0 without TZ), [7:4] PACBTI enables
  (RES0 on M33), [31:8] RES0; all reset to 0 [DDI0553 rB.z §D1.2.13 p.1480-1482].
- SPSEL selects the process stack only in Thread mode [DDI0553 rB.z §D1.2.13 p.1482]
  [DDI0553 rB.z §B3.8 p.78].
- FPCA: set by hardware when FPCCR.ASPEN = 1 and an FP instruction completes; cleared on exception
  entry; restored as NOT EXC_RETURN.FType on return [DDI0553 rB.z §D1.2.13 p.1482]
  [DDI0553 rB.z §E2.1.16 p.1932] [DDI0553 rB.z §B3.22 p.119].
- Reads allowed at any privilege; unprivileged writes ignored [DDI0553 rB.z §B3.4 p.73].
- MSR CONTROL (privileged) writes nPRIV, SPSEL and, with FP, FPCA [DDI0553 rB.z §C2.4.126 p.763];
  MRS CONTROL returns bits [2:0] with FP [DDI0553 rB.z §C2.4.125 p.757].
- Hardware updates SPSEL on exception entry (to 0) and return (from EXC_RETURN.SPSEL)
  [DDI0553 rB.z §B3.4 p.73].

## 4. XPSR = APSR + IPSR + EPSR
- APSR: N [31], Z [30], C [29], V [28], Q [27] (sticky), GE [19:16] (DSP); flags reset UNKNOWN
  [DDI0553 rB.z §D1.2.4 p.1463-1464].
- IPSR: exception number [8:0]; 0 in Thread mode; MSR writes ignored [DDI0553 rB.z §B3.5.1 p.75].
- EPSR: T [24], IT/ICI [26:25] + [15:10], B [21] (PACBTI, RES0 on M33); IT[7:0] = EPSR[15:10,26:25];
  ICI[7:0] = EPSR[26:25,15:10] [DDI0553 rB.z §D1.2.79 p.1595-1596].
- EPSR reads as zero through MRS; MSR writes to EPSR ignored [DDI0553 rB.z §B3.5.2 p.75].
- T = 0: any instruction raises INVSTATE UsageFault; reset loads T from vector bit 0
  [DDI0553 rB.z §B3.5.2 p.75].
- MRS: IPSR bits are only returned when privileged; EPSR bits read as zero; APSR always readable
  [DDI0553 rB.z §C2.4.125 p.756].
- MSR APSR mask: `_nzcvq` (0b10), `_g` (0b01, DSP), `_nzcvqg` (0b11); mask 00, or mask != 10 with a
  non-xPSR SYSm, is UNPREDICTABLE [DDI0553 rB.z §C2.4.126 p.760].
- Combined names APSR, IAPSR, EAPSR, XPSR, IPSR, EPSR, IEPSR [DDI0553 rB.z §B3.5 p.74].

## 5. MRS/MSR SYSm map (v1)
- 0 APSR, 1 IAPSR, 2 EAPSR, 3 XPSR, 5 IPSR, 6 EPSR, 7 IEPSR, 8 MSP, 9 PSP, 10 MSPLIM, 11 PSPLIM,
  16 PRIMASK, 17 BASEPRI, 18 BASEPRI_MAX, 19 FAULTMASK, 20 CONTROL [DDI0553 rB.z §C2.4.125 p.755].
- TZ-later: 0x88-0x8B MSP_NS/PSP_NS/MSPLIM_NS/PSPLIM_NS, 0x90-0x94 mask/CONTROL _NS, 0x98 SP_NS;
  from Non-secure they are RAZ/WI [DDI0553 rB.z §C2.4.125 p.755-756].
- Reserved SYSm values are listed as UNPREDICTABLE; constrained to UNDEFINED, NOP, or UNKNOWN result
  [DDI0553 rB.z §C2.4.125 p.756-759] [DDI0553 rB.z §C2.4.126 p.761-764]. UNCLEAR: which outcome the
  M33 chooses (TRM Appendix C, see instruction-set.md; else HW capture).
- Privilege in MRS/MSR: SP, limit and mask registers read as zero / ignore writes when
  unprivileged (pseudocode guards) [DDI0553 rB.z §C2.4.125 p.756-757] [DDI0553 rB.z §C2.4.126 p.762-763].
- BASEPRI_MAX: reads as BASEPRI; write only if new value is non-zero and raises priority
  [DDI0553 rB.z §C2.4.126 p.761-763]. FAULTMASK set only when execution priority > -1
  [DDI0553 rB.z §C2.4.126 p.763].

## 6. Stack pointers
- Without TZ: MSP and PSP (TZ-later: MSP_S/PSP_S/MSP_NS/PSP_NS) [DDI0553 rB.z §B3.8 p.78].
- Handler mode always uses the main stack; Thread uses CONTROL.SPSEL [DDI0553 rB.z §B3.8 p.78];
  `LookUpSP_with_security_mode` [DDI0553 rB.z §E2.1.277 p.2036].
- SP bits [1:0] are RES0 (always word aligned); `_SP` write stores value with [1:0] = 0
  [DDI0553 rB.z §B3.8 p.79] [DDI0553 rB.z §E2.1.12 p.1931].
- Reset: MSP from vector word 0; PSP UNKNOWN with [1:0] = 0 [DDI0553 rB.z §E2.1.402 p.2081].
- UNPREDICTABLE use of SP: value UNKNOWN, may be UNDEFINED, stack-limit check UNKNOWN
  [DDI0553 rB.z §B3.8 p.79]. M33: R13 used as a general-purpose register raises UNDEFINSTR
  UsageFault [100230 r1p0-08 §C.6 p.123].
- Exception return requires an 8-byte aligned SP; misalignment is CONSTRAINED UNPREDICTABLE (use the
  raw or the aligned value; two permitted SP update formulas) [DDI0553 rB.z §B3.8 p.78].

## 7. Stack limit registers (MSPLIM / PSPLIM) and STKOF
- LIMIT = bits [31:3]; [2:0] RES0; reset 0 [DDI0553 rB.z §D1.2.177 p.1757]
  [DDI0553 rB.z §B3.21 p.115]. Without TZ there is one MSPLIM and one PSPLIM
  [DDI0553 rB.z §B3.21 p.115]. `LookUpSPLim` [DDI0553 rB.z §E2.1.278 p.2036].
- The stack may reach the limit; going below it is a violation [DDI0553 rB.z §B3.21 p.115].
  `ViolatesSPLim(sp, value)`: value < limit, unless CCR.STKOFHFNMIGN = 1 and the requested execution
  priority is negative (`IsReqExcPriNeg`: NMI/HardFault active or FAULTMASK set)
  [DDI0553 rB.z §E2.1.432 p.2093] [DDI0553 rB.z §E2.1.262 p.2032-2033] [DDI0553 rB.z §B3.32 p.145].
- Instruction writes to SP go through `RSPCheck` -> `_SP(.., excEntry = FALSE, skipLimitCheck =
  FALSE, ..)`: on violation set UFSR.STKOF, raise UsageFault synchronously, SP not updated
  [DDI0553 rB.z §E2.1.356 p.2067] [DDI0553 rB.z §E2.1.12 p.1931-1932].
- On exception entry a violation sets SP to the limit and raises STKOF; pushes below the limit are
  skipped, pushes at/above are IMPLEMENTATION DEFINED [DDI0553 rB.z §B3.21 p.115-116]
  [DDI0553 rB.z §E2.1.394 p.2077]. The board stores the return address and the xPSR where they lie at or above the
  limit, and no other word [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, `fp-choices/limit-*` of
  tests/vectors/programs], seen on the process stack from Thread mode alone; the same on the main stack and from
  Handler mode is the project's choice.
- Not checked: unstacking/exception return, MSR to MSP/PSP/limits (MSR writes with skipLimitCheck)
  [DDI0553 rB.z §B3.21 p.116-117] [DDI0553 rB.z §C2.4.126 p.762]. LDR with SP as destination:
  IMPLEMENTATION DEFINED [DDI0553 rB.z §B3.21 p.116]. Frame wrapping around 0: IMPLEMENTATION DEFINED
  [DDI0553 rB.z §B3.21 p.116].
- Raising the limit above SP does not fault by itself; the next SP-modifying instruction faults if
  SP is still below the limit [DDI0553 rB.z §B3.21 p.116].
- Instruction faulting with STKOF: no accesses below the limit; accesses above are IMPLEMENTATION
  DEFINED [DDI0553 rB.z §B3.21 p.117]. M33 note on SP-limit checking [100230 r1p0-08 §C.6 p.123].
- Regression area: STKOF (Renode, testing.md).
- On the board, the limit column's rows (`limit-<level>-<stack>` of tests/vectors/expected/, levels as in
  tests/vectors/README.md "The limit column") [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x2001_6482, `./x vectors record
  --verify`]:
  - A writeback increment is checked against the final value, not min(old, new) (capture-queue item 23): with
    old < limit <= new, STR (immediate) T4, STRB and STRH (immediate) T3, LDRB and LDRH (immediate) T3, LDRSB and
    LDRSH (immediate) T2, LDRD (immediate) T1, and STM T2 complete with SP the value written (rows
    `limit-between-msp`, `-psp`, `-same` of str-immediate.txt, strb-immediate.txt, strh-immediate.txt,
    ldrb-immediate.txt, ldrh-immediate.txt, ldrsb-immediate.txt, ldrsh-immediate.txt, ldrd-immediate.txt,
    stm-stmia-stmea.txt), as `RSPCheck` checks the value written [DDI0553 rB.z §E2.1.356 p.2067]; a limit above it
    raises STKOF (their `limit-above-*` rows).
  - LDM with SP as base and writeback (LDM T2 `e8bd 5555`, POP T3 `bcff`) raises STKOF on every row whose limit lies
    above SP before, the `limit-at-*` rows too, where the final value equals the limit and passes (rows `T2` and
    `T3 limit-*` of ldm-ldmia-ldmfd.txt). That fits the IMPLEMENTATION DEFINED "SPLIM exception on invalid memory
    access" as TRUE: with `n == 13 && wback`, the check is `ViolatesSPLim(LookUpSP(), address)` with address R[n],
    SP before, and raises the UsageFault before any load [DDI0553 rB.z §C2.4.76 p.662 lines 4-18].
  - LDR with SP as destination isn't checked: LDR (immediate) T3 and T4, LDR (literal) T2, and LDR (register) T2
    complete with SP the value loaded, below the limit (rows `limit-above-*` of ldr-immediate.txt, ldr-literal.txt, and
    ldr-register.txt), one of the choices [DDI0553 rB.z §B3.21 p.116] permits, where a writeback of SP above its limit
    raises STKOF (str-immediate.txt T4 and strb-immediate.txt T3 `limit-above-*`). An LDRT with Rt 13 is UNPREDICTABLE
    [DDI0553 rB.z §C2.4.102 p.712].
  - MSR to MSP and PSP isn't checked (rows `T1 limit-above-*` of msr-register.txt complete with the stack pointer
    written below its limit), nor MSR to MSPLIM and PSPLIM (rows `T1 080` and `T1 08d`, `T1 093` and `T1 09e` of
    msr-register.txt write a limit above the stack pointer and complete), as the pseudocode's `skipLimitCheck` says
    [DDI0553 rB.z §C2.4.126 p.762].

## 8. IT state and interrupt-continuable instructions
- ITSTATE lives in EPSR.IT; `ITAdvance`, `InITBlock`, `LastInITBlock`, `SetITSTATEAndCommit`
  [DDI0553 rB.z §E2.1.268 p.2034] [DDI0553 rB.z §E2.1.224 p.2017] [DDI0553 rB.z §E2.1.271 p.2034]
  [DDI0553 rB.z §E2.1.374 p.2072]. Exception entry clears IT [DDI0553 rB.z §E2.1.16 p.1932].
- Interrupt-continuable: LDM, LDMDB, STM, STMDB, PUSH/POP (multiple); with FP also VLDM, VSTM,
  VPUSH, VPOP [DDI0553 rB.z §B3.27.3 p.130]. M33 supports continuation for these
  [100230 r1p0-08 §1.2 p.9].
- Resume uses EPSR.ICI (number of the next register / D register); restart re-executes from the
  start [DDI0553 rB.z §B3.27 p.129-131]. Resume is optional [DDI0553 rB.z §B3.27.1 p.129].
- Faults inside LDM/STM: restart, base register restored, ICI cleared outside IT
  [DDI0553 rB.z §B3.27.5 p.132]. Interrupt inside IT block: restart [DDI0553 rB.z §B3.27.5 p.132].
- Single loads/stores do not update the destination when interrupted; LDRD/STRD interrupted between
  accesses leaves non-address registers UNKNOWN [DDI0553 rB.z §B3.27.2 p.129].
- Non-zero ICI with a non-continuable instruction -> INVSTATE UsageFault (except BKPT)
  [DDI0553 rB.z §B3.27.7 p.134]; ICI register not in list -> CONSTRAINED UNPREDICTABLE
  [DDI0553 rB.z §B3.27.3 p.131]. M33 extra INVSTATE cases [100230 r1p0-08 §C.5 p.123].
- M33 ACTLR.DISMCYCINT disables interruption of multi-cycle instructions
  [100230 r1p0-08 §3.4 p.41].
- Simulator option (v1): never use resume (always restart, ICI = 0) - permitted since resume is
  optional [DDI0553 rB.z §B3.27.1 p.129]; UNCLEAR whether HW captures will show ICI != 0 in stacked
  RETPSR on the M33 (affects the model tests of the core).

## 9. FP registers (FPv5 single precision)
- S0-S31 / D0-D15 view; FPSCR controls modes [100230 r1p0-08 §6.2.1 p.50]; `_S`, `S[]`
  [DDI0553 rB.z §E2.1.11 p.1931] [DDI0553 rB.z §E2.1.358 p.2068]. FP context control
  (CPACR/FPCCR/FPCAR/FPDSCR): system-registers.md; lazy stacking: exception-model.md.
