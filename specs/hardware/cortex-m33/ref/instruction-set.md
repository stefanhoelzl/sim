# Cortex-M33 instruction set (T32): reference note

Scope (v1): Armv8.0-M Main Extension + DSP + single-precision FPv5. Out of scope: MVE, LOB, PACBTI, CDE, Security
Extension ("TZ-later"). Index into DDI0553 rB.z (Armv8-M ARM) and 100230 r1p0-08 (M33 TRM); page = PDF page.

## 0. What the M33 implements

- Implements all base and Main Extension instructions; Security, DSP and FP (single-precision data processing plus
  double-precision loads/stores) are configuration options; it also implements CDE in the coprocessor space
  [100230 r1p0-08 §2.3 p.23].
- FP option is either absent or single-precision only; DSP option is present or absent [100230 r1p0-08 §1.3 p.10].
- FPU is the single-precision variant of Armv8-M FPv5, with 32 S registers aliased as 16 D registers
  [100230 r1p0-08 §6.1 p.50] [100230 r1p0-08 §6.2.1 p.50].
- FPU has full-compliance, flush-to-zero (FPSCR.FZ) and default-NaN (FPSCR.DN) modes; FZ does not apply to
  VABS/VNEG/VMOV; IDC flags input flush, UFC flags result flush [100230 r1p0-08 §6.2.2 p.51].
- FPU only sets cumulative FPSCR flags; FP exception traps are not supported [100230 r1p0-08 §6.2.4 p.51].
- Any instruction outside the configured extensions raises UNDEFINSTR UsageFault on the M33 [100230 r1p0-08 §C.1 p.121].
- Each encoding in C2.4 carries a variant line (e.g. "Armv8-M Main Extension only", "Armv8-M DSP Extension only",
  "Armv8.1-M ...") stating which architecture/extension provides it [DDI0553 rB.z §C1.2.3 p.455]. Use this line to
  decide membership.
- Some (0)/(1) bits of Armv8.0-M became hard bits in Armv8.1-M, shown as [0]/[1] in diagrams; e.g. MOV (register) T3 hw2
  bit 15 [DDI0553 rB.z §C1.2.3 p.455].

## 1. Encoding structure

- Instructions are halfword-aligned halfwords; a first halfword with bits[15:11] in {11101, 11110, 11111} starts a
  32-bit instruction, else it is 16-bit [DDI0553 rB.z §C2.1 p.478].
- In the top-level table, 111 with op1 == 00 (bits[15:11] = 11100) is the 16-bit B T2 [DDI0553 rB.z §C2.1 p.478].
- 16-bit groups (C2.2, decode on bits[15:10]) [DDI0553 rB.z §C2.2 p.479]:
  - Shift(imm)/add/sub/move/compare: C2.2.1 [DDI0553 rB.z §C2.2.1 p.479], sub-tables C2.2.1.1-3
    [DDI0553 rB.z §C2.2.1.1 p.480]. Shift-by-immediate forms are aliases of MOV (register) T2
    [DDI0553 rB.z §C2.2.1 p.480].
  - Data-processing two low regs: C2.2.2; shift-by-register ops decode as MOV, MOVS (register-shifted register) T1
    [DDI0553 rB.z §C2.2.2 p.481].
  - Special data / BX, BLX: C2.2.3, C2.2.3.1-2 [DDI0553 rB.z §C2.2.3 p.482].
  - Load/store reg offset, word/byte imm, halfword imm: C2.2.4-6 [DDI0553 rB.z §C2.2.4 p.483].
  - SP-relative load/store, ADR/ADD SP: C2.2.7-8 [DDI0553 rB.z §C2.2.7 p.484].
  - Misc 16-bit (ADD/SUB SP, extend, REV*, hints, PUSH/POP, CPS, BKPT, IT, CBZ/CBNZ): C2.2.9, C2.2.9.1-5
    [DDI0553 rB.z §C2.2.9 p.485] [DDI0553 rB.z §C2.2.9.4 p.486].
  - LDM/STM: C2.2.10; B<cond> T1, UDF T1, SVC T1: C2.2.11 [DDI0553 rB.z §C2.2.10 p.487] [DDI0553 rB.z §C2.2.11.1 p.488].
- 32-bit groups (C2.3, top table) [DDI0553 rB.z §C2.3 p.489]:
  - Coprocessor/FP/vector: C2.3.1 p.489-504 (FP data-processing table C2.3.1.1.3 p.491-492; FP/GP move incl. VMRS/VMSR
    C2.3.1.1.4 p.492-493; FP load/store C2.3.1.2.2-3 p.499-501) [DDI0553 rB.z §C2.3.1 p.489].
  - Load/store multiple, dual, exclusive, acquire/release, TBB/TBH, TT: C2.3.2 p.504-508 [DDI0553 rB.z §C2.3.2 p.504].
  - Data-processing (shifted register): C2.3.3 p.508-510 [DDI0553 rB.z §C2.3.3 p.508].
  - Branches and misc control: C2.3.4 p.510-513 [DDI0553 rB.z §C2.3.4 p.510].
  - Data-processing (modified immediate): C2.3.5 p.513-514 [DDI0553 rB.z §C2.3.5 p.514].
  - Data-processing (plain binary immediate): C2.3.6 p.514-516 [DDI0553 rB.z §C2.3.6 p.514].
  - Load/store single: C2.3.7 p.516-522 [DDI0553 rB.z §C2.3.7 p.516].
  - Data-processing (register): C2.3.8 p.522-524 [DDI0553 rB.z §C2.3.8 p.522].
  - Multiply/MAC/absolute difference: C2.3.9 p.524-525 [DDI0553 rB.z §C2.3.9 p.525].
  - Long multiply and divide: C2.3.10 p.525 [DDI0553 rB.z §C2.3.10 p.525].
- Encoding diagram bit kinds: fixed 0/1 (mismatch means a different instruction), should-be (0)/(1) (mismatch is
  CONSTRAINED UNPREDICTABLE), named fields [DDI0553 rB.z §C1.2.3 p.454].
- Should-be violations allow UNDEFINED, NOP, act-as-if-correct, or UNKNOWN destinations; LDM/STM/PUSH/POP hw2 bit 13 and
  the SDIV/UDIV (1111) field have their own option lists [DDI0553 rB.z §C1.2.3 p.454].
- An unallocated encoding is UNPREDICTABLE or UNDEFINED (UNDEFINSTR); unallocated NOP-hint space acts as NOP
  [DDI0553 rB.z §C1.4.1 p.467]. With the Main Extension, reserved 32-bit hint encodings behave as NOP
  [DDI0553 rB.z §C2.3.4.1 p.511] [DDI0553 rB.z §C1.6 p.476].
- Where an instruction is both UNPREDICTABLE and UNDEFINED, UNPREDICTABLE wins [DDI0553 rB.z §C1.3.4 p.463].

### Conditional execution and IT
- Condition codes, their flag tests and FP meanings: table in C1.3 [DDI0553 rB.z §C1.3 p.461].
- Only B T1/T3 carry a cond field; other instructions get their condition from ITSTATE; CurrentCond() is UNPREDICTABLE
  for inconsistent ITSTATE [DDI0553 rB.z §C1.3.2 p.462].
- ITSTATE lives in EPSR.IT: IT[7:5] base condition, IT[4:0] block length plus per-slot condition LSB; ITAdvance shifts
  IT[4:0] left after each normally completed instruction [DDI0553 rB.z §C1.3.5 p.463] [DDI0553 rB.z §C1.3.5 p.464].
- Helpers: ITAdvance [DDI0553 rB.z §E2.1.268 p.2034], InITBlock [DDI0553 rB.z §E2.1.224 p.2017], LastInITBlock
  [DDI0553 rB.z §E2.1.271 p.2034], ConditionPassed [DDI0553 rB.z §E2.1.57 p.1946], ConditionHolds
  [DDI0553 rB.z §E2.1.56 p.1945], CurrentCond [DDI0553 rB.z §E2.1.80 p.1950].
- An UNDEFINED instruction that fails its condition is a NOP, not a UsageFault [DDI0553 rB.z §C1.3.3 p.463].
- IT itself: Main Extension only; firstcond 1111, or 1110 with more than one mask bit set, is CONSTRAINED UNPREDICTABLE;
  IT inside an IT block is UNPREDICTABLE [DDI0553 rB.z §C2.4.66 p.644]; mask 0000 decodes in the Hints table instead
  [DDI0553 rB.z §C2.2.9 p.485]. Writes ITSTATE = firstcond:mask [DDI0553 rB.z §C2.4.66 p.645].
- Inside IT, 16-bit instructions other than CMP/CMN/TST do not set flags [DDI0553 rB.z §C2.4.66 p.644].
- SVC advances ITSTATE; its return address is SVC address + 2 [DDI0553 rB.z §C1.3.7 p.465].
- PC-changing instructions are allowed only as the last instruction of an IT block [DDI0553 rB.z §C1.3.5 p.464]; the
  CONSTRAINED options otherwise are listed in C1.3.8 [DDI0553 rB.z §C1.3.8 p.465] [DDI0553 rB.z §C1.3.8 p.466].

### Immediates and shifts
- Modified immediate (i:imm3:a:bcdefgh): T32ExpandImm / T32ExpandImm_C; rotated forms set carry from bit 31 in
  flag-setting logical ops; replicated forms with abcdefgh == 0 are UNPREDICTABLE [DDI0553 rB.z §C1.5 p.473]
  [DDI0553 rB.z §C1.5.1 p.474]. Pseudocode [DDI0553 rB.z §E2.1.398 p.2078] [DDI0553 rB.z §E2.1.399 p.2078].
- FP immediates (VMOV imm): VFPExpandImm [DDI0553 rB.z §C1.5.3 p.475] [DDI0553 rB.z §E2.1.429 p.2092].
- Immediate shift decode: LSR/ASR amount 0 means 32; ROR amount 0 means RRX (DecodeImmShift)
  [DDI0553 rB.z §E2.1.97 p.1959]; register shifts use DecodeRegShift [DDI0553 rB.z §E2.1.98 p.1959].
- Shift helpers: Shift, Shift_C [DDI0553 rB.z §E2.1.378 p.2073] [DDI0553 rB.z §E2.1.379 p.2073]; LSL_C
  [DDI0553 rB.z §E2.1.282 p.2037], LSR_C [DDI0553 rB.z §E2.1.284 p.2038], ASR_C [DDI0553 rB.z §E2.1.26 p.1935], ROR_C
  [DDI0553 rB.z §E2.1.349 p.2066], RRX_C [DDI0553 rB.z §E2.1.355 p.2067].

## 2. Instruction groups

- Data processing, register/shifted: AND, BIC, ORR, ORN, MVN, EOR, TEQ, TST, ADD, ADC, SBC, SUB, RSB, CMP, CMN, MOV,
  PKHBT/PKHTB (DSP) [DDI0553 rB.z §C2.3.3.2 p.509] [DDI0553 rB.z §C2.3.3.2 p.510]; MOV/ORR and shift aliases
  [DDI0553 rB.z §C2.3.3.1 p.509]. Flags: AddWithCarry [DDI0553 rB.z §E2.1.20 p.1933].
- Data processing, modified immediate: same ALU set incl. TST/TEQ/CMN/CMP forms [DDI0553 rB.z §C2.3.5 p.514].
- Plain binary immediate: ADDW/SUBW (ADD/SUB imm T4), ADR T2/T3, MOVW (MOV imm T3), MOVT, SSAT/USAT, SSAT16/USAT16
  (DSP), SBFX, UBFX, BFI, BFC [DDI0553 rB.z §C2.3.6.1 p.515] [DDI0553 rB.z §C2.3.6.3 p.516]. SSAT is Main
  [DDI0553 rB.z §C2.4.209 p.887]; SSAT16 is DSP [DDI0553 rB.z §C2.4.210 p.888].
- Register ops: CLZ, RBIT (Main), REV/REV16/REVSH, QADD/QSUB/QDADD/QDSUB, SEL [DDI0553 rB.z §C2.3.8.3 p.524]
  [DDI0553 rB.z §C2.4.37 p.595] [DDI0553 rB.z §C2.4.159 p.811].
- Multiply/divide: MUL, MLA, MLS [DDI0553 rB.z §C2.3.9 p.525]; SMULL, UMULL, SMLAL, UMLAL, SDIV, UDIV
  [DDI0553 rB.z §C2.3.10 p.525].
- Divide: SDIV of 0x80000000 by -1 gives 0x80000000; divisor 0 returns 0 unless trapping is enabled, then
  GenerateIntegerZeroDivide [DDI0553 rB.z §C2.4.177 p.841]; trap enable is CCR.DIV_0_TRP (DIVBYZERO UsageFault)
  [DDI0553 rB.z §D1.2.9 p.1474] [DDI0553 rB.z §E2.1.234 p.2023] [DDI0553 rB.z §E2.1.186 p.2002].
- Saturation helpers: SignedSatQ [DDI0553 rB.z §E2.1.381 p.2074], UnsignedSatQ [DDI0553 rB.z §E2.1.416 p.2086],
  SignedSat [DDI0553 rB.z §E2.1.380 p.2074], UnsignedSat [DDI0553 rB.z §E2.1.415 p.2085], SatQ
  [DDI0553 rB.z §E2.1.360 p.2068]. QADD sets APSR.Q on saturation [DDI0553 rB.z §C2.4.149 p.801].
- Extends: SXTB/SXTH/UXTB/UXTH 16-bit [DDI0553 rB.z §C2.2.9.2 p.486]; 32-bit with rotate and add forms SXTAB, SXTAH,
  SXTAB16, SXTB16, UXTAB, UXTAH, UXTAB16, UXTB16 [DDI0553 rB.z §C2.3.8.1 p.523]; the add and B16 forms are DSP
  [DDI0553 rB.z §C2.4.243 p.948] [DDI0553 rB.z §C2.4.247 p.954].
- SIMD parallel add/sub (DSP): {S,Q,SH,U,UQ,UH}{ADD8, ADD16, SUB8, SUB16, ASX, SAX} [DDI0553 rB.z §C2.3.8.2 p.523]
  [DDI0553 rB.z §C2.3.8.2 p.524]; S/U forms set APSR.GE [DDI0553 rB.z §C2.4.171 p.832]; SEL consumes GE
  [DDI0553 rB.z §C2.4.178 p.842]; USAD8/USADA8 [DDI0553 rB.z §C2.4.282 p.997].
- DSP multiplies: SMLAxy, SMULxy, SMLAD(X), SMUAD(X), SMLAWx, SMULWx, SMLSD(X), SMUSD(X), SMMLA(R), SMMLS(R), SMMUL(R),
  USAD8/USADA8 [DDI0553 rB.z §C2.3.9 p.525]; SMLALxy, SMLALD(X), SMLSLD(X), UMAAL [DDI0553 rB.z §C2.3.10 p.525]. All
  marked DSP-only, e.g. [DDI0553 rB.z §C2.4.188 p.854] [DDI0553 rB.z §C2.4.267 p.979].
- Load/store single (imm12, imm8 pre/post/negative, register LSL imm2, literal, unprivileged
  LDRT/STRT/LDRBT/LDRHT/LDRSBT/LDRSHT, PLD/PLDW/PLI) [DDI0553 rB.z §C2.3.7 p.516] [DDI0553 rB.z §C2.3.7.4 p.518]
  [DDI0553 rB.z §C2.3.7.11 p.521].
- Load/store dual LDRD/STRD (imm, literal) [DDI0553 rB.z §C2.3.2.3 p.507] [DDI0553 rB.z §C2.3.2.5 p.508].
- Load/store multiple: LDM/STM/LDMDB/STMDB, PUSH/POP aliases [DDI0553 rB.z §C2.3.2.1 p.505]; 16-bit forms
  [DDI0553 rB.z §C2.2.9.5 p.487].
- Exclusives LDREX/STREX(B/H), CLREX [DDI0553 rB.z §C2.3.2.2.1 p.506] [DDI0553 rB.z §C2.3.4.2 p.512]; acquire/release
  LDA(B/H), STL(B/H), LDAEX(B/H), STLEX(B/H) [DDI0553 rB.z §C2.3.2.2.3 p.507]. Monitor helpers: ExclusiveMonitorsPass
  [DDI0553 rB.z §E2.1.125 p.1976], SetExclusiveMonitors [DDI0553 rB.z §E2.1.373 p.2072], ClearExclusiveLocal
  [DDI0553 rB.z §E2.1.51 p.1943]. Memory: MemA [DDI0553 rB.z §E2.1.291 p.2040], MemU [DDI0553 rB.z §E2.1.300 p.2045].
- Branches: B T1-T4, BL T1, BX/BLX (reg), CBZ/CBNZ, TBB/TBH, IT [DDI0553 rB.z §C2.3.4 p.511]
  [DDI0553 rB.z §C2.2.3.1 p.482] [DDI0553 rB.z §C2.3.2.2 p.505]; ranges table [DDI0553 rB.z §C1.4.6 p.471]. Interworking
  branches (BX, BLX, LDM/POP with PC, LDR to PC) take bit 0 into EPSR.T; T == 0 gives INVSTATE on next instruction
  [DDI0553 rB.z §C1.4.7 p.471]. Helpers: BranchTo [DDI0553 rB.z §E2.1.35 p.1938], LoadWritePC
  [DDI0553 rB.z §E2.1.272 p.2034].
- System: MRS, MSR (register) [DDI0553 rB.z §C2.3.4 p.511]; SYSm values (APSR..CONTROL, MSP, PSP, MSPLIM, PSPLIM,
  PRIMASK, BASEPRI(_MAX), FAULTMASK) and UNPREDICTABLE SYSm ranges [DDI0553 rB.z §C2.4.125 p.755]
  [DDI0553 rB.z §C2.4.125 p.756]; MRS of xPSR views returns EPSR bits as zero [DDI0553 rB.z §C2.4.125 p.756]; MSR APSR
  mask: 10 = NZCVQ, 01/11 add GE and need DSP [DDI0553 rB.z §C2.4.126 p.760].
- System cont.: CPS [DDI0553 rB.z §C2.4.43 p.606]; hints NOP, YIELD, WFE, WFI, SEV (16- and 32-bit)
  [DDI0553 rB.z §C2.2.9.4 p.486] [DDI0553 rB.z §C2.3.4.1 p.511]; CSDB is Main (v8.0) [DDI0553 rB.z §C2.4.44 p.608]; DMB,
  DSB, ISB, CLREX, SSBB, PSSBB [DDI0553 rB.z §C2.3.4.2 p.512]; SVC, UDF T1 [DDI0553 rB.z §C2.2.11.1 p.488]; UDF T2
  [DDI0553 rB.z §C2.3.4.3 p.512]; BKPT [DDI0553 rB.z §C2.2.9 p.485].
- FP load/store and moves: VLDR, VSTR, VLDM, VSTM, VPUSH/VPOP (aliases), VMOV two-GP forms, VLLDM/VLSTM
  [DDI0553 rB.z §C2.3.1.2.3 p.500] [DDI0553 rB.z §C2.3.1.2.3 p.501]; VMOV GP<->S, VMRS, VMSR
  [DDI0553 rB.z §C2.3.1.1.4 p.493]. On Armv8.0-M VMRS/VMSR may only access FPSCR [DDI0553 rB.z §C2.4.406 p.1250].
- FP data processing (table C2.3.1.1.3): VADD, VSUB, VMUL, VNMUL, VDIV, VSQRT, VMLA, VMLS, VNMLA, VNMLS, VFMA, VFMS,
  VFNMA, VFNMS, VABS, VNEG, VMOV (imm/reg), VCMP, VCMPE, VCVT (int/fixed/F64), VCVTR, VCVTA/N/P/M, VCVTB/VCVTT,
  VRINTA/N/P/M/R/X/Z, VSEL, VMAXNM, VMINNM [DDI0553 rB.z §C2.3.1.1.3 p.491] [DDI0553 rB.z §C2.3.1.1.3 p.492].
- FP precision gating: size 11 (F64) is UNDEFINED on single-precision-only PEs; size 01 (F16 arithmetic) is Armv8.1-M
  only, e.g. VADD/VDIV [DDI0553 rB.z §C2.4.302 p.1027] [DDI0553 rB.z §C2.4.345 p.1119]. Check order is CP-enable (NOCP)
  then extension (UNDEFINED) [DDI0553 rB.z §E2.1.46 p.1941].
- VCVTB/VCVTT F16<->F32 are Armv8.0 FP; their F64 forms (sz 1) are UNDEFINED on SP-only [DDI0553 rB.z §C2.4.332 p.1092]
  [DDI0553 rB.z §C2.4.337 p.1102]. VCVT F64<->F32 requires DP [DDI0553 rB.z §C2.4.323 p.1074].
- FP helpers: FPAdd [DDI0553 rB.z §E2.1.142 p.1983], FPSub [DDI0553 rB.z §E2.1.175 p.1996], FPMul
  [DDI0553 rB.z §E2.1.161 p.1989], FPDiv [DDI0553 rB.z §E2.1.149 p.1985], FPSqrt [DDI0553 rB.z §E2.1.174 p.1996],
  FPMulAdd [DDI0553 rB.z §E2.1.162 p.1990], FPRound [DDI0553 rB.z §E2.1.168 p.1993], FPRoundInt
  [DDI0553 rB.z §E2.1.171 p.1994], FPUnpack [DDI0553 rB.z §E2.1.179 p.1999], FPProcessNaN
  [DDI0553 rB.z §E2.1.165 p.1991], FPProcessNaNs [DDI0553 rB.z §E2.1.166 p.1992], FPProcessNaNs3
  [DDI0553 rB.z §E2.1.167 p.1992], FPDefaultNaN [DDI0553 rB.z §E2.1.148 p.1985], FPProcessException
  [DDI0553 rB.z §E2.1.164 p.1991], FPCompare [DDI0553 rB.z §E2.1.145 p.1984], FPMaxNum/FPMinNum
  [DDI0553 rB.z §E2.1.158 p.1988] [DDI0553 rB.z §E2.1.160 p.1989], FPToFixed [DDI0553 rB.z §E2.1.176 p.1997],
  FPToFixedDirected [DDI0553 rB.z §E2.1.177 p.1998], FixedToFP [DDI0553 rB.z §E2.1.140 p.1982], FPHalfToSingle
  [DDI0553 rB.z §E2.1.154 p.1987], FPSingleToHalf [DDI0553 rB.z §E2.1.173 p.1996], FPAbs/FPNeg
  [DDI0553 rB.z §E2.1.141 p.1983] [DDI0553 rB.z §E2.1.163 p.1991], StandardFPSCRValue [DDI0553 rB.z §E2.1.395 p.2077],
  ExecuteFPCheck [DDI0553 rB.z §E2.1.127 p.1977].

### Not on the M33 (Armv8.1-M or excluded extensions)
- CSEL, CSINC, CSINV, CSNEG (+ aliases CINC, CINV, CNEG, CSET, CSETM): Armv8.1-M Main; on v8.0 the decode is CONSTRAINED
  UNPREDICTABLE [DDI0553 rB.z §C2.4.45 p.609] [DDI0553 rB.z §C2.3.3.1 p.509].
- CLRM: Armv8.1-M Main [DDI0553 rB.z §C2.4.36 p.594]; ESB: Armv8.1-M [DDI0553 rB.z §C2.4.62 p.638].
- LOB: LE/LETP, WLS/DLS/WLSTP/DLSTP, BF family [DDI0553 rB.z §C2.4.103 p.713] [DDI0553 rB.z §C2.4.492 p.1437]
  [DDI0553 rB.z §C2.4.20 p.567]; LCTP is MVE [DDI0553 rB.z §C2.4.67 p.646].
- MVE scalar long shifts (ASRL, LSLL, LSRL, SQSHL(L), UQSHL(L), SRSHR(L), URSHR(L), SQRSHR(L), UQRSHL(L))
  [DDI0553 rB.z §C2.4.13 p.555] and all vector (Q-register) ops [DDI0553 rB.z §C2.3.1.1.6 p.494].
- PACBTI: PAC, AUT, BTI, PACBTI, PACG, AUTG, BXAUT [DDI0553 rB.z §C2.4.28 p.583] [DDI0553 rB.z §C2.4.17 p.561].
- FP v8.1-only: VINS, VMOVX, VMOV GP<->half [DDI0553 rB.z §C2.4.359 p.1148] [DDI0553 rB.z §C2.4.405 p.1249]
  [DDI0553 rB.z §C2.4.389 p.1222]; VLDR/VSTR (System Register) [DDI0553 rB.z §C2.4.364 p.1160]; VSCCLRM
  [DDI0553 rB.z §C2.4.470 p.1383].
- CDE (CX1-3, VCX1-3) [DDI0553 rB.z §C2.3.1.1.1 p.491] [100230 r1p0-08 §2.3 p.23]: out of scope.
- TZ-later: SG [DDI0553 rB.z §C2.4.180 p.844], BXNS [DDI0553 rB.z §C2.4.29 p.584], BLXNS [DDI0553 rB.z §C2.4.27 p.581],
  TT/TTT/TTA/TTAT [DDI0553 rB.z §C2.4.254 p.964], VLLDM/VLSTM (Secure-only) [DDI0553 rB.z §C2.4.367 p.1174]
  [DDI0553 rB.z §C2.4.368 p.1177], _NS SYSm values [DDI0553 rB.z §C2.4.125 p.756]; interstating branches UNDEFINED in
  Non-secure [DDI0553 rB.z §C1.4.7 p.472].

## 3. UNPREDICTABLE cases (differential testing)

Harness rule: avoid or flag every encoding below (compare against the M33 rule only; Unicorn/QEMU may differ).

- PC (R15) as an UNPREDICTABLE source/destination: M33 raises UNDEFINSTR [100230 r1p0-08 §C.2 p.121]. Architectural
  options [DDI0553 rB.z §C1.4.3 p.468].
- SP (R13) used outside the allowed list [DDI0553 rB.z §C1.4.4 p.469] [DDI0553 rB.z §C1.4.4 p.470]: M33 raises
  UNDEFINSTR; SP[1:0] are RAZ/WI [100230 r1p0-08 §C.3 p.121]; same applies to stack-limit cases
  [100230 r1p0-08 §C.6 p.123].
- The board departs from these two rules: BX of SP or the pc and BLX of SP branch (BLX of the pc raises, as §C.7 says),
  REV, REV16, REVSH, RBIT, and CLZ of a first `Rm` of 13 or 15 read the second halfword's `Rm`, and PLD (register) of
  `Rm` 15 completes [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x2001_6482, tests/vectors/expected/bx-bxns.txt T1
  unpredictable-Rm-sp and -pc, blx-blxns.txt T1 unpredictable-Rm-sp, rev.txt T2 unpredictable-Rm-sp, clz.txt T1
  unpredictable-Rm-pc, pld-pldw-register.txt T1 unpredictable-Rm-pc]. Every other UNPREDICTABLE case the board
  answered is in [capture-queue item 4](../../capture-queue.md).
- LDM/STM lists: empty list = NOP, one register = loaded normally, SP in list = UNDEFINSTR, PC in STM list = UNDEFINSTR,
  PC in LDM list not last in IT = UNDEFINSTR [100230 r1p0-08 §C.4 p.122]. Arch: fewer than 2 registers or base in list
  with writeback is UNPREDICTABLE [DDI0553 rB.z §C2.4.76 p.660].
- Writeback with base in list: LDM -> base gets loaded value; STM -> stores the original base, then writes back the
  updated base [100230 r1p0-08 §C.4 p.122].
- VLDM/VSTM/VPUSH/VPOP beyond S31/D15: UNDEFINSTR [100230 r1p0-08 §C.4 p.122].
- Single load/store writeback with Rn == Rt: load -> base gets loaded value; store -> stores original base, then
  writeback [100230 r1p0-08 §C.11 p.126] [100230 r1p0-08 §C.11 p.127].
- RdHi == RdLo in long multiplies (SMULL, UMULL, SMLAL*, SMLALD*, SMLSLD*, UMAAL) and Rt == Rt2 in VMOV to two GP regs:
  UNDEFINSTR [100230 r1p0-08 §C.11 p.127]. Arch decode [DDI0553 rB.z §C2.4.269 p.983] [DDI0553 rB.z §C2.4.392 p.1226].
- LDRD/STRD: Rt == Rt2 (load), SP/PC as Rt/Rt2, writeback with Rn == Rt/Rt2 are UNPREDICTABLE
  [DDI0553 rB.z §C2.4.85 p.683] [DDI0553 rB.z §C2.4.229 p.922]. STREX with Rd == Rn or Rd == Rt is UNPREDICTABLE
  [DDI0553 rB.z §C2.4.230 p.924].
- IT block, M33 behavior [100230 r1p0-08 §C.7 p.123] [100230 r1p0-08 §C.7 p.124]:
  - B<cond>, CBZ/CBNZ, nested IT, CPS anywhere in IT: UNDEFINSTR.
  - B, BL, BX, TBB/TBH, PC-writing data-processing, LDR/LDM/POP to PC not last in IT: UNDEFINSTR. BLX PC: always
    UNDEFINSTR.
  - VCVTA/N/P/M, VMAXNM, VMINNM, VRINTA/N/P/M, VSEL in IT: executed as normal conditional instructions, although the ARM
    marks them UNPREDICTABLE in IT [DDI0553 rB.z §C2.4.331 p.1090] [DDI0553 rB.z §C2.4.471 p.1387].
- Branch into an IT block: CONSTRAINED UNPREDICTABLE [DDI0553 rB.z §C1.3.8 p.465].
- Unaligned: always faulting (UNALIGNED UsageFault) regardless of CCR: LDM/STM/PUSH/POP, LDRD/STRD, LDREX*/STREX*,
  LDA*/STL*, VLDM/VSTM/VLDR/VSTR, VPUSH/VPOP [DDI0553 rB.z §B7.6 p.228]. With CCR.UNALIGN_TRP = 1 also LDR/STR(T),
  LDRH/LDRSH/STRH(T), TBH [DDI0553 rB.z §B7.6 p.228] [DDI0553 rB.z §D1.2.9 p.1474].
- Unaligned to Device memory: M33 raises UNALIGNED UsageFault [100230 r1p0-08 §C.8 p.124]. Known oracle disagreement:
  QEMU 11.1.2 raises none there (target/arm/ptw.c:3301-3307). Address-space wrap-around: M33 wraps [100230 r1p0-08
  §C.8 p.124].
- Exclusives: monitor has no address tagging (granule = whole memory); PPB exclusives do not touch the monitor and
  STREX/STLEX there report success (0) [100230 r1p0-08 §C.9 p.125].
- Interrupt-continuable: LDM, LDMDB, STM, STMDB, PUSH, POP, VLDM, VSTM, VPUSH, VPOP [DDI0553 rB.z §B3.27.3 p.130]. M33:
  illegal ICI values -> INVSTATE on re-execution, also for LDM with base in list and ICI above base, and STM with
  writeback and base in list; INVSTATE outranks NOCP/UNDEFINSTR [100230 r1p0-08 §C.5 p.122] [100230 r1p0-08 §C.5 p.123].
- MSR with invalid mask/SYSm and MRS UNPREDICTABLE SYSm values [DDI0553 rB.z §C2.4.126 p.760]
  [DDI0553 rB.z §C2.4.125 p.756].
- CPS with neither I nor F set: CONSTRAINED UNPREDICTABLE, UNDEFINED or NOP (the other I/F restrictions apply only
  without the Main Extension) [DDI0553 rB.z §C2.4.43 p.606].
- Modified-immediate replicated form with zero byte [DDI0553 rB.z §C1.5.1 p.474].
- PC base with writeback: CONSTRAINED UNPREDICTABLE [DDI0553 rB.z §C1.4.3 p.468].
- Any instruction in a missing extension: UNDEFINSTR on M33 [100230 r1p0-08 §C.1 p.121].

## 4. Open points

- Answered on the board: should-be-bit violations. ARM permits UNDEFINED / NOP / ignore / UNKNOWN [DDI0553 rB.z §C1.2.3
  p.454]; the TRM Appendix C has no general rule for them [100230 r1p0-08 §C.11 p.126]. The board raises UNDEFINSTR for
  some bits and ignores the others, per bit ([capture-queue item 4](../../capture-queue.md)).
- UNCLEAR: generic coprocessor instructions (CDP/MCR/MRC/LDC/STC, CP0-7) on an STM32U585 build. The external coprocessor
  interface is optional [100230 r1p0-08 §1.3 p.11] and the CP-enable check comes before the extension check
  [DDI0553 rB.z §E2.1.46 p.1941]. Reading A: NOCP UsageFault. Reading B: UNDEFINSTR [100230 r1p0-08 §C.1 p.121].
  Simulator choice: reading A (human 2026-10-29, fp-and-stack-limit.md "Decisions"), for CP0-CP7, CP8-CP9, CP12-CP15 and
  the CDE space, with or without CP10 access; both instruction oracles agree (specs/archive/reviews/2026-10-30-fp-p0-probes.md at 922dd838
  finding 3, evidence, not proof). Queued for a hardware capture.
- Answered on the board: MSR with an unsupported mask/SYSm and MRS with an UNPREDICTABLE SYSm [DDI0553 rB.z §C2.4.126
  p.760]: neither raises; MRS of a reserved SYSm reads zero, MSR to one writes nothing; MSR of any mask writes a
  register other than the APSR whatever the mask, and the APSR the fields the mask selects, none of 00
  ([capture-queue item 4](../../capture-queue.md)).
- UNCLEAR: whether the TZ-off STM32U585 runs in Secure state (VLLDM/VLSTM available) or as a non-Security-Extension core
  [DDI0553 rB.z §C2.4.367 p.1174]. Needs RM0456; for v1, treat them as TZ-later.
- Answered on the board: an IT with firstcond == 1111. ARM allows UNDEFINED, NOP, or treat as AL [DDI0553 rB.z §C2.4.66
  p.644]; TRM C.7 lists only nested IT [100230 r1p0-08 §C.7 p.123]. The board sets ITSTATE, 1111 as AL ([capture-queue
  item 4](../../capture-queue.md)).
- Answered on the board: which FP words raise NOCP before UNDEFINSTR with CP10 disabled. Pseudocode order suggests NOCP
  first [DDI0553 rB.z §E2.1.46 p.1941]; TRM C.1 says UNDEFINSTR without stating the order [100230 r1p0-08 §C.1 p.121].
  The board raises NOCP first for every word that the encoding tables of Armv8.0-M allocate, the double-precision forms
  among them, and UNDEFINSTR for every other word of CP10 and CP11 (tests/vectors/results/undefined-fp.txt;
  [the spike's differences](../../../planned/floating-point/spikes/fp-vectors.md#the-differences)).
