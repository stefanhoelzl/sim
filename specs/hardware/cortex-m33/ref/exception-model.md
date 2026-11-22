# Exception model (Armv8-M Mainline, Cortex-M33)

Scope v1: Main Extension + DSP + FPv5 (single precision), Security Extension (TZ) treated as absent.
`TZ-later:` marks behavior that changes once the Security Extension is modeled. The exception
logic is transcribed 1:1 from the ARM pseudocode (specs/architecture/testing.md); every step list
below is a paraphrase of the cited function, keep the function names in code. Conventions: README.md.

## 1. Exception numbers and fixed priorities
- Numbers: Reset 1, NMI 2, HardFault 3, MemManage 4, BusFault 5, UsageFault 6, SecureFault 7
  (TZ-later), 8-10 reserved, SVCall 11, DebugMonitor 12, 13 reserved, PendSV 14, SysTick 15,
  external interrupt n = 16+n [DDI0553 rB.z §B3.9 p.80]. Same constants in `FaultNumbers`, with
  NoFault = 0 [DDI0553 rB.z §E2.1.136 p.1980].
- Fixed priorities: Reset -4, NMI -2, HardFault -1; all others configurable [DDI0553 rB.z §B3.9 p.80].
  TZ-later: Secure HardFault is -3 when AIRCR.BFHFNMINS = 1 [DDI0553 rB.z §E2.1.120 p.1971].
- `ExceptionPriority(n, isSecure, groupPri)`: reads SHPR1-3 / NVIC_IPR fields; reserved numbers give
  256; if groupPri, subpriority bits are removed (value minus value MOD (2 << PRIGROUP))
  [DDI0553 rB.z §E2.1.120 p.1971-1972].
- Architecture allows up to 496 external interrupts; omitted interrupts have RES0 control bits
  [DDI0553 rB.z §B3.9 p.81]. The M33 is configurable to 1-480 interrupts and 3-8 priority bits
  [100230 r1p0-08 §1.3 p.11]. STM32U585: SVD `nvicPrioBits` = 4 (manifest entry
  stm32u585-svd-dfp-3.2.0); IRQ count: see system-registers.md.
- Unimplemented low-order priority bits are RAZ/WI [DDI0553 rB.z §B3.9 p.82].

## 2. States, enables, priority model
- States: inactive, pending, active, active-and-pending; only asynchronous exceptions can be active
  and pending at once [DDI0553 rB.z §B3.13 p.93].
- No enable bit (always enabled): HardFault, NMI, SVCall, PendSV [DDI0553 rB.z §B3.10 p.83].
  `ExceptionEnabled` gives the full rule (MemManage/BusFault/UsageFault via SHCSR, SysTick and
  PendSV gated by debug masking, IRQs by NVIC enable) [DDI0553 rB.z §E2.1.118 p.1970].
- Pending/active storage: `SetPending`, `SetActive`, `IsActiveForState`
  [DDI0553 rB.z §E2.1.375 p.2072] [DDI0553 rB.z §E2.1.370 p.2071] [DDI0553 rB.z §E2.1.238 p.2024].
- A pending exception that is cleared before being taken may still be taken, but no later than the
  next context synchronization event [DDI0553 rB.z §B3.18 p.104].
- PRIGROUP split: group field = bits [7:PRIGROUP+1], subpriority = bits [PRIGROUP:0]; PRIGROUP 7
  leaves no group bits [DDI0553 rB.z §B3.13 p.93-94].
- Preemption needs a strictly lower group priority value than the current execution priority
  [DDI0553 rB.z §B3.13 p.93] [DDI0553 rB.z §B3.18 p.104].
- Choosing among pending exceptions: lowest group value, then lowest subpriority, then lowest
  exception number (TZ-later: then Secure first) [DDI0553 rB.z §B3.13 p.95]. Tie-break function:
  `ComparePriorities` [DDI0553 rB.z §E2.1.53 p.1943]. Whether PRIGROUP is applied inside the pending
  comparison tree is IMPLEMENTATION DEFINED; Arm recommends one tree without PRIGROUP
  [DDI0553 rB.z §B3.13 p.96].
- `PendingExceptionDetails()` is only declared (no body): it returns whether to take an exception,
  which number, and its Security state [DDI0553 rB.z §E2.1.324 p.2053-2054]. The simulator must
  implement it from the B3.13 rules above plus `ExecutionPriority`.
- `RawExecutionPriority`: start at `HighestPri()` = 256 [DDI0553 rB.z §E2.1.215 p.2016]; take the
  minimum `ExceptionPriority(i, -, TRUE)` over all active exceptions i >= 2
  [DDI0553 rB.z §E2.1.340 p.2063-2064].
- `ExecutionPriority` steps [DDI0553 rB.z §E2.1.128 p.1978-1979]:
  1. boosted = 256; 2. if BASEPRI != 0, boosted = BASEPRI with subpriority bits removed (PRIGROUP);
  3. if PRIMASK.PM, boosted = 0; 4. if FAULTMASK.FM, boosted = -1;
  5. result = min(boosted, RawExecutionPriority()).
  TZ-later: banked masks, AIRCR.PRIS (`RestrictedNSPri` = 0x80 [DDI0553 rB.z §E2.1.343 p.2064]),
  FAULTMASK_S giving -3.
- Masks boost only the group priority, never the subpriority [DDI0553 rB.z §B3.32 p.145].

## 3. Where exceptions are processed (top-level loop)
- `TopLevel` per tick: take reset if AIRCR.SYSRESETREQ; if not locked up, execute one instruction;
  commit PC/ITSTATE (`InstructionAdvance`) only if the instruction completed and no exception return
  is pending; then call `HandleExceptionTransitions`; leave lockup if the next PC is no longer
  0xEFFFFFFE [DDI0553 rB.z §E2.1.407 p.2082-2083].
- `HandleExceptionTransitions` [DDI0553 rB.z §E2.1.196 p.2011-2013]:
  1. If an exception return was pended by the instruction, run `ExceptionReturn`.
  2. On a fault during return: if it locks up, either (fault while tail-chaining) make the target
     exception active and lock up, or (fault while returning) set R0-R12/LR/XPSR UNKNOWN, consume the
     frame (`ConsumeExcStackFrame` with SPREALIGN assumed 0), IPSR = 0 or 3 by EXC_RETURN.Mode,
     FPCA = NOT FType, then `Lockup`; otherwise set HFSR.FORCED if escalated and pend the fault.
  3. Ask `PendingExceptionDetails`; if something is to be taken: if a stack frame is still on the
     stack (fault on return) use `TailChain`, else `ExceptionEntry`.
  4. If entry raised a fault, call `DerivedLateArrival`.
- Engine mapping: interrupts are sampled at block boundaries (specs/architecture/engine.md); the
  pended exception-return must be processed at the end of the instruction that loaded EXC_RETURN.

## 4. Exception entry
- Architected order of effects: stack return address + state context; (TZ-later) additional
  context; FP context or lazy reservation; LR = EXC_RETURN; clear IT and CONTROL.FPCA; set IPSR
  (Handler mode); CONTROL.SPSEL = 0; pending->active; EPSR.T and PC from the vector
  [DDI0553 rB.z §B3.18 p.104-105].
- Return address: faulting instruction for synchronous exceptions; next instruction for
  asynchronous ones and for SVCall (also when SVC escalates to HardFault); bit 0 is RES0
  [DDI0553 rB.z §B3.18 p.105].
- `ExceptionEntry`: call `PushStack`; only if it raised no fault call `ExceptionTaken(.., doTailChain
  = FALSE, IgnoreFaults_NONE, ..)` [DDI0553 rB.z §E2.1.119 p.1971].
- `PushStack` [DDI0553 rB.z §E2.1.335 p.2061-2062]:
  1. framesize = 0x20, plus 0x48 if CONTROL.FPCA (TZ-later: +0x40 callee FP when Secure and TS).
  2. Remember SP[2] as SPREALIGN; frameptr = (SP - framesize) with bit 2 cleared.
  3. Build RETPSR from XPSR with SPREALIGN (TZ-later: SFPA).
  4. Store R0,R1,R2,R3,R12,LR, return address (raw PC, no +4), RETPSR at 0x00..0x1C; stop at first
     fault.
  5. If FPCA: if FPCCR.LSPEN = 0, check CP10 access, store S0-S15 at 0x20.., FPSCR at 0x60, then
     the 0x64 slot (VPR only with MVE; IMPLEMENTATION DEFINED dummy write otherwise), then make the
     FP registers UNKNOWN; if LSPEN = 1, call `UpdateFPCCR(frameptr+0x20, TRUE)` (lazy).
  6. Write SP = frameptr via `_SP(.., excEntry=TRUE, ..)` (limit check, see section 10).
  7. Return partial EXC_RETURN = 0xFFFFFFF8 with S = 0, FType = NOT FPCA, Mode = (Thread ? 1 : 0).
- `ExceptionTaken(n, doTailChain, excIsSecure, ignoreFaults, excReturn)`
  [DDI0553 rB.z §E2.1.122 p.1973-1974]:
  1. (TZ-later: additional-context push via `PushCalleeStack`, DCRS handling.)
  2. EXC_RETURN.SPSEL = CONTROL.SPSEL of the target state (value before activation), ES = 0;
     LR = EXC_RETURN.
  3. R0-R3, R12, APSR/EPSR become UNKNOWN when TZ is absent (zeroed when TZ present).
  4. (AIRCR.IESB: synchronize BusFaults - RAS, not in v1 scope.)
  5. Fetch `Vector[n]`; if no fault (or faults ignored): `ActivateException`, `SCS_UpdateStatusRegs`,
     clear local exclusive monitor, set event register, ISB, EPSR.T = vector[0], branch to
     vector with bit 0 cleared.
  6. On fault: mark `inExcTaken`, `derivedFrom` = n.
- `ActivateException`: IPSR = n, EPSR.IT = 0, CONTROL.FPCA = 0, CONTROL.SPSEL = 0, masks and nPRIV
  unchanged, pending cleared, active set [DDI0553 rB.z §E2.1.16 p.1932-1933].
- `Vector[n]`: address = VTOR.TBLOFF:'0000000' + 4n, privileged read; a fault here is terminal
  [DDI0553 rB.z §E2.1.426 p.2091]. Table alignment: power of two, at least 128 bytes and at least
  4 x number of exceptions; entries beyond the alignment read an UNKNOWN entry
  [DDI0553 rB.z §B3.30 p.141-142]. Vector bit 0 clear -> INVSTATE UsageFault on the first handler
  instruction [DDI0553 rB.z §B3.30 p.142] [100230 r1p0-08 §2.7.1 p.29].
- M33: vector fetch runs in parallel with state saving [100230 r1p0-08 §2.7.1 p.28].
- Simulator choice (deterministic): for the UNKNOWN register values keep the old values; record the
  choice in code. Real-HW value: UNCLEAR (no source; check with HW capture).

## 5. Stack frames
- Full-descending stacks [DDI0553 rB.z §B3.19 p.106]; frame diagram [DDI0553 rB.z §B3.19 p.107].
- Basic frame (8 words): 0x00 R0, 0x04 R1, 0x08 R2, 0x0C R3, 0x10 R12, 0x14 LR, 0x18 return
  address, 0x1C RETPSR [DDI0553 rB.z §E2.1.335 p.2061].
- Extended FP frame (FPCA = 1): basic + S0-S15 at 0x20-0x5C, FPSCR at 0x60, 0x64 reserved
  (VPR slot) = 0x68 bytes [DDI0553 rB.z §E2.1.335 p.2061-2062].
- TZ-later: additional state context (integrity signature, reserved word, R4-R11; 0x28 bytes) below
  the state context, and additional FP context S16-S31 (0x40) [DDI0553 rB.z §E2.1.334 p.2060-2061]
  [DDI0553 rB.z §B3.23 p.123].
- SP not 8-byte aligned at entry: frame grows by 4 and RETPSR.SPREALIGN = 1
  [DDI0553 rB.z §B3.19 p.109]. After stacking the pushed stack is 8-byte aligned
  [DDI0553 rB.z §B3.8 p.79].
- Store order is not architected [DDI0553 rB.z §B3.19 p.113].
- RETPSR: N,Z,C,V,Q [31:27], IT/ICI [26:25]+[15:10], T [24], B [21] (PACBTI, absent), SFPA [20]
  (TZ-later), GE [19:16], SPREALIGN [9], Exception [8:0] [DDI0553 rB.z §D1.2.221 p.1817-1818].

## 6. Lazy FP state preservation
- With FPCA = 1 at entry: FPCCR.LSPEN = 0 -> stack now; = 1 -> reserve space, set FPCAR to the S0
  slot, LSPACT = 1 and record USER/THREAD/HFRDY/MMRDY/BFRDY/UFRDY/MONRDY/SPLIMVIOL
  [DDI0553 rB.z §B3.19 p.109-110]. Function: `UpdateFPCCR` [DDI0553 rB.z §E2.1.418 p.2086-2087].
- `ExecuteFPCheck` (called by FP instructions): `PreserveFPState`; then if FPCCR.ASPEN and FPCA = 0,
  set FPCA = 1 and FPSCR = FPDSCR [DDI0553 rB.z §E2.1.127 p.1977-1978].
- `PreserveFPState`: if LSPACT, check CP10 for the recorded privilege, write S0-S15 and FPSCR to
  FPCAR (skipped on SPLIMVIOL), route faults through `TakePreserveFPException`, then make FP regs
  UNKNOWN and clear LSPACT [DDI0553 rB.z §E2.1.331 p.2058-2060].
- `TakePreserveFPException`: escalation decided by the FPCCR *RDY bits, not current priority;
  lockup when HFRDY = 0 and the fault cannot preempt [DDI0553 rB.z §E2.1.401 p.2079-2080]
  [DDI0553 rB.z §B3.31 p.143] [DDI0553 rB.z §B3.33 p.147].
- `ActiveFPState` [DDI0553 rB.z §E2.1.17 p.1933]. M33: lazy save is interruptible and restarts after
  the preempting exception returns [100230 r1p0-08 §6.2.4 p.52].

## 7. EXC_RETURN
- Fields: PREFIX [31:24] = 0xFF; [23:7] RES1; S [6]; DCRS [5]; FType [4] (0 = extended frame);
  Mode [3] (1 = Thread); SPSEL [2]; [1] RES0; ES [0] [DDI0553 rB.z §D1.2.96 p.1628-1629].
- Without TZ: S and ES must be 0 and DCRS 1, else UNPREDICTABLE; FType 0 needs FP
  [DDI0553 rB.z §D1.2.96 p.1628-1629] [DDI0553 rB.z §E2.1.420 p.2089].
- Derived v1 values (S=0, DCRS=1, ES=0; derived from the field list, not a quoted table):
  basic frame 0xFFFFFFB0 (Handler), 0xFFFFFFB8 (Thread, MSP), 0xFFFFFFBC (Thread, PSP);
  extended frame 0xFFFFFFA0 / 0xFFFFFFA8 / 0xFFFFFFAC.
- EXC_RETURN.SPSEL copies CONTROL.SPSEL of the exception's state at entry, independent of Mode
  [DDI0553 rB.z §E2.1.122 p.1973] (known Renode bug area, testing.md).
- UNCLEAR: whether the STM32U585 with TZEN = 0 behaves as `HaveSecurityExt()` = FALSE (values above)
  or as a TZ core running Secure-only (S = 1, ES = 1 values). Needs RM0456 / PM0264 + HW capture.

## 8. Exception return
- Starts only in Handler mode when POP/LDM with PC, LDR to PC, BX (TZ-later: BXNS) loads a value
  with prefix 0xFF; in Thread mode, from the vector table, or by other instructions the value is a
  plain address [DDI0553 rB.z §B3.22 p.118]. `IsReturn` [DDI0553 rB.z §E2.1.263 p.2033].
- `BranchReturn` -> `PendReturnOperation` records the value; the return runs after the instruction
  completes, so e.g. POP still updates SP even if the return faults
  [DDI0553 rB.z §E2.1.34 p.1937-1938] [DDI0553 rB.z §E2.1.325 p.2054] [DDI0553 rB.z §E2.1.196 p.2011-2012].
- `ExceptionReturn(excReturn)` [DDI0553 rB.z §E2.1.121 p.1972-1973]:
  1. `ValidateExceptionReturn`; on fault return it.
  2. CONTROL.SPSEL = EXC_RETURN.SPSEL; `DeActivate(IPSR)`.
  3. If FP present, FPCCR.CLRONRET = 1 and CONTROL.FPCA = 1: if a lazy save is still pending (FPCCR_S.LSPACT)
     the pseudocode returns a SecureFault (LSERR) instead (TZ-later); otherwise it clears the FP registers
     (`InvalidateFPRegs`). The CP10 access check (`CheckCPEnabled(10, ..)`, NOCP fault) before the clear runs
     only when `HasArchVersion(Armv8p1)` [DDI0553 rB.z §E2.1.121 p.1972]. The Cortex-M33 is Armv8.0-M with
     the Main Extension [100230 r1p0-08 §1.2 p.9], so on the M33 no NOCP check happens here: CLRONRET clears
     the registers even when CPACR.CP10 denies access.
  4. If tail-chaining supported and `PendingExceptionDetails` says take: `TailChain`, done.
  5. If returning to Thread, SCR.SLEEPONEXIT = 1 and no active exception left: `SleepOnExit`.
  6. `PopStack`; if no fault: clear local monitor, set event register, ISB.
- `ValidateExceptionReturn`: UNPREDICTABLE checks on reserved bits; returning from an exception that
  is not active -> DeActivate it anyway, restore SPSEL, raise INVPC UsageFault (escalates if needed)
  [DDI0553 rB.z §E2.1.420 p.2089-2090] [DDI0553 rB.z §B3.22 p.118].
- `DeActivate`: if raw priority is -1 clear HardFault active, if -2 clear NMI active, else clear the
  returning exception; when raw priority >= 0 also clear FAULTMASK
  [DDI0553 rB.z §E2.1.91 p.1953-1954] [DDI0553 rB.z §B3.32 p.145].
- `PopStack(excReturn)` [DDI0553 rB.z §E2.1.330 p.2056-2058]:
  1. SP = SP_main/SP_process by Mode and CONTROL.SPSEL; frame not 8-aligned -> UNPREDICTABLE
     ([DDI0553 rB.z §B3.8 p.78]: CONSTRAINED, use raw or aligned value).
  2. Load R0-R3, R12, LR, return address, RETPSR; branch to return address (bit 0 dropped).
  3. INVPC UsageFault if (Mode = Handler) equals (RETPSR.Exception = 0).
  4. Unsupported IPSR number -> IPSR UNKNOWN.
  5. FType = 0: if LSPACT just clear it; else check CP10, load S0-S15, FPSCR; FPCA = NOT FType.
  6. If no fault, `ConsumeExcStackFrame(excReturn, RETPSR.SPREALIGN)` (0x20 or 0x68 bytes, OR the
     realign bit) [DDI0553 rB.z §E2.1.62 p.1947].
  7. Restore GE, IPSR, EPSR.T, APSR[31:27], IT/ICI (`SetITSTATEAndCommit`).
- Unstacking is never stack-limit checked [DDI0553 rB.z §B3.21 p.116].
- Unstacking faults behave like a load in the returned-to context [DDI0553 rB.z §B3.22 p.121].

## 9. Tail-chaining, late arrival, derived exceptions
- Tail-chain: on return, a pending exception that beats the priority being returned to is taken
  without unstacking [DDI0553 rB.z §B3.26 p.127]. Tail-chaining of asynchronous exceptions is an
  IMPLEMENTATION DEFINED optimization [DDI0553 rB.z §B3.26 p.127]; the M33 supports it
  [100230 r1p0-08 §1.4.4 p.14].
- `TailChain(n, excIsSecure, excReturn)`: force PREFIX = 0xFF (FType = 1 without FP), then
  `ExceptionTaken(n, TRUE, ..)` - no `PushStack` [DDI0553 rB.z §E2.1.400 p.2079].
- Late arrival: the entry sequence started for the original exception is reused for a higher
  priority one; the original stays pending [DDI0553 rB.z §B3.24 p.124]. Mandatory for derived
  exceptions, IMPLEMENTATION DEFINED for asynchronous ones [DDI0553 rB.z §B3.24 p.124].
- `DerivedLateArrival(pePri, peNum, .., deInfo, oeNum, ..)` [DDI0553 rB.z §E2.1.103 p.1962-1963]:
  1. If the derived fault is terminal (vector fetch): if it cannot beat the original, complete
     `ExceptionTaken(oe, IgnoreFaults_ALL)` and `Lockup`; else target = derived.
  2. Else if derived beats original (`ComparePriorities`): target = derived.
  3. Else if derived requires lockup: take original with faults ignored, then `Lockup`;
     else target = original.
  4. Set HFSR.FORCED if escalated; pend the derived exception.
  5. `ExceptionTaken(target, deInfo.inExcTaken, .., IgnoreFaults_STACK)`; recurse on new faults.
- Derived exception with priority >= preempted priority escalates to HardFault or locks up;
  DebugMonitor is ignored [DDI0553 rB.z §B3.24 p.124] [DDI0553 rB.z §B3.25 p.126].
- Stacking faults (MemManage, BusFault, STKOF) may abandon the rest of the stacking
  [DDI0553 rB.z §B3.19 p.108].

## 10. Faults, escalation, lockup
- `CreateException(n, ..)` -> `ExceptionDetails`: synchronous faults escalate to HardFault when
  disabled or when their priority >= execution priority; a synchronous HardFault that must escalate
  sets `lockup` [DDI0553 rB.z §E2.1.78 p.1949-1950] [DDI0553 rB.z §E2.1.117 p.1969-1970].
- Async BusFault: escalates only if disabled, never locks up [DDI0553 rB.z §E2.1.117 p.1969]
  [DDI0553 rB.z §B3.33 p.146]; `RaiseAsyncBusFault` [DDI0553 rB.z §E2.1.338 p.2063].
- `HandleException(info)`: lockup, or set HFSR.FORCED / HFSR.DEBUGEVT, pend the fault, and end the
  instruction if `termInst` [DDI0553 rB.z §E2.1.195 p.2011]. `MergeExcInfo` keeps the terminal or
  higher-priority fault [DDI0553 rB.z §E2.1.303 p.2046].
- Escalated (not pended) fault keeps the original return-address rule and sets HFSR.FORCED
  [DDI0553 rB.z §B3.31 p.143]. Fault cause bits per exception: [DDI0553 rB.z §B3.12 p.90-91];
  register details in system-registers.md.
- SVC: `CallSupervisor` -> `CreateException(SVCall)` + `HandleException`; SVCall can escalate but
  does not terminate the instruction [DDI0553 rB.z §E2.1.38 p.1939] [DDI0553 rB.z §E2.1.117 p.1969].
- Lockup: `Lockup(termInst)` sets LockedUp and PC = 0xEFFFFFFE [DDI0553 rB.z §E2.1.274 p.2035].
  Exit only by reset, debug entry, or NMI preemption; return address then 0xEFFFFFFE
  [DDI0553 rB.z §B3.33 p.146]. Lockup during instruction execution does not change pending/active
  state or HFSR.FORCED [DDI0553 rB.z §B3.33 p.147]. Reset vector/SP fetch fault -> lockup with
  HardFault active [DDI0553 rB.z §B3.33 p.148] [DDI0553 rB.z §E2.1.402 p.2081]. Stacking-fault and
  return-fault lockup states [DDI0553 rB.z §B3.33 p.148-150].
- Vector-fetch HardFault: sets HFSR.VECTTBL; on Armv8.0-M it is IMPLEMENTATION DEFINED whether
  HFSR.FORCED is also set [DDI0553 rB.z §B3.12 p.91] - UNCLEAR for M33 r0p1/r1p0.
- Stack limit (STKOF) on entry: SP is set to the limit, UsageFault STKOF raised, stores below the
  limit skipped (`_SP`, `Stack`, `ViolatesSPLim`) [DDI0553 rB.z §E2.1.12 p.1931]
  [DDI0553 rB.z §E2.1.394 p.2077] [DDI0553 rB.z §E2.1.432 p.2093] [DDI0553 rB.z §B3.21 p.115-116].
  Instruction-level rules: registers-and-modes.md.

## 11. Masks (PRIMASK / FAULTMASK / BASEPRI)
- PRIMASK -> execution priority 0; FAULTMASK -> -1; BASEPRI (1..max) -> that value
  [DDI0553 rB.z §B3.32 p.144]. Exception entry leaves them unchanged [DDI0553 rB.z §E2.1.16 p.1932].
- FAULTMASK cleared on any return with raw priority >= 0 (not from NMI/HardFault)
  [DDI0553 rB.z §B3.32 p.145] [DDI0553 rB.z §E2.1.91 p.1954].
- FAULTMASK can only be set when execution priority > -1 (MSR and CPSID f)
  [DDI0553 rB.z §C2.4.126 p.763] [DDI0553 rB.z §C2.4.43 p.607]. BASEPRI_MAX writes only raise
  priority [DDI0553 rB.z §C2.4.126 p.763]. Unprivileged writes are ignored (same pages).
- CPSID takes effect for following instructions; CPSIE only after a context synchronization event
  [DDI0553 rB.z §B3.32 p.145].

## 12. Sleep and events (WFI / WFE / SEV / SLEEPONEXIT)
- Event register: set by WFE wakeup events, exception entry and exception return; cleared by reset;
  not software-visible [DDI0553 rB.z §B2.1.1 p.63-64].
- WFE: if event set, clear it and continue; else may sleep until a wakeup event: SEV, interrupt
  going from inactive to pending when SCR.SEVONPEND = 1, an exception that would preempt (masks included), debug event, reset
  [DDI0553 rB.z §B2.1.1 p.63].
- WFI: may sleep until reset, debug event, or an asynchronous exception that would preempt when
  PRIMASK is treated as 0 [DDI0553 rB.z §B2.1.2 p.64].
- Sleep-on-exit: on return to Thread with SLEEPONEXIT = 1 and no active exception left; wakeup like
  WFI; the exact point is IMPLEMENTATION DEFINED [DDI0553 rB.z §B2.2 p.66]
  [DDI0553 rB.z §E2.1.121 p.1973].
- `WaitForEvent`, `WaitForInterrupt`, `SleepOnExit`, `SendEvent`, `SetEventRegister`,
  `ClearEventRegister` are declarations only [DDI0553 rB.z §E2.1.435 p.2094]
  [DDI0553 rB.z §E2.1.436 p.2094] [DDI0553 rB.z §E2.1.384 p.2074] [DDI0553 rB.z §E2.1.368 p.2071].

## 13. Reset
- `TakeReset`: state, `ResetRegs`, LR = 0xFFFFFFFF, IT = 0, all exceptions inactive, clear monitor
  and event register, R0-R12 UNKNOWN, xSPLIM = 0, load SP_main from vector 0 and PC/EPSR.T from
  vector 1 (load order IMPLEMENTATION DEFINED), PSP UNKNOWN [DDI0553 rB.z §E2.1.402 p.2080-2081].

## 14. Interrupt lines (NVIC inputs)
The rule the core's line logic follows for the external interrupt lines `irq[n]`. The core reads the lines at its
own steps (`on_event`), from a store of each line's level and its last changes: no reaction runs in the line's
instant, and the lines have no sampling `k` (`C-nvic-k`: no `k`, polled and noted).

### When a line pends
- One rule holds for every line; the architecture has no per-line type. The pending state is set when the input is
  HIGH while the interrupt is not active (and no write to NVIC_ICPRn clears it at the same time), or when the input
  goes from LOW to HIGH while the interrupt is active [DDI0553 rB.z §B12.2 p.294 (RGYCN)].
- Level-sensitive and pulse behavior both follow from it: a level held high pends again when the handler returns; a
  pulse pends once, however many pulses arrive before the handler is entered, and a pulse after entry pends again
  (active and pending) [DDI0553 rB.z §B12.2 p.294 (IWTFS)] [PM0264 r8 §4.2.10.1 p.182].
- The NVIC samples a pulse on the rising edge of the processor clock; a pulse must stay asserted for at least one
  clock cycle for the NVIC to detect and latch it [PM0264 r8 §4.2.10 p.182]. Some implementations hold pulses long
  enough for the PE to sample them [DDI0553 rB.z §B12.2 p.294 (IHVQQ)]. The TRM adds nothing on the line
  interface: it names the NVIC's functions and registers, not its sampling [100230 r1p0-08 §1.4.4 p.14]
  [100230 r1p0-08 §2.7.1 p.28] [100230 r1p0-08 §5.1.1 p.47].
- The latch is sticky: the pending state stays until exception entry makes the interrupt active, or a write to
  NVIC_ICPRn clears it; that write leaves an inactive interrupt whose line is still high pending
  [PM0264 r8 §4.2.10.1 p.182] [DDI0553 rB.z §B12.2 p.294]. A disabled interrupt still pends
  [DDI0553 rB.z §B12.2 p.294 (IBLWR)] [PM0264 r8 §4.2.11 p.182].
- The exception return samples the line again: a line still high pends the interrupt again
  [PM0264 r8 §4.2.10.1 p.182].

### Pulses, and which side an edge falls on
The line logic takes each high interval of a line since the core's last step: a rise at `r` and the fall at `f`
that ends it, or the step's own instant for a line still high.
- A high interval that encloses a processor clock edge `e` with `r < e <= f` is seen by the NVIC; in counts of the
  anchored `processor_clock`, `value_at(f) > value_at(r)`. A rise seen this way is a LOW to HIGH transition: it pends
  the interrupt whether or not the interrupt is active.
- An edge at the rise instant `r` samples the old, low level, and an edge at the fall instant `f` samples the high
  level: an edge samples the level held just before it. Model decision, because the documents are silent on a
  change and an edge at one instant: the same side as the framework's sampled inputs, which capture a change at the
  first edge after it, and as GPDMA-072-request-presence ("a line that rises at t is first seen at `next(t)`").
- A pulse with no edge in `(r, f]`, shorter than one processor clock cycle, doesn't pend
  [PM0264 r8 §4.2.10 p.182]. A pulse while the processor clock is stopped encloses no edge and doesn't pend; a level
  still high pends at the next step. The U585 has no WIC [PM0264 r8 §2.2 p.20].
- A line still high at the step pends by the level rule, even when no edge lies between its rise and the step (a
  rise at the step's own instant). Model decision: the step is where the core takes the pend, the instant at which
  the reaction in the line's instant set it; against an edge-exact NVIC this is at most one processor cycle early,
  inside the entry latency, which no document gives ([timing notes](timing-notes.md) section 5; its section 4 step 3
  measures it).
- Several pulses before one step all count. The store keeps each line's level and its last four change instants; a
  fifth change wakes the core's line logic in that instant, which takes the four buffered changes by this rule on its
  processor clock and pends what they give, and the store then takes the fifth. No pulse is merged or lost, and
  nothing pends that this rule wouldn't pend. The wake runs the line logic only: the exception entry stays at the
  step.

### Timing as the core sees it
- From a line change to exception entry: a change during a run ends the block, and the core takes the interrupt in
  the `on_event` of that stop; a change outside a run gives the next step an `on_event(Pending)`
  (`specs/architecture/core-machine.md`, "Interrupts and faults"). The core runs its line logic for the noted lines
  first in that `on_event`, at the position where the reaction set the pend, and takes the exception before its next
  instruction, with the entry cycles of [timing notes](timing-notes.md) section 5.
- Between a change and the core's next step, ISPR, ICSR (`VECTPENDING`, `ISRPENDING`) and every register derived
  from the pending state read the pending state plus each noted line this rule pends: a seen rise, active or not, or
  a high level of an inactive interrupt. A debugger read in that window shows the line pending; the guest can't read
  in it, because the step comes before its next instruction.
- WFI wakes on an interrupt that would preempt with PRIMASK treated as 0, and WFE with SCR.SEVONPEND = 1 on an
  interrupt that goes from inactive to pending (section 12) [PM0264 r8 §2.7.2 p.47] [PM0264 r8 §3.11.16 p.159]. A
  noted line marks the core changed, so a sleeping core gets its `on_event(Pending)` in the line's instant and
  wakes there if the line pends such an interrupt. A pulse this rule doesn't pend wakes nothing.

### What changes against a reaction in the line's instant
No interrupt timing the guest sees changes for a line that stays high for at least one processor clock cycle: the
pend lands at the same step, and the exception at the same instruction boundary. One behavior changes: a pulse with
no processor clock edge in `(r, f]` doesn't pend, where the reaction pended every delivered rise
[PM0264 r8 §4.2.10 p.182]. No test in the tree drives such a pulse; the tests of the rule are new (two pulses before
one step with only the first covering an edge; three short pulses with and without an edge, the overflow wake
included). The tests that name the reaction's delivery frames or its touched slot change by form, not by instant:
`interrupt_lines_and_stir_pend_interrupts`, `interrupt_lines_pend_their_interrupts`,
`the_cores_on_event_joins_the_instant_of_its_time`, and the `delivery` frames of `boundary_tests.rs` and
`profile_models.rs`.

## Open points
- UNCLEAR: STM32U585 TZEN = 0 vs `HaveSecurityExt()` (section 7) - largest risk for EXC_RETURN.
- UNCLEAR: M33 choices for IMPLEMENTATION DEFINED items: late arrival of async interrupts, FORCED on
  vector-fetch fault, store order and partial stacking after a fault, VPR-slot dummy write. Arm's
  DDI0624/DDI0625 fault-ordering spreadsheets are referenced [DDI0553 rB.z §B3.18 p.105] but not in
  the manifest.
- UNCLEAR: register values left UNKNOWN on entry/lockup - decide by HW golden capture.
