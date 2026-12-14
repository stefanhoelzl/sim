# Debug: Debug Control Block, DFSR, debug events, FPB (Cortex-M33, no Security Extension)

What the simulator needs to model for Armv8-M debug on the U585's Cortex-M33: the DCB registers (DHCSR, DCRSR,
DCRDR, DEMCR, DSCSR, DAUTHCTRL), DFSR, the debug event rules (halt, step, BKPT, vector catch, DebugMonitor) and
the FPB. Written per `.claude/skills/distill-reference/SKILL.md`.
Sources (manifest ids): `ddi0553-bz`, `trm100230-r1p0-08`, `rm0456-r7`, `pm0264-r8`. Citation format as in
README.md; RM0456 and PM0264 page = printed page = PDF page.
Model assumptions: TZEN = 0 means `HaveSecurityExt()` = FALSE (tzen0.md); Main Extension present; the M33 is a
v8.0-M core without UDE/PMU/MVE/PACBTI (ID_DFR0.UDE = 0, see §7), so fields marked "Armv8.1-M" are RES0.
U585 configuration numbers (comparator counts, reset values) are in u585-core-config.md §8.

## 0. Debug architecture levels and what the M33 implements

- The DebugMonitor exception always exists with the Main Extension; Halting debug, FPB, DWT, ITM, ETM are
  optional, and FPB/DWT/ITM/ETM need Halting debug [DDI0553 rB.z §B13.1 p.297].
- "Basic" debug level (Main Extension) = DAP + ROM table, DHCSR/DCRSR/DCRDR + halting bits of DEMCR, FPB with at
  least 2 breakpoints, DWT with at least one watchpoint and DWT_PCSR [DDI0553 rB.z §B13.1 p.298]. "Minimum" level
  has only DebugMonitor/BKPT/DFSR; then DHCSR/DCRSR/DCRDR and the halting parts of DFSR/DEMCR are RES0 and ID_DFR0
  is RAZ [DDI0553 rB.z §B13.1 p.297] [DDI0553 rB.z §B13.1 p.298].
- M33 build options: minimal debug (no Halting debug), reduced set (2 DWT + 4 FPB comparators) or full set
  (4 DWT + 8 FPB comparators) [100230 r1p0-08 §1.3 p.11]. The M33 implements FPB architecture v2.0
  [100230 r1p0-08 §1.6 p.17]. The U585 has the full set (u585-core-config.md §8).
- Debug resources in the SCS are the DCB (0xE000EDF0-0xE000EEFF) and debug controls in the SCB; ITM 0xE0000000,
  DWT 0xE0001000, FPB 0xE0002000, ROM table 0xE00FF000 [DDI0553 rB.z §B13.1.2 p.301]. SCB debug items are
  ICSR.ISRPREEMPT, ICSR.ISRPENDING and DFSR [DDI0553 rB.z §B13.2.2 p.306].
- Debug state = PE halted; Non-debug state = not halted [DDI0553 rB.z §B13.1.1 p.300].

## 1. Debug Control Block

All DCB registers below are privileged-only (unprivileged access faults) and not banked [DDI0553 rB.z §D1.2.39
p.1531] [DDI0553 rB.z §D1.2.34 p.1513] [DDI0553 rB.z §D1.2.33 p.1512] [DDI0553 rB.z §D1.2.37 p.1522]. The
0xE002xxxx `_NS` aliases are Secure-software-only; with no Security Extension see tzen0.md.

Reset terms: a Cold reset (power-on) always includes a Warm reset; fields with a Cold-reset value keep it over
a Warm reset unless a Warm-reset value is given; AIRCR.SYSRESETREQ requests a Warm reset
[DDI0553 rB.z §B1.1 p.61].

### 1.1 DHCSR - 0xE000EDF0, RW, word access only

- Present only with Halting debug, else RES0 [DDI0553 rB.z §D1.2.39 p.1531]. It is IMPLEMENTATION DEFINED
  whether software sees it at all or reads RES0 [DDI0553 rB.z §D1.2.39 p.1531]. Not found in 100230 / PM0264
  which choice the M33 / U585 makes.
- Read and write layouts differ: bits [31:16] are status (S_*) on read and the key DBGKEY on write
  [DDI0553 rB.z §D1.2.39 p.1531].
- **DBGKEY [31:16], write:** only a write with 0xA05F here updates bits [15:0]; any other key value makes the
  whole write ignored [DDI0553 rB.z §D1.2.39 p.1531] [DDI0553 rB.z §D1.2.39 p.1532].
- Read-side status bits:
  - [31:27] RES0 [DDI0553 rB.z §D1.2.39 p.1532].
  - **S_RESTART_ST [26]**: sticky, set when the PE handles a request to clear C_HALT (debugger write 1->0 or
    external restart); clears on read; UNKNOWN when C_DEBUGEN = 0; whether it sets when clearing C_HALT while not
    halted is UNPREDICTABLE [DDI0553 rB.z §D1.2.39 p.1532]. Pseudocode sets it when leaving Debug state
    [DDI0553 rB.z §E2.1.407 p.2083].
  - **S_RESET_ST [25]**: sticky "reset since last DHCSR read"; clears on read; set to 1 by a Warm reset (so by
    every reset) [DDI0553 rB.z §D1.2.39 p.1532].
  - **S_RETIRE_ST [24]**: sticky "at least one instruction retired since last read"; clears on read; UNKNOWN after
    Warm reset [DDI0553 rB.z §D1.2.39 p.1532]. Set in `InstructionAdvance` for every retired instruction
    [DDI0553 rB.z §E2.1.228 p.2020].
    Model: the read compares a position made of the cycles of finished runs and the time elapsed in the current run
    up to the access instant, so two reads inside one run differ and the bit does not depend on where runs are split
    (specs/architecture/testing.md "System tests: the engine configurations and the system"). Exception-entry cycles are not instructions and are not counted.
  - S_FPD [23]: RES0 without Armv8.1-M [DDI0553 rB.z §D1.2.39 p.1533].
  - S_SUIDE [22], S_SDE [20]: RES0 without the Security Extension [DDI0553 rB.z §D1.2.39 p.1533]. S_NSUIDE [21]:
    RES0 without Armv8.1 + UDE [DDI0553 rB.z §D1.2.39 p.1533].
  - **S_LOCKUP [19]**: 1 while the PE is in Lockup; only a DAP (debugger) read can see 1; cleared when the PE
    enters Debug state [DDI0553 rB.z §D1.2.39 p.1534].
  - **S_SLEEP [18]**: PE is sleeping; the debugger must set C_HALT or wait for a wakeup to regain control
    [DDI0553 rB.z §D1.2.39 p.1534].
  - **S_HALT [17]**: PE is in Debug state [DDI0553 rB.z §D1.2.39 p.1534].
  - **S_REGRDY [16]**: 0 = DCRSR transfer in progress, 1 = done or none pending; valid only in Debug state, else
    UNKNOWN; UNKNOWN after Warm reset [DDI0553 rB.z §D1.2.39 p.1534]. `Halt()` sets it to 1 on entry to Debug
    state [DDI0553 rB.z §E2.1.192 p.2011].
  - [15:7] RES0 on read [DDI0553 rB.z §D1.2.39 p.1531].
- Control bits (read and write, with DBGKEY on write):
  - C_PMOV [6]: RES0 without Armv8.1 + PMU [DDI0553 rB.z §D1.2.39 p.1535]. [4] RES0 [DDI0553 rB.z §D1.2.39
    p.1535].
  - **C_SNAPSTALL [5]**: lets the debugger force an imprecise entry to Debug state (stalled load/store
    abandoned); memory state becomes UNPREDICTABLE, so the system must be reset before leaving Debug state; only
    defined if the same write also sets C_DEBUGEN and C_HALT; ignored (effective 0) when C_DEBUGEN = 0 or
    `HaltingDebugAllowed()` is FALSE; may be RAZ/WI (IMPLEMENTATION DEFINED); Cold reset 0
    [DDI0553 rB.z §D1.2.39 p.1535]. The architecture does not guarantee entry [DDI0553 rB.z §D1.2.39 p.1535].
  - **C_MASKINTS [3]**: masks PendSV, SysTick and external interrupts (never NMI, never faults); ignored (effective
    0) when C_DEBUGEN = 0 or halting not allowed; reads UNKNOWN when C_DEBUGEN = 0; Cold reset UNKNOWN
    [DDI0553 rB.z §D1.2.39 p.1535] [DDI0553 rB.z §D1.2.39 p.1536]. A write that changes it is UNPREDICTABLE
    unless the PE is halted (S_HALT = C_HALT = 1) and the write keeps C_HALT = 1, or debug is off and the write
    writes 0 - i.e. never clear C_HALT and change C_MASKINTS in one write [DDI0553 rB.z §D1.2.39 p.1536].
    Implemented by `DebugCanMaskInts()` inside `ExceptionEnabled()` for PendSV, SysTick and IRQs
    [DDI0553 rB.z §E2.1.93 p.1954] [DDI0553 rB.z §E2.1.118 p.1970].
  - **C_STEP [2]**: single-step enable; changing it is UNPREDICTABLE unless halted, or debug off / C_STEP already
    0 and writing 0; ignored when C_DEBUGEN = 0 or halting not allowed; reads UNKNOWN when C_DEBUGEN = 0; Cold
    reset UNKNOWN [DDI0553 rB.z §D1.2.39 p.1536].
  - **C_HALT [1]**: write 1 = halt request, write 0 = leave Debug state; the PE itself sets it when a debug event
    pends entry to Debug state; ignored when C_DEBUGEN = 0 or halting not allowed; reads UNKNOWN when C_DEBUGEN = 0;
    **Warm reset 0** [DDI0553 rB.z §D1.2.39 p.1536] [DDI0553 rB.z §D1.2.39 p.1537].
  - **C_DEBUGEN [0]**: enables Halting debug; debugger read/write, **software writes ignored**; **Cold reset 0**
    (survives Warm reset); when 0 the PE behaves as if C_MASKINTS/C_STEP/C_HALT are 0 and S_RESTART_ST,
    C_MASKINTS, C_STEP, C_HALT read UNKNOWN; a debugger write that sets it must write C_MASKINTS = 0
    [DDI0553 rB.z §D1.2.39 p.1537].
- Software (not only the debugger) can raise a halt request: a software write setting C_HALT while C_DEBUGEN = 1
  is an asynchronous Halt request debug event [DDI0553 rB.z §B13.4.1 p.323].
- Reset value: the M33 TRM lists DHCSR reset as 0x00000000 [100230 r1p0-08 §9.1.5 Table 9-4 p.69], but
  the architecture sets S_RESET_ST to 1 on every Warm reset and leaves S_RETIRE_ST, S_REGRDY, C_STEP, C_MASKINTS
  UNKNOWN [DDI0553 rB.z §D1.2.39 p.1532] [DDI0553 rB.z §D1.2.39 p.1534] [DDI0553 rB.z §D1.2.39 p.1536]. Model
  choice: control bits [5:0] = 0 after Cold reset (TRM), S_RESET_ST = 1 after any reset (ARM). The board, after a
  Warm reset with a debugger attached, reads S_RESET_ST = 1 and keeps C_DEBUGEN and C_MASKINTS, clearing C_HALT
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/board.md at `983c36404`]; the values are in
  [u585-core-config.md](u585-core-config.md#8-debug-configuration-on-the-stm32u585). The Cold reset value after a
  power-on without a debugger isn't read yet.

### 1.2 DCRSR - 0xE000EDF4, write-only; DCRDR - 0xE000EDF8, RW

- DCRSR: debugger-only (RES0 to software); writes while not in Debug state are ignored; a write selects the
  register (REGSEL [7:0]), the direction (REGWnR [16]: 0 read, 1 write) and starts the transfer; [31:17] and
  [15:8] RES0 [DDI0553 rB.z §D1.2.34 p.1513]. TRM reset: UNKNOWN [100230 r1p0-08 §9.1.5 Table 9-4 p.69].
- REGSEL encoding [DDI0553 rB.z §D1.2.34 p.1514] [DDI0553 rB.z §D1.2.34 p.1515] [DDI0553 rB.z §D1.2.34 p.1516]:

  | REGSEL | Register | No-SE (U585 TZEN = 0) note |
  |---|---|---|
  | 0x00-0x0C | R0-R12 | |
  | 0x0D | current SP | write stores DCRDR[31:2]:'00' and skips the stack-limit check [DDI0553 rB.z §E2.1.95 p.1954] [DDI0553 rB.z §E2.1.95 p.1955] |
  | 0x0E | LR | |
  | 0x0F | DebugReturnAddress | write = branch to that address (bit 0 ignored, EPSR.T unchanged) [DDI0553 rB.z §E2.1.95 p.1955] [DDI0553 rB.z §B13.6 p.342] |
  | 0x10 | read XPSR / write EAPSR | debugger writes reach all XPSR bits, unlike MSR [DDI0553 rB.z §B13.5 p.337] |
  | 0x11 | SP_main (MSP) of current state | |
  | 0x12 | SP_process (PSP) of current state | |
  | 0x14 | {CONTROL[7:0], FAULTMASK[7:0], BASEPRI[7:0], PRIMASK[7:0]} = DCRDR[31:24], [23:16], [15:8], [7:0] | CONTROL.SFPA RAZ/WI in Non-secure state [DDI0553 rB.z §E2.1.95 p.1955] |
  | 0x18-0x1D | MSP_NS, PSP_NS, MSP_S, PSP_S, MSPLIM_S, PSPLIM_S | reserved without SE |
  | 0x1E / 0x1F | MSPLIM_NS / PSPLIM_NS | the only stack-limit registers without SE (= MSPLIM/PSPLIM) |
  | 0x21 | FPSCR | needs FP (U585 has it) |
  | 0x22 / 0x23 | Secure / Non-secure {CONTROL, FAULTMASK, BASEPRI, PRIMASK} | reserved without SE |
  | 0x24 | VPR | reserved (no MVE) |
  | 0x40-0x5F | S0-S31 | needs FP |
  | 0x80-0x97 | PAC keys | reserved (no PACBTI) |

  - Gaps 0x13, 0x15-0x17, 0x20, 0x25-0x3F, 0x60-0x7F, 0x98-0xFF and the "reserved" rows: a write of a reserved
    value may act as some defined value or be ignored, and DCRDR becomes UNKNOWN [DDI0553 rB.z §D1.2.34 p.1517];
    the pseudocode's final branch sets DCRDR UNKNOWN [DDI0553 rB.z §E2.1.95 p.1959].
  - FP registers read zero / ignore writes when `CanDebugAccessFP()` is FALSE; without SE and UDE it is always TRUE
    [DDI0553 rB.z §E2.1.39 p.1939] [DDI0553 rB.z §B13.5 p.339].
  - The debugger may write EPSR.IT/ICI and DebugReturnAddress; they must be consistent or execution is
    UNPREDICTABLE; clearing ICI restarts an interrupted LDM/STM [DDI0553 rB.z §B13.5 p.338]. The debugger may set
    FAULTMASK even where MSR could not [DDI0553 rB.z §B13.5 p.338].
- DCRDR (DBGTMP [31:0]): data buffer for the transfer; with the Main Extension also usable as a message buffer
  between debugger and on-target software [DDI0553 rB.z §D1.2.33 p.1512]. Software can read/write it (no
  restriction stated for Main Extension). Its value is UNKNOWN in Debug state after a DCRSR write while S_REGRDY
  = 0; Warm reset UNKNOWN [DDI0553 rB.z §D1.2.33 p.1512].
- Handshake [DDI0553 rB.z §B13.5 p.337]:
  - In Debug state a DCRSR write clears S_REGRDY; the PE sets it again when the DCRDR <-> register copy is done.
  - Exiting Debug state (other than by Warm reset) or writing DCRSR/DCRDR before S_REGRDY = 1 is UNPREDICTABLE;
    reading DCRDR early on a read transfer returns UNKNOWN.
  - Visibility: a register write through DCRDR is visible to later DCRDR/SCB accesses once S_REGRDY shows
    completion; an SCB write by the debugger is visible to later DCRDR accesses [DDI0553 rB.z §B13.5 p.338].
  - The architecture gives no latency; a simulator may complete the transfer in the same DCRSR write (S_REGRDY
    reads 1 at once). This is a model choice, not a source statement.

### 1.3 DEMCR - 0xE000EDFC, RW

- Present if Halting debug or Main Extension [DDI0553 rB.z §D1.2.37 p.1522]. Byte/halfword access is stated
  only for Armv8.1-M [DDI0553 rB.z §D1.2.37 p.1522]; not found for v8.0-M (treat as word-only, UNCLEAR).
- Fields [DDI0553 rB.z §D1.2.37 p.1522-1528]:
  - [31:25] RES0. **TRCENA [24]**: global enable for DWT/ITM (and PMU); Cold reset 0 [DDI0553 rB.z §D1.2.37
    p.1522] [DDI0553 rB.z §D1.2.37 p.1523].
  - MONPRKEY [23], UMON_EN [21]: Armv8.1-M only, RES0 here [DDI0553 rB.z §D1.2.37 p.1523]. **SDME [20]**: RES0
    without the Security Extension [DDI0553 rB.z §D1.2.37 p.1524].
  - **MON_REQ [19]**: software semaphore, not used by the PE; Warm reset 0 [DDI0553 rB.z §D1.2.37 p.1524].
  - **MON_STEP [18]**: DebugMonitor stepping; changing it while running below DebugMonitor priority is
    CONSTRAINED UNPREDICTABLE (ignored, or set/clear with UNPREDICTABLE effect on the step); Warm reset 0
    [DDI0553 rB.z §D1.2.37 p.1524].
  - **MON_PEND [17]**: DebugMonitor pending bit; write 1/0 pends/unpends regardless of MON_EN; Warm reset 0
    [DDI0553 rB.z §D1.2.37 p.1524]. Cleared when the DebugMonitor is taken [DDI0553 rB.z §B13.4.1 p.326]; stays
    set until taken, cleared by a write, or reset [DDI0553 rB.z §B13.3.3 p.314].
  - **MON_EN [16]**: enables DebugMonitor for debug events; ignored if the event halts the PE; Warm reset 0
    [DDI0553 rB.z §D1.2.37 p.1525].
  - [15:12] RES0. Vector catch enables, all ignored unless C_DEBUGEN = 1 and halting allowed, all **Cold reset 0**:
    VC_SFERR [11] (RES0 without SE), VC_HARDERR [10], VC_INTERR [9], VC_BUSERR [8], VC_STATERR [7], VC_CHKERR [6],
    VC_NOCPERR [5], VC_MMERR [4]; [3:1] RES0; VC_CORERESET [0] [DDI0553 rB.z §D1.2.37 p.1525-1528].
- DebugMonitor exception = exception 12; pending bit DEMCR.MON_PEND, active bit SHCSR.MONITORACT, enable
  DEMCR.MON_EN [DDI0553 rB.z §B3.10 p.84]; MONITORACT Warm reset 0 [DDI0553 rB.z §D1.2.233 p.1840]. Priority is
  SHPR3.PRI_12 (see system-registers.md).

### 1.4 DSCSR - 0xE000EE08 and DAUTHCTRL - 0xE000EE04

- DSCSR (SBRSELEN, SBRSEL, CDS, CDSKEY) exists only with the Security Extension and Halting debug; otherwise RES0
  [DDI0553 rB.z §D1.2.51 p.1551]. With TZEN = 0 modeled as no SE (tzen0.md): **RES0**. The M33 TRM lists it with
  reset 0x00000000 [100230 r1p0-08 §9.1.5 Table 9-4 p.69] (silicon has the SE; TZ-later).
- DAUTHCTRL: present with Main Extension; RES0 to the debugger [DDI0553 rB.z §D1.2.20 p.1495]. UIDEN [10],
  UIDAPEN [9], FSDMA [8] are Armv8.1-M only (RES0 here) [DDI0553 rB.z §D1.2.20 p.1495] [DDI0553 rB.z §D1.2.20
  p.1496]. INTSPNIDEN [3], SPNIDENSEL [2], INTSPIDEN [1], SPIDENSEL [0] are RAZ/WI from Non-secure state, Cold
  reset 0 [DDI0553 rB.z §D1.2.20 p.1496] [DDI0553 rB.z §D1.2.20 p.1497]. Inference (no explicit no-SE rule found):
  without SE the PE is always Non-secure [DDI0553 rB.z §E2.1.402 p.2080], so the whole register reads 0 and
  ignores writes on the U585 with TZEN = 0.

## 2. DFSR - 0xE000ED30 (SCB), read / write-one-to-clear

- Present with Halting debug or Main Extension; word access; W1C [DDI0553 rB.z §D1.2.38 p.1529].
- Bits, all sticky, all **Cold reset 0** (not cleared by Warm reset) [DDI0553 rB.z §D1.2.38 p.1529]
  [DDI0553 rB.z §D1.2.38 p.1530]:
  - [31:6] RES0; PMU [5] RES0 (no v8.1 PMU).
  - **EXTERNAL [4]**: external debug request event.
  - **VCATCH [3]**: vector catch event (RES0 without Halting debug).
  - **DWTTRAP [2]**: watchpoint event (RES0 without DWT).
  - **BKPT [1]**: breakpoint event (BKPT instruction or FPB match).
  - **HALTED [0]**: halt request or step event.
- Event -> bit: Step and Halt request -> HALTED, Breakpoint -> BKPT, Watchpoint -> DWTTRAP, Vector catch ->
  VCATCH, External -> EXTERNAL [DDI0553 rB.z §B13.4.1 p.322]. Bits are set when the event halts the PE or pends
  DebugMonitor [DDI0553 rB.z §B13.4.1 p.321]; updated together with C_HALT / MON_PEND [DDI0553 rB.z §B13.4.1
  p.325] [DDI0553 rB.z §B13.4.1 p.326].
- Only the highest-priority synchronous event of an instruction is guaranteed to be reported; lower ones may or
  may not be [DDI0553 rB.z §B13.4.1 p.323]. Whether DFSR updates on ignored or escalated events is IMPLEMENTATION
  DEFINED; Arm recommends BKPT always set DFSR.BKPT [DDI0553 rB.z §B13.4.1 p.322]. Pseudocode: BKPT sets it in
  every path (u585-core-config.md §1) [DDI0553 rB.z §E2.1.185 p.2002].
- An instruction that is stepped or that raises the event reads UNKNOWN for the relevant DFSR bit and for
  C_HALT / MON_PEND [DDI0553 rB.z §B13.4.1 p.325] [DDI0553 rB.z §B13.4.1 p.326].
- TRM reset 0x00000000, power-on (Cold) reset only [100230 r1p0-08 §3.1 p.31] [100230 r1p0-08 §9.1.5 Table 9-4
  p.68].

## 3. Debug event behavior

### 3.1 Authentication, enables, decision functions

- `HaltingDebugAllowed()` = `ExternalInvasiveDebugEnabled()` (DBGEN signal in the CoreSight interface) or
  already halted [DDI0553 rB.z §E2.1.194 p.2011] [DDI0553 rB.z §E2.1.130 p.1979]. Without SE: halting allowed iff
  DBGEN or S_HALT [DDI0553 rB.z §B13.3.1 p.309].
- U585: dbgen = 1 at RDP level 0, 0.5 and 1; dbgen = 0 at RDP level 2 (debug and trace disabled)
  [RM0456 r7 §75.2.6 Table 790 p.3501].
- `CanHaltOnEvent()` (no SE): FALSE if no Halting debug, already halted, or C_DEBUGEN = 0; else TRUE if
  `HaltingDebugAllowed()` [DDI0553 rB.z §E2.1.40 p.1939].
- `CanPendMonitorOnEvent()`: DebugMonitor exists, cannot halt, not halted, MON_EN = 1 (if checked), DebugMonitor
  can preempt (if checked) [DDI0553 rB.z §E2.1.41 p.1940].
- With C_DEBUGEN = 0 or halting prohibited, C_HALT and C_STEP have effective value 0 and no event enters Debug
  state [DDI0553 rB.z §B13.4.1 p.324] [DDI0553 rB.z §B13.3.1 p.312].
- Possible outcomes per event: Step -> halt or DebugMonitor; Halt request -> halt; Breakpoint -> halt,
  DebugMonitor or HardFault; Watchpoint -> halt or DebugMonitor; Vector catch -> halt only; External -> halt or
  DebugMonitor [DDI0553 rB.z §B13.4.1 p.321].
- Synchronous events (BKPT, FPB match, vector catch, step) replace execution of their instruction and suppress
  its other synchronous exceptions [DDI0553 rB.z §B13.4.1 p.323]. Asynchronous events: DWT watchpoints, halt
  requests, external debug requests [DDI0553 rB.z §B13.4.1 p.323] [DDI0553 rB.z §B13.4.1 p.324].
- Priority on one instruction, highest first: (1) halt request incl. C_HALT set by the previous step, (2) highest
  eligible pending exception incl. MON_PEND from MON_STEP, (3) vector catch, (4) instruction-fetch fault, (5) FPB
  breakpoint, (6) BKPT or decode-time exception (UNDEFINED, NOCP, EPSR.T = 0), (7) other execution exceptions
  [DDI0553 rB.z §B13.4.1 p.323].

### 3.2 BKPT, FPB match, external request - `GenerateDebugEventResponse()`

- If `CanHaltOnEvent`: set C_HALT = 1; BKPT/FPB set DFSR.BKPT and end the instruction (it does not execute);
  external sets DFSR.EXTERNAL [DDI0553 rB.z §E2.1.185 p.2002].
- Else if BKPT: set DFSR.BKPT, raise a synchronous DebugMonitor exception; `ExceptionDetails` escalates it to
  HardFault if it cannot pend (MON_EN = 0) or its priority is not above the execution priority
  [DDI0553 rB.z §E2.1.185 p.2002] [DDI0553 rB.z §E2.1.117 p.1970]; HardFault then sets HFSR.DEBUGEVT, or Lockup if
  HardFault cannot be taken [DDI0553 rB.z §E2.1.195 p.2011]. Full chain and the no-debugger case are in
  u585-core-config.md §1. HFSR.DEBUGEVT resets on Warm reset; it is accessible because AIRCR.BFHFNMINS is RAO
  without Secure state [DDI0553 rB.z §D1.2.123 p.1671] [DDI0553 rB.z §D1.2.3 p.1459].
- Else if FPB or external and `CanPendMonitorOnEvent` (with priority check): set DFSR.BKPT / DFSR.EXTERNAL,
  set MON_PEND; an FPB match also ends the instruction [DDI0553 rB.z §E2.1.185 p.2002].
- Otherwise an FPB match or external request is ignored (no escalation in the pseudocode)
  [DDI0553 rB.z §E2.1.185 p.2002] [DDI0553 rB.z §B14.5.2 p.384] [DDI0553 rB.z §B13.4.5 p.335].
  UNCLEAR: prose says HardFault/Lockup can come from the FPB "in some circumstances" [DDI0553 rB.z §B13.4.1
  p.321] and allows escalation within the CONSTRAINED UNPREDICTABLE window after a debug-control change
  [DDI0553 rB.z §B14.5.2 p.384]. Model choice: follow the pseudocode (ignore).
- External debug requests are ignored in Debug state [DDI0553 rB.z §B13.4.5 p.335]. On the M33 the CTI trigger
  output 0 is the processor debug request and output 1 the restart [100230 r1p0-08 §12.2 Table 12-2 p.80].

### 3.3 Halt request and entry to Debug state

- A halting debug event sets C_HALT (pending entry); if halting is allowed the PE halts; with halting prohibited
  C_HALT stays set until a direct DHCSR write clears it, and the PE halts when it becomes allowed
  [DDI0553 rB.z §B13.4.1 p.324] [DDI0553 rB.z §B13.4.1 p.325].
- `TopLevel`: while `PendingDebugHalt()` (= `CanHaltOnEvent` and C_HALT = 1) no new instruction is fetched, and
  once nothing is in flight `Halt()` is called - also when the PE is locked up
  [DDI0553 rB.z §E2.1.407 p.2082] [DDI0553 rB.z §E2.1.407 p.2083] [DDI0553 rB.z §E2.1.322 p.2053].
- Asynchronous events halt in finite time; a C_HALT set before a context synchronization event halts before the
  first instruction after it completes [DDI0553 rB.z §B13.4.1 p.325]. All in-flight instructions complete before
  halting [DDI0553 rB.z §B14.5.2 p.384].
- `Halt()`: Halted = TRUE, LockedUp = FALSE, S_REGRDY = 1, pending exception-return cleared, in-flight cleared
  [DDI0553 rB.z §E2.1.192 p.2011].
- In Debug state the PE stops executing from PC and services no interrupts [DDI0553 rB.z §B13.5 p.337].
  ICSR.ISRPREEMPT tells whether a pending exception will be taken on exit (UNKNOWN outside Debug state)
  [DDI0553 rB.z §D1.2.126 p.1678].
- No architectural effect on the event register or exclusive monitors at entry or exit
  [DDI0553 rB.z §B13.4.1 p.325] [DDI0553 rB.z §B13.6 p.342].
- The core signals Debug-state entry externally (cross-halt) [DDI0553 rB.z §B13.7.1 p.343]; on the M33 this is CTI
  trigger input 0 [100230 r1p0-08 §12.2 Table 12-1 p.80].

### 3.4 Exit from Debug state

- Exits: debugger writes C_HALT = 0, external restart request, or Warm reset [DDI0553 rB.z §B13.6 p.342].
- `TopLevel`: when halted and C_HALT = 0 -> Halted = FALSE, S_RESTART_ST = 1, and
  `haltSteppingAllowed` = FALSE for that call, in which no instruction runs, so no step halt is taken then if no
  exception was taken; `haltSteppingAllowed` is a per-call local that starts TRUE, so the next call's
  instruction can be stepped [DDI0553 rB.z §E2.1.407 p.2082-2083].
- Execution resumes at DebugReturnAddress: BKPT/FPB -> the breakpointed instruction; vector catch -> first
  handler instruction; step -> next sequential instruction, or the handler's first instruction if an exception
  was taken [DDI0553 rB.z §B13.6 p.342].
- DHCSR write combinations while halted (C_DEBUGEN = S_HALT = 1): C_HALT=0,C_STEP=0 run; C_HALT=0,C_STEP=1 step
  and halt; C_MASKINTS=1 adds masking of PendSV/SysTick/IRQs; C_HALT=1 stay halted
  [DDI0553 rB.z §B13.4.2 p.330].
- A later DHCSR read with C_HALT = S_HALT = 1 after a resume means a new debug event re-halted the PE
  [DDI0553 rB.z §B13.6 p.342].

### 3.5 Halting single step (C_STEP)

- Active when C_DEBUGEN = 1, halting allowed, C_STEP = 1 and the PE is in Non-debug state
  [DDI0553 rB.z §B13.4.2 p.328].
- One step: either complete the next instruction, or take a pending exception of sufficient priority instead
  (stacking the next instruction's context), or complete the instruction then take an exception, or tail-chain
  from an exception return; Lockup entered during the step is resolved before halting; only one `PushStack()`
  per step [DDI0553 rB.z §B13.4.2 p.328]. Then DFSR.HALTED = 1 and C_HALT = 1, and the PE halts before the next
  instruction if still allowed [DDI0553 rB.z §B13.4.2 p.328].
- Pseudocode: `SteppingDebug()` sets C_HALT and DFSR.HALTED when C_STEP = 1 and C_HALT = 0; it runs after the
  instruction, or right after an exception entry so that the PE halts on the first handler instruction
  [DDI0553 rB.z §E2.1.396 p.2078] [DDI0553 rB.z §E2.1.407 p.2083].
- An exception or fault entry taken right after leaving Debug state is stepped regardless (`SteppingDebug(.., TRUE,
  TRUE)` after `HandleExceptionTransitions()`), then `VectorCatchDebug` runs: the PE halts on the first handler
  instruction with DFSR.HALTED and, if enabled, VCATCH [DDI0553 rB.z §E2.1.407 p.2083] [DDI0553 rB.z §E2.1.427
  p.2091-2092].
- Interrupts: with C_MASKINTS = 1, PendSV/SysTick/IRQs are not taken; otherwise a permitted exception that
  becomes active is stepped into and the PE halts before the handler's first instruction
  [DDI0553 rB.z §B13.4.2 p.329].
- The step event belongs to the next instruction for prioritization [DDI0553 rB.z §B13.4.1 p.323]. Stepping over
  a Warm reset is not supported [DDI0553 rB.z §B13.4.2 p.328].
- Stepping WFI/WFE: IMPLEMENTATION DEFINED whether it retires and halts or sleeps until a wakeup
  [DDI0553 rB.z §B13.4.2 p.327]. M33 choice not found in 100230.

### 3.6 DebugMonitor stepping (MON_STEP)

- Active when halting is off/prohibited, MON_EN = 1, MON_STEP = 1 and the execution priority is below
  DebugMonitor's [DDI0553 rB.z §B13.4.2 p.330].
- After one instruction (same alternatives as a halting step), if still below DebugMonitor priority the PE sets
  MON_PEND and DFSR.HALTED; the DebugMonitor is then taken per normal priority rules
  [DDI0553 rB.z §B13.4.2 p.331] [DDI0553 rB.z §E2.1.396 p.2078]. Returning from the handler with MON_STEP still 1
  steps again [DDI0553 rB.z §B13.4.2 p.331].

### 3.7 Vector catch

- Halting only; needs C_DEBUGEN = 1 and halting allowed; the PE sets C_HALT and halts before the handler's first
  instruction [DDI0553 rB.z §B13.4.3 p.332]. VC_* bits other than VC_CORERESET are ignored when C_DEBUGEN = 0
  [DDI0553 rB.z §B13.4.3 p.334].
- `VectorCatchDebug()` runs after an exception entry and checks the handler number and the fault status bits:
  HardFault (VC_HARDERR with HFSR.FORCED or DEBUGEVT; VC_INTERR with HFSR.VECTTBL), MemManage (VC_MMERR:
  IACCVIOL/DACCVIOL; VC_INTERR: MSTKERR/MUNSTKERR/MLSPERR), BusFault (VC_BUSERR: IBUSERR/PRECISERR/IMPRECISERR;
  VC_INTERR: STKERR/UNSTKERR/LSPERR), UsageFault (VC_STATERR: UNDEFINSTR/INVPC/INVSTATE; VC_CHKERR:
  UNALIGNED/DIVBYZERO; VC_INTERR: STKOF; VC_NOCPERR: NOCP); then C_HALT = 1 and DFSR.VCATCH = 1
  [DDI0553 rB.z §E2.1.427 p.2091] [DDI0553 rB.z §E2.1.427 p.2092] [DDI0553 rB.z §B13.4.3 p.333].
  Note: it tests the (sticky) status bits, not the cause of this entry. No catch for NMI, SVCall, PendSV, SysTick,
  IRQs, DebugMonitor [DDI0553 rB.z §B13.4.3 p.333].
- Late-arriving or derived exceptions can preempt the caught one and delay the halt
  [DDI0553 rB.z §B13.4.3 p.332].
- Reset catch: at the end of `TakeReset()`, if C_DEBUGEN = 1 and VC_CORERESET = 1 (and halting possible on v8.0),
  C_HALT = 1 and DFSR.VCATCH = 1, so the PE halts before the reset handler's first instruction
  [DDI0553 rB.z §E2.1.402 p.2081] [DDI0553 rB.z §D1.2.37 p.1528]. Both bits survive Warm reset (Cold-reset
  fields), which is what makes reset catch work.

### 3.8 Lockup and Debug state

- In Lockup S_LOCKUP = 1 and PC reads 0xEFFFFFFE; Lockup is left by Cold/Warm reset, entry to Debug state, or NMI
  preemption; leaving clears S_LOCKUP [DDI0553 rB.z §B3.33 p.146].
- After leaving Lockup by halting, the return address is 0xEFFFFFFE; resuming without changing it faults again
  (IACCVIOL) and re-locks [DDI0553 rB.z §B3.33 p.146].

### 3.9 Counters and timers while halted

- SysTick does not decrement in Debug state [DDI0553 rB.z §B11.1 p.291].
- DWT event counters (CPICNT, EXCCNT, SLEEPCNT, LSUCNT, FOLDCNT) do not count while halted
  [DDI0553 rB.z §B14.2.9 p.374]. Cycle-counting PMU events stop in Debug state, but the PMU is v8.1-only
  [DDI0553 rB.z §B15.7 p.392].
- DWT_CYCCNT in Debug state: **not found** in DDI0553, 100230 or RM0456. DDI0553 only says it is gated by
  TRCENA and CYCCNTENA [DDI0553 rB.z §B14.2.8 p.372]. UNCLEAR, HW capture needed.
- U585 peripherals: DBGMCU can stop the clocks of watchdogs, timers, RTC and SMBus timeouts while the core is
  halted [RM0456 r7 §75.12 p.3614] (peripheral-side, out of the core model).

## 4. FPB (Flash Patch and Breakpoint, FPBv2) - 0xE0002000

- Breakpoints on instruction fetches only; despite the name, Armv8-M has no remapping (flash patch)
  [DDI0553 rB.z §B14.5.1 p.382]. The M33 "BPU" does no flash patching; FP_REMAP is RAZ/WI
  [100230 r1p0-08 §13.1 p.82].
- Register map: FP_CTRL 0x000, FP_REMAP 0x004, FP_COMPn 0x008 + 4n, FP_LAR 0xFB0, FP_LSR 0xFB4, FP_DEVARCH 0xFBC,
  FP_DEVTYPE 0xFCC, PIDR4-7 0xFD0-0xFDC, PIDR0-3 0xFE0-0xFEC, CIDR0-3 0xFF0-0xFFC (offsets from 0xE0002000)
  [DDI0553 rB.z §D1.1.5 p.1445]. All privileged, word-only, not banked [DDI0553 rB.z §D1.2.109 p.1654].
- **FP_CTRL** [DDI0553 rB.z §D1.2.109 p.1654] [DDI0553 rB.z §D1.2.109 p.1655]:
  - REV [31:28] = 0b0001 (FPB v2), RO; [27:15] RES0.
  - NUM_CODE = bits [14:12]:[7:4] (high part : low part), RO, IMPLEMENTATION DEFINED count of instruction
    comparators.
  - NUM_LIT [11:8]: RAZ/WI (no remap in Armv8-M). [3:2] RES0.
  - KEY [1]: a write is ignored unless it writes KEY = 1; reads 0.
  - ENABLE [0]: global enable; Cold reset 0.
  - M33 reset value 0x10000040 (4 comparators) or 0x10000080 (8) [100230 r1p0-08 §13.2 Table 13-1 p.82].
- **FP_REMAP**: RMPSPT [29] RAZ, REMAP [28:5] reserved; read-only [DDI0553 rB.z §D1.2.122 p.1670].
- **FP_COMPn** (n up to 125 architecturally) [DDI0553 rB.z §D1.2.108 p.1653]:
  - BPADDR [31:1]: instruction address bits [31:1]; BE [0]: breakpoint enable, Cold reset 0.
  - No FE/REPLACE/COMP fields in v2 (layout is only BPADDR + BE). To disable, software should write 0 to the
    whole register.
  - M33: comparators above the implemented count are RAZ/WI; BE resets to 0, BPADDR resets UNKNOWN
    [100230 r1p0-08 §13.3 p.83]. RM0456 gives BPU_COMPxR reset 0x00000000 [RM0456 r7 §75.8.1 p.3557]
    (UNCLEAR: TRM UNKNOWN vs RM 0; model 0).
- FP_DEVARCH: ARCHITECT 0x23B, PRESENT 1, REVISION 0, ARCHVER 1, ARCHPART 0xA03 [DDI0553 rB.z §D1.2.110 p.1656]
  [DDI0553 rB.z §D1.2.110 p.1657] = 0x47701A03 on the M33 [100230 r1p0-08 §13.2 p.83]. FP_DEVTYPE = 0
  [DDI0553 rB.z §D1.2.111 p.1658]. FP_LAR (0xC5ACCE55 unlocks) and FP_LSR exist only with the optional Software
  Lock, else RAZ/WI [DDI0553 rB.z §D1.2.112 p.1659] [DDI0553 rB.z §D1.2.113 p.1660]; the M33 tables list no
  FP_LAR/FP_LSR [100230 r1p0-08 §13.2 p.82] [100230 r1p0-08 §13.2 p.83] (treat as RAZ/WI). M33 ID values:
  [100230 r1p0-08 §13.2 p.83].
- **Match semantics**:
  - `FPB_CheckMatchAddress(addr)`: FALSE if ENABLE = 0 or NUM_CODE = 0; TRUE if any comparator n < NUM_CODE has
    BE = 1 and BPADDR = addr[31:1] [DDI0553 rB.z §E2.1.144 p.1984].
  - `FPB_CheckBreakPoint(addr, len)`: match on the first halfword; for a 32-bit instruction, a match only on
    addr + 2 is CONSTRAINED UNPREDICTABLE (Unpredictable_FPBreakpoint) [DDI0553 rB.z §E2.1.143 p.1983]
    [DDI0553 rB.z §B14.5.2 p.383]. Model choice: no match on the second halfword.
  - Checked in `FetchInstr` after fetching the first halfword, before decode; a match calls
    `GenerateDebugEventResponse(DebugEventCause_FPB)` (§3.2) [DDI0553 rB.z §E2.1.137 p.1981].
  - Any halfword-aligned address in the whole map can be matched [DDI0553 rB.z §B14.5.2 p.382].
  - Not matched: hardware stack pushes/pops (data accesses), DAP accesses; vector-table fetches are treated as data
    or ignored (IMPLEMENTATION DEFINED, never as an instruction fetch) [DDI0553 rB.z §B14.5.2 p.382].
  - Halts if halting is allowed, C_DEBUGEN = 1, not halted; else DebugMonitor if MON_EN = 1 and DebugMonitor
    priority beats the execution priority; else may be ignored [DDI0553 rB.z §B14.5.2 p.383]
    [DDI0553 rB.z §B14.5.2 p.384].
  - Behaves like a BKPT for the debugger (DFSR.BKPT, DebugReturnAddress = matched instruction)
    [DDI0553 rB.z §B14.5.2 p.384] [DDI0553 rB.z §B13.6 p.342]. Instruction caches must not cache FPB breakpoints
    [DDI0553 rB.z §B14.5.3 p.384].
  - After changing DHCSR/DEMCR/DAUTHCTRL, FPB behavior until the next context synchronization event is CONSTRAINED
    UNPREDICTABLE (old values, escalation, or ignore) [DDI0553 rB.z §B14.5.2 p.384].

## 5. ROM table and identification (software probes)

- Arm ROM table at 0xE00FF000: entries for SCS, DWT, FPB, ITM, TPIU, ETM (PMU only v8.1); bit 0 of an entry = component
  present; entries are negative offsets; table ends with a zero entry [DDI0553 rB.z §B13.2.1 p.304]
  [DDI0553 rB.z §B13.2.1 p.305].
- M33 processor ROM table: SCS 0xFFF0F003, DWT 0xFFF02003, BPU 0xFFF03003, ITM 0xFFF01003, ETM 0xFFF42003, CTI
  0xFFF43003, MTB 0xFFF44003 (bit 0 clear when absent); ID values in [100230 r1p0-08 §9.1.3 Table 9-1 p.66]
  [100230 r1p0-08 §9.1.3 Table 9-2 p.67]. SCS ID registers incl. DDEVARCH 0x47702A04 [100230 r1p0-08 §9.1.4
  Table 9-3 p.68]. U585 tables: u585-core-config.md §8.
- ID_DFR0.MProfDbg [23:20] = 0b0010 means Armv8-M debug with Halting debug; UDE [31:28] = 0 means no UDE
  [DDI0553 rB.z §D1.2.129 p.1683].

## 6. How debuggers use it (only what the sources describe)

- Discovery: from the AP base, walk ROM tables, read CoreSight IDs, DEVARCH/DEVTYPE; identify the core by CPUID
  at 0xE000ED00; a system ROM table may come before the processor one [100230 r1p0-08 §9.1.1 p.64]
  [100230 r1p0-08 §9.1.2 p.66]. On the U585 the AHB-AP base points to the MCU ROM table at 0xE00FE000, which
  points to the processor ROM table, TPIU and DBGMCU [RM0456 r7 §75.5 p.3520].
- Register write: put the value in DCRDR, write DCRSR with REGSEL and REGWnR = 1, optionally poll DHCSR until
  S_REGRDY = 1 [DDI0553 rB.z §B13.5 p.337].
- Register read: write DCRSR with REGWnR = 0, poll until S_REGRDY = 1, read DCRDR [DDI0553 rB.z §B13.5 p.337].
- Run / step / halt by DHCSR writes as in §3.4 [DDI0553 rB.z §B13.4.2 p.330]; every DHCSR write carries
  DBGKEY 0xA05F [DDI0553 rB.z §D1.2.39 p.1531].
- Halting via CTI: after a CTI-triggered halt the debug request stays asserted until the debugger writes
  CTIINTACK, which it must do before restarting [100230 r1p0-08 §12.2 p.80].
- The debugger must let DAP register accesses complete before an external restart request
  [DDI0553 rB.z §B13.7.2 p.343].

## 7. Reset summary (simulator view, no SE)

| Register / field | Cold (power-on) reset | Warm reset (incl. SYSRESETREQ) |
|---|---|---|
| DHCSR.C_DEBUGEN, C_SNAPSTALL | 0 | kept |
| DHCSR.C_HALT | 0 | 0 |
| DHCSR.C_STEP, C_MASKINTS | UNKNOWN (TRM: 0) | kept |
| DHCSR.S_RESET_ST | 1 | 1 |
| DHCSR.S_RETIRE_ST, S_REGRDY | UNKNOWN | UNKNOWN |
| DCRDR | UNKNOWN | UNKNOWN |
| DEMCR.TRCENA, VC_* | 0 | kept |
| DEMCR.MON_EN, MON_PEND, MON_STEP, MON_REQ | 0 | 0 |
| DFSR (all bits) | 0 | kept |
| FP_CTRL.ENABLE, FP_COMPn.BE | 0 | kept |
| FP_CTRL.KEY, DHCSR.DBGKEY (write-only, no state) | reads 0 / reads as S_* | reads 0 / reads as S_* |
| HFSR.DEBUGEVT, SHCSR.MONITORACT | 0 | 0 |

Sources: §1.1, §1.2, §1.3, §2, §4 citations (KEY [DDI0553 rB.z §D1.2.109 p.1655], DBGKEY [DDI0553 rB.z §D1.2.39
p.1531]); HFSR [DDI0553 rB.z §D1.2.123 p.1671], MONITORACT
[DDI0553 rB.z §D1.2.233 p.1840], Warm vs Cold rule [DDI0553 rB.z §B1.1 p.61].

## Not found in the sources

- Whether the M33 makes DHCSR visible to software or RES0 (IMPLEMENTATION DEFINED, §1.1).
- DCRSR transfer latency (S_REGRDY low time) on the M33.
- DEMCR byte/halfword access on v8.0-M.
- M33 choice for stepping WFI/WFE, for DFSR update on ignored/escalated events, for FPB second-halfword match,
  and for treating vector fetches in the FPB.
- DWT_CYCCNT behavior in Debug state.
- An explicit "no Security Extension" rule for DAUTHCTRL bits [3:0] (inferred RAZ/WI).
- PM0264 documents none of the DCB registers, DFSR or FPB (only BKPT, DebugMonitor and HFSR.DEBUGEVT).
