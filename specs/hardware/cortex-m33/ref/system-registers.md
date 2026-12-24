# Cortex-M33 System Control Space (SCS): reference note

Index into the sources for the simulator's system registers (NVIC, SCB, SysTick, MPU, FPU, DWT).
Paraphrased; every bullet cites its source. Layouts are not copied: use the cited D1.2 entry.
Scope v1: Armv8-M Mainline + DSP + FPv5, Security Extension (TrustZone) not modeled.
Items marked **TZ-later** only matter once the Security Extension is modeled.

Sources: Armv8-M ARM `DDI0553 rB.z`, Cortex-M33 TRM `100230 r1p0-08`,
STM32U585 SVD v2.1 (source id `stm32u585-svd-dfp-3.2.0`).

## 0. SVD coverage and device configuration

- SVD `cpu` block: name CM33, revision r0p1, little endian, MPU present, FPU present, 4 NVIC priority bits, no
  vendor SysTick config [SVD STM32U585 v2.1:
  cpu.name/revision/endian/mpuPresent/fpuPresent/nvicPrioBits/vendorSystickConfig].
- **SVD gap:** the SVD has no NVIC, SCB, SCB_ACTRL, SysTick, MPU, FPU or DWT peripheral. Above 0xE0000000 it
  only has `DCB` (base 0xE000EE08, one register DSCSR with field CDS) and `DBGMCU` (base 0xE0044000) [SVD
  STM32U585 v2.1: DCB.DSCSR.CDS]. **So no core register in this note has an SVD entry.** Layouts must come
  from the cited ARM D1.2 page (ARM is normative) and TRM §3.1 for the M33 reset values. Spec writers: cite
  those, not the SVD.
- **Revision mismatch:** the SVD says r0p1 [SVD STM32U585 v2.1: cpu.revision], but the TRM is for r1p0 and
  gives CPUID reset 0x411FD210 with VARIANT = 1 [100230 r1p0-08 §3.5 p.41] [100230 r1p0-08 §3.1 p.30].
  UNCLEAR: which CPUID value the STM32U585 silicon returns. The SVD says r0p1, the TRM r1p0 table says
  0x411FD210. Update: ES0499 and PM0264 point to r0p4 = 0x410FD214; see u585-core-config.md §3.
- The M33 build options are configurable: FPU (none or SP only), DSP, Security Extension, 0/4/8/12/16 MPU
  regions per Security state, 1-480 interrupts, 3-8 priority bits, and the DWT/ITM level [100230 r1p0-08 §1.3
  p.10] [100230 r1p0-08 §1.3 p.11].

## 1. SCS overview, address map, access rules

- The SCS holds the control, configuration and status registers. Side effects of an SCS write take effect when
  the access completes. A DSB waits for that completion, and a context synchronization event makes the effect
  visible to later instructions [DDI0553 rB.z §B8.3 p.268].
- System region map: SCS at 0xE000E000-0xE000EFFF, SCB part at 0xE000EC00-0xE000ED8F, and the Non-secure alias
  of both at 0xE002Exxx [DDI0553 rB.z §B8.2 p.266].
- Block bases (register index): ICB 0xE000E004, SysTick 0xE000E010, NVIC 0xE000E100, SCB 0xE000ECFC, MPU
  0xE000ED90, SAU 0xE000EDD0, DCB 0xE000EDF0, STIR 0xE000EF00, FP 0xE000EF34, DWT 0xE0001000 [DDI0553 rB.z
  §D1.1 p.1443].
- **TZ-off rule:** without the Security Extension, the NS alias (0xE002xxxx) reads as zero and ignores writes.
  Unprivileged access to it gives a BusFault [DDI0553 rB.z §B8.2 p.266].
- Privileged access to an unimplemented register is RES0. Unprivileged access to an unimplemented register
  gives a synchronous BusFault unless stated otherwise [DDI0553 rB.z §B8.2 p.267]. (The caller expected this
  rule in B8.3; it is in B8.2.)
- STIR can be opened to unprivileged code via CCR.USERSETMPEND; every SCS register cited below otherwise
  faults on unprivileged access [DDI0553 rB.z §B8.2 p.267] [DDI0553 rB.z §D1.2.239 p.1851].
- If a PPB write triggers a BusFault, the target register is not updated, even when CCR.BFHFNMIGN ignores the
  fault [DDI0553 rB.z §B8.2 p.267].
- PPB BusFaults are reported synchronously [DDI0553 rB.z §B8.2 p.267].
- Stacking or lazy FP preservation that hits PPB addresses is CONSTRAINED UNPREDICTABLE: either a BusFault or
  the access is done [DDI0553 rB.z §B8.2 p.267].
- Most SCB/NVIC registers are word-only: halfword/byte access is UNPREDICTABLE. Examples: ICSR, AIRCR, SCR,
  CCR, SHCSR, VTOR, HFSR, NVIC_ISERn [DDI0553 rB.z §D1.2.126 p.1675] [DDI0553 rB.z §D1.2.3 p.1458] [DDI0553
  rB.z §D1.2.233 p.1836] [DDI0553 rB.z §D1.2.186 p.1770]. Exceptions with Main Ext: SHPR1-3, NVIC_IPRn and
  CFSR (MMFSR/BFSR/UFSR) also allow byte and halfword access [DDI0553 rB.z §D1.2.234 p.1844] [DDI0553 rB.z
  §D1.2.185 p.1769] [DDI0553 rB.z §D1.2.11 p.1477]. Simulator choice for the UNPREDICTABLE cases is open
  (UNCLEAR: fault vs. sized access).

## 2. NVIC

- ICTR.INTLINESNUM gives the number of 32-line groups. From it follow the highest implemented NVIC_IPRn and
  the highest index of the other NVIC registers [DDI0553 rB.z §B12.1 p.293] [DDI0553 rB.z §D1.2.127 p.1681].
  On the M33 the ICTR reset value depends on the configured interrupt count [100230 r1p0-08 §5.1.2 p.48].
  Encoding table: [100230 r1p0-08 §5.1.2 p.49].
- ISERn/ICERn: write-1-to-set and write-1-to-clear the enable bit. Reads of either return the enable state.
  Bits of unimplemented interrupts are RES0 [DDI0553 rB.z §D1.2.186 p.1770] [DDI0553 rB.z §D1.2.183 p.1767].
- ISPRn/ICPRn: write-1-to-set and write-1-to-clear the pending bit [DDI0553 rB.z §D1.2.187 p.1771] [DDI0553
  rB.z §D1.2.184 p.1768]. IABRn: read-only active bits [DDI0553 rB.z §D1.2.182 p.1766].
- NVIC_IPRn: one 8-bit priority field per interrupt (4 per word), byte-accessible. If fewer than 8 priority
  bits are implemented, the low bits read as zero and ignore writes [DDI0553 rB.z §D1.2.185 p.1769]. The same
  rule applies to SHPRn and BASEPRI [DDI0553 rB.z §D1.2.234 p.1844] [DDI0553 rB.z §D1.2.5 p.1465].
- STIR: write-only. Writing INTID (the exception number minus 16) has the same effect as setting the matching
  ISPR bit. Reads return zero. Unprivileged writes fault unless CCR.USERSETMPEND = 1 [DDI0553 rB.z §D1.2.239
  p.1851].
- Pending rules: a level input that is HIGH while the interrupt is inactive sets pending. A rising edge while
  active also sets pending. A disabled interrupt can pend but cannot become active [DDI0553 rB.z §B12.2
  p.294]. It is IMPLEMENTATION DEFINED which lines exist [DDI0553 rB.z §B12.2 p.294], and whether software can
  set or clear pending per line [DDI0553 rB.z §B12.2 p.295].
- **TZ-later:** NVIC_ITNSn selects Secure or Non-secure per interrupt, and is RAZ/WI from Non-secure [DDI0553
  rB.z §D1.2.188 p.1773]. NVIC registers are not banked. Non-secure accesses to fields of Secure interrupts
  are RAZ/WI [100230 r1p0-08 §5.1.1 p.47].
- Index ranges disagree: the ARM allows IPR0-123 [DDI0553 rB.z §D1.2.185 p.1769], the M33 TRM lists IPR0-119
  (max 480 IRQs) [100230 r1p0-08 §5.1.1 p.48]. Not relevant at STM32U585 size.
- **STM32U585 (derived from SVD):** the highest interrupt value is 133 (EXTI GPU2D_IRQSYS); 127 distinct
  values exist in 0..133. Missing: 27 and 126-131. Value 71 appears twice: TIM17, and FDCAN1 with an interrupt
  also named "TIM17" [SVD STM32U585 v2.1: EXTI.interrupt GPU2D_IRQSYS]. Derived: 134 lines need INTLINESNUM =
  0b0100 (129-160 lines), so ISER0-4 and IPR0-39 are implemented [DDI0553 rB.z §B12.1 p.293]. UNCLEAR: 132/133
  (GPU2D_IRQ/GPU2D_IRQSYS) may be SVD artifacts on a U585. Without them the max is 125 and INTLINESNUM is
  0b0011. Check against RM0456 before fixing ICTR.
- Priority bits: 4 [SVD STM32U585 v2.1: cpu.nvicPrioBits]. So in each 8-bit priority field bits [7:4] are
  implemented and [3:0] read as zero and ignore writes [DDI0553 rB.z §D1.2.185 p.1769]. The TRM allows 3-8
  bits [100230 r1p0-08 §1.3 p.11].

## 3. SCB

- **CPUID** (RO): IMPLEMENTER/Variant/Architecture/PartNo/Revision. The Architecture value for Mainline is
  0b1111 [DDI0553 rB.z §D1.2.16 p.1488] [DDI0553 rB.z §D1.2.16 p.1489]. M33: PARTNO 0xD21, constant 0xF, reset
  0x411FD210 [100230 r1p0-08 §3.5 p.41]. See §0 for the revision mismatch.
- **ICSR**: PENDNMISET (set and read NMI pending), PENDNMICLR, PENDSVSET/PENDSVCLR, PENDSTSET/PENDSTCLR. The
  SET/CLR bits are write-1, and the CLR bits read zero. Writing SET and CLR together leaves the pending state
  UNKNOWN [DDI0553 rB.z §D1.2.126 p.1675] [DDI0553 rB.z §D1.2.126 p.1676] [DDI0553 rB.z §D1.2.126 p.1677].
  ISRPENDING: some NVIC interrupt is pending [DDI0553 rB.z §D1.2.126 p.1678]. VECTPENDING: exception number of
  the highest-priority pending and enabled exception, 0 if none. RETTOBASE: in Handler mode, 1 when only one
  exception is active (UNKNOWN in Thread mode). VECTACTIVE: same value as IPSR [DDI0553 rB.z §D1.2.126
  p.1679]. STTNS is RES0 with Main+Security Ext (TZ-later) [DDI0553 rB.z §D1.2.126 p.1678].
- **VTOR**: TBLOFF holds bits [31:7] of the table address, and bits [6:0] are RES0. It is IMPLEMENTATION
  DEFINED which TBLOFF bits are writable, and the reset value is IMPLEMENTATION DEFINED [DDI0553 rB.z
  §D1.2.272 p.1902]. On the M33 the reset value comes from INITSVTOR/INITNSVTOR [31:7] [100230 r1p0-08 §3.1
  p.30]. The table is naturally aligned to a power of two: at least 128 bytes, and at least 4 x the number of
  exceptions. Fetches past the natural alignment read an UNKNOWN entry [DDI0553 rB.z §B3.30 p.141] [DDI0553
  rB.z §B3.30 p.142]. Derived for 134 IRQs (150 exceptions): 1024-byte alignment.
- **AIRCR**: a write only takes effect if VECTKEY = 0x05FA. Reads return VECTKEYSTAT = 0xFA05 [DDI0553 rB.z
  §D1.2.3 p.1458] [DDI0553 rB.z §D1.2.3 p.1459]. ENDIANNESS is read-only and IMPLEMENTATION DEFINED [DDI0553
  rB.z §D1.2.3 p.1459]. On the M33 it follows CFGBIGEND, and the reset is 0xFA05X000 [100230 r1p0-08 §3.1
  p.30]. PRIGROUP sets the group/subpriority split point (0b000 = group [7:1] ... 0b111 = no group).
  SYSRESETREQ requests a system reset [DDI0553 rB.z §D1.2.3 p.1460] [DDI0553 rB.z §D1.2.3 p.1461].
  VECTCLRACTIVE only acts in Debug state and reads zero [DDI0553 rB.z §D1.2.3 p.1462]. IESB is RES0 without
  RAS, and DIT is a timing hint [DDI0553 rB.z §D1.2.3 p.1460] [DDI0553 rB.z §D1.2.3 p.1461]. TZ: BFHFNMINS is
  **RAO/WI when Secure state is not supported**, which applies to the v1 no-TZ config [DDI0553 rB.z §D1.2.3
  p.1459]. PRIS and SYSRESETREQS are TZ-later [DDI0553 rB.z §D1.2.3 p.1459] [DDI0553 rB.z §D1.2.3 p.1461].
- **SCR**: SLEEPONEXIT (sleep when an ISR returns to base level), SLEEPDEEP (deep-sleep hint, meaning is
  IMPLEMENTATION DEFINED), SEVONPEND (inactive-to-pending is a wakeup event) [DDI0553 rB.z §D1.2.230 p.1830]
  [DDI0553 rB.z §D1.2.230 p.1831]. SLEEPDEEPS is TZ-later [DDI0553 rB.z §D1.2.230 p.1831].
- **CCR** (ARM): bit 9 and bit 0 are RES1 [DDI0553 rB.z §D1.2.9 p.1473] [DDI0553 rB.z §D1.2.9 p.1474].
  STKOFHFNMIGN: ignore stack-limit faults at priority < 0. BFHFNMIGN: ignore precise data BusFaults at
  priority < 0 [DDI0553 rB.z §D1.2.9 p.1473]. DIV_0_TRP: integer divide by zero gives a DIVBYZERO UsageFault.
  UNALIGN_TRP: unaligned LDR/STR(H) gives an UNALIGNED UsageFault. With Main Ext it is writable and resets to
  0. LDM/STM and exclusives always fault when unaligned. USERSETMPEND: lets unprivileged code use STIR
  [DDI0553 rB.z §D1.2.9 p.1474]. BP/IC/DC/LOB/TRD read as zero or RES0 when there is no cache/predictor or no
  v8.1-M [DDI0553 rB.z §D1.2.9 p.1472] [DDI0553 rB.z §D1.2.9 p.1473]. M33 reset is 0x00000201 [100230 r1p0-08
  §3.1 p.30].
- **ARM-vs-TRM disagreement (CCR):** the TRM says unaligned accesses go to HardFault with the trap fixed at 1,
  labels the register read-only, writes BFHFNMIGN as "BFGFNMIGN", and marks [2:0] as reserved though its
  figure shows USERSETMPEND [100230 r1p0-08 §3.3 p.38] [100230 r1p0-08 §3.3 p.39]. Its own reset value 0x201
  has bit 3 = 0. UNCLEAR: follow the ARM (writable UNALIGN_TRP, UsageFault) [DDI0553 rB.z §D1.2.9 p.1474]
  unless silicon shows otherwise.
- **SHPR1-3**: 8-bit priority fields. PRI_4 MemManage, PRI_5 BusFault, PRI_6 UsageFault, PRI_7 SecureFault
  (TZ-later), PRI_11 SVCall, PRI_12 DebugMonitor, PRI_14 PendSV, PRI_15 SysTick. Reset 0 [DDI0553 rB.z
  §D1.2.234 p.1844] [DDI0553 rB.z §D1.2.235 p.1846] [DDI0553 rB.z §D1.2.236 p.1847].
- **SHCSR**: the *ENA bits enable MemManage, BusFault, UsageFault and SecureFault. *PENDED and *ACT bits
  mirror pending and active state, and software may write them to change that state (use read-modify-write;
  clearing ACT can break the priority logic) [DDI0553 rB.z §D1.2.233 p.1836]. Bit list: [DDI0553 rB.z
  §D1.2.233 p.1837] to [DDI0553 rB.z §D1.2.233 p.1842].
- **CFSR** is write-1-to-clear: UFSR [31:16], BFSR [15:8], MMFSR [7:0] [DDI0553 rB.z §D1.2.11 p.1477]. MMFSR:
  MMFARVALID, MLSPERR, MSTKERR, MUNSTKERR, DACCVIOL, IACCVIOL [DDI0553 rB.z §D1.2.167 p.1740] [DDI0553 rB.z
  §D1.2.167 p.1741]. BFSR: BFARVALID, LSPERR, STKERR, UNSTKERR, IMPRECISERR, PRECISERR, IBUSERR [DDI0553 rB.z
  §D1.2.7 p.1467] [DDI0553 rB.z §D1.2.7 p.1468] [DDI0553 rB.z §D1.2.7 p.1469]. UFSR: DIVBYZERO, UNALIGNED,
  STKOF (sticky stack overflow), NOCP, INVPC, INVSTATE, UNDEFINSTR [DDI0553 rB.z §D1.2.270 p.1897] [DDI0553
  rB.z §D1.2.270 p.1898] [DDI0553 rB.z §D1.2.270 p.1899].
- **HFSR** (W1C): DEBUGEVT, FORCED (a configurable fault was escalated to HardFault), VECTTBL (vector read
  error) [DDI0553 rB.z §D1.2.123 p.1671] [DDI0553 rB.z §D1.2.123 p.1672].
- **MMFAR/BFAR**: hold the faulting data address. Valid only when MMFARVALID/BFARVALID is set, otherwise
  UNKNOWN. They may share storage [DDI0553 rB.z §D1.2.166 p.1739] [DDI0553 rB.z §D1.2.6 p.1466]. Updated only
  for data-access faults. It is IMPLEMENTATION DEFINED whether a second fault overwrites a still-valid address
  [DDI0553 rB.z §B3.12 p.88]. The M33 keeps the first fault's address in BFAR while BFARVALID is set: each program that
  faults at several addresses ends with the first [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x3007_6482, tests/vectors/programs/expected/, `sweep-scb/*-unprivileged` and
  `unprivileged/*`]. MMFAR isn't recorded.
- **AFSR**: contents IMPLEMENTATION DEFINED [DDI0553 rB.z §D1.2.2 p.1457]. M33 reset is 0 [100230 r1p0-08 §3.1
  p.31].
- **ACTLR** at 0xE000E008: IMPLEMENTATION DEFINED [DDI0553 rB.z §D1.2.1 p.1456]. M33 fields are EXTEXCLALL,
  SBIST, DISITMATBFLUSH, FPEXCODIS, DISOOFP, DISFOLD, DISMCYCINT [100230 r1p0-08 §3.4 p.40] [100230 r1p0-08
  §3.4 p.41]. The TRM gives no reset value; PM0264 gives 0 (see u585-core-config.md §6).
- **CPACR**: CP10 controls FP access (00 = NOCP fault, 01 = privileged only, 11 = full). CP11 is ignored but
  should match CP10. ARM reset is UNKNOWN [DDI0553 rB.z §D1.2.14 p.1483] [DDI0553 rB.z §D1.2.14 p.1484]. M33
  reset is 0 [100230 r1p0-08 §3.1 p.33].
- **NSACR** (TZ-later): without the Security Extension it reads 0x00000CFF [DDI0553 rB.z §D1.2.181 p.1764].
  The TRM lists reset 0 for its config [100230 r1p0-08 §3.1 p.33]. The board reads 0, RAZ/WI, with TZEN = 0
  [NUCLEO-U575ZI-Q, DBGMCU_IDCODE 0x20016482, specs/planned/hw-oracle/spikes/tzen0.md at `983c36404`]; the details are in
  [tzen0.md](tzen0.md). Which value v1 models is open: the ARM value until the human decides.

## 4. SysTick

- With Main Ext and without Security Ext there is one SysTick; with both there are two banked instances
  (TZ-later) [DDI0553 rB.z §B11.1 p.290].
- SysTick is a 24-bit down-counter. At zero it reloads SYST_RVR on the next clock and sets COUNTFLAG. A write
  to CVR clears CVR and COUNTFLAG and raises no exception. RVR = 0 stops the counter after the next wrap
  [DDI0553 rB.z §B11.1 p.290].
- TICKINT pends SysTick on reaching zero. The counter stops while halted in Debug state [DDI0553 rB.z §B11.1
  p.291].
- COUNTFLAG is set on a 1-to-0 count and cleared by a software read that returns 1 or by any CVR write.
  Debugger reads do not clear it [DDI0553 rB.z §D1.2.241 p.1855].
- CLKSOURCE: 0 = IMPLEMENTATION DEFINED external reference, 1 = PE clock. It reads as 1 if there is no
  external clock. Its reset value is IMPLEMENTATION DEFINED [DDI0553 rB.z §D1.2.241 p.1855]. Reference-clock
  choice is IMPLEMENTATION DEFINED [DDI0553 rB.z §B11.1 p.291].
- CVR/RVR reset values are UNKNOWN [DDI0553 rB.z §D1.2.242 p.1858] [DDI0553 rB.z §D1.2.243 p.1859]. Whether
  CVR counts in deep sleep is IMPLEMENTATION DEFINED [DDI0553 rB.z §D1.2.242 p.1858].
- CALIB: NOREF (1 forces CLKSOURCE = 1), SKEW, and TENMS (0 = unknown) are all IMPLEMENTATION DEFINED [DDI0553
  rB.z §D1.2.240 p.1852] [DDI0553 rB.z §D1.2.240 p.1853]. STM32U585 values (external clock = HCLK/8, LSI or
  LSE; CLKSOURCE reset 0; CALIB still UNCLEAR): see u585-core-config.md §2.

## 5. MPU (PMSAv8)

- A region covers the addresses from RBAR.BASE:00000 to RLAR.LIMIT:11111, so regions use 32-byte granularity.
  The region count is IMPLEMENTATION DEFINED [DDI0553 rB.z §B10.1 p.281].
- The M33 offers 0/4/8/12/16 regions per Security state [100230 r1p0-08 §1.3 p.10] [100230 r1p0-08 §4.3 p.46].
  The SVD only says MPU present [SVD STM32U585 v2.1: cpu.mpuPresent]. STM32U585: 8 regions per Security
  state, MPU_TYPE = 0x00000800; see u585-core-config.md §5.
- A precise MemManage fault is raised when an access hits more than one region, breaks the hit region's
  permissions, or hits only the background map while that map is not enabled [DDI0553 rB.z §B10.1 p.282].
- PPB accesses (0xE0000000-0xE00FFFFF) always use the default map, and fetches from it give IACCVIOL.
  Vector-table reads always use the default map [DDI0553 rB.z §B10.1 p.282].
- MPU_CTRL: ENABLE. PRIVDEFENA makes the default map a background region for privileged access only, and is
  ignored when ENABLE = 0. HFNMIENA keeps the MPU on at priority < 0; HFNMIENA = 1 with ENABLE = 0 is
  UNPREDICTABLE [DDI0553 rB.z §D1.2.168 p.1743] [DDI0553 rB.z §D1.2.168 p.1744] [DDI0553 rB.z §B10.1 p.282].
- MPU_TYPE: DREGION = number of regions, SEPARATE reads 0 [DDI0553 rB.z §D1.2.176 p.1756]. MPU_RNR.REGION
  selects the region; an out-of-range value is CONSTRAINED UNPREDICTABLE [DDI0553 rB.z §D1.2.175 p.1755]
  [DDI0553 rB.z §B10.1 p.282] [DDI0553 rB.z §B10.1 p.283].
- RBAR: BASE, SH, AP[2:1], XN [DDI0553 rB.z §D1.2.171 p.1747] [DDI0553 rB.z §D1.2.171 p.1748]. RLAR: LIMIT,
  PXN (RES0 before v8.1-M), AttrIndx, EN (reset 0) [DDI0553 rB.z §D1.2.173 p.1751] [DDI0553 rB.z §D1.2.173
  p.1752].
- Aliases RBAR_A1-3 / RLAR_A1-3 (0xE000EDA4 + 8(n-1), 0xE000EDA8 + 8(n-1)) reach the region RNR[7:2]:n
  [DDI0553 rB.z §D1.2.172 p.1749] [DDI0553 rB.z §D1.2.174 p.1753].
- MAIR0/MAIR1 hold Attr0-7, indexed by AttrIndx; reset UNKNOWN [DDI0553 rB.z §D1.2.169 p.1745] [DDI0553 rB.z
  §D1.2.170 p.1746].
- If no regions are implemented, CTRL/RNR/RBAR/RLAR/MAIR read as zero and ignore writes [DDI0553 rB.z
  §D1.2.168 p.1743].

## 6. FPU system registers

- CPACR.CP10/CP11 gate FP use (see §3) [DDI0553 rB.z §D1.2.14 p.1483].
- FPCCR [DDI0553 rB.z §D1.2.100 p.1633] to [DDI0553 rB.z §D1.2.100 p.1638]:
  - ASPEN: an FP instruction sets CONTROL.FPCA. Reset 1 [DDI0553 rB.z §D1.2.100 p.1633].
  - LSPEN: lazy FP state preservation. Reset 1 [DDI0553 rB.z §D1.2.100 p.1634].
  - CLRONRET: clear the FP registers on exception return. LSPENS/CLRONRETS are TZ-later [DDI0553 rB.z
    §D1.2.100 p.1634].
  - TS (TZ-later) [DDI0553 rB.z §D1.2.100 p.1635].
  - UFRDY/MMRDY/BFRDY/HFRDY/MONRDY(/SFRDY TZ-later): record whether each fault could be pended when the FP
    frame was reserved [DDI0553 rB.z §D1.2.100 p.1635] [DDI0553 rB.z §D1.2.100 p.1636].
  - SPLIMVIOL: the reserved FP frame breaks the stack limit, so lazy save skips its memory writes [DDI0553
    rB.z §D1.2.100 p.1635].
  - THREAD (mode when the frame was reserved), USER (privilege then), and S (Security owner, TZ-later; reset
    1) [DDI0553 rB.z §D1.2.100 p.1637].
  - LSPACT: lazy save pending. Reset 0 [DDI0553 rB.z §D1.2.100 p.1638].
- M33 FPCCR reset values: 0xC0000004 for the Secure view, 0xC0000000 for the Non-secure view [100230 r1p0-08
  §6.3.1 p.52]. For the no-TZ v1: 0xC0000000 (S is RAZ from Non-secure; PM0264 agrees); see
  u585-core-config.md §4.
- FPCAR: address [31:3] of the reserved FP space in the frame. Reset UNKNOWN [DDI0553 rB.z §D1.2.99 p.1632].
- FPDSCR: default AHP/DN/FZ/RMode (and FZ16/LTPSIZE) copied into FPSCR for new FP contexts [DDI0553 rB.z
  §D1.2.102 p.1641].
- MVFR0-2 (RO, 0xE000EF40-48) [DDI0553 rB.z §D1.2.178 p.1758] [DDI0553 rB.z §D1.2.179 p.1760] [DDI0553 rB.z
  §D1.2.180 p.1763]. M33 values are in [100230 r1p0-08 §3.2 p.36]; all ID
  register values are collected in u585-core-config.md §6.
- There is no FPU entry in the SVD beyond cpu.fpuPresent [SVD STM32U585 v2.1: cpu.fpuPresent].

## 7. DWT (cycle counting)

- DEMCR.TRCENA is the global enable for DWT/ITM/PMU and resets to 0 on Cold reset [DDI0553 rB.z §D1.2.37
  p.1522] [DDI0553 rB.z §D1.2.37 p.1523]. The TRM says to set it before using the DWT [100230 r1p0-08 §11.1
  p.76].
- CYCCNT counts +1 per processor clock while CYCCNTENA = 1 and TRCENA = 1, and wraps at 2^32. Reset UNKNOWN on
  Cold reset [DDI0553 rB.z §D1.2.59 p.1566]. CYCCNTENA resets to 0 [DDI0553 rB.z §D1.2.58 p.1565]. The TRM
  gives a CYCCNT reset of 0 [100230 r1p0-08 §11.2 p.77].
- DWT_CTRL carries NUMCOMP, NOCYCCNT, NOPRFCNT and the *EVTENA enables [DDI0553 rB.z §D1.2.58 p.1561] [DDI0553
  rB.z §D1.2.58 p.1562].
- 8-bit profiling counters, each gated by its *EVTENA bit and TRCENA:
  - CPICNT: extra cycles of multi-cycle instructions and fetch stalls [DDI0553 rB.z §D1.2.57 p.1559].
  - EXCCNT: cycles spent in exception entry and exit [DDI0553 rB.z §D1.2.62 p.1570].
  - FOLDCNT: adds (instructions per cycle - 1) [DDI0553 rB.z §D1.2.63 p.1571].
  - LSUCNT: extra load/store cycles [DDI0553 rB.z §D1.2.67 p.1580].
  - SLEEPCNT: sleep cycles [DDI0553 rB.z §D1.2.77 p.1591]. The M33 implements all five [100230 r1p0-08 §11.1
    p.76].
- The M33 TRM gives DWT_CTRL reset values as 0x2800000/0x2000000/0x4800000/0x4000000 [100230 r1p0-08 §11.2
  p.77]. These have 7 hex digits, so with NUMCOMP in [31:28] they look like a dropped digit. UNCLEAR: TRM typo
  vs. literal value. The STM32U585 DWT variant (full or reduced, ITM or not) is not in the SVD.

## 8. Relevance for v1 (assessment, not a citation)

| Register(s) | Boot/startup | Zephyr | FreeRTOS | CMSIS core |
|---|---|---|---|---|
| VTOR, AIRCR (PRIGROUP, SYSRESETREQ) | yes | yes | yes (PRIGROUP check) | yes |
| NVIC ISER/ICER/ISPR/ICPR/IPR, ICTR | partly | yes | yes | yes |
| ICSR (PENDSVSET, VECTACTIVE) | no | yes | yes (context switch) | yes |
| SHPR2/3 (SVCall, PendSV, SysTick) | no | yes | yes | yes |
| SysTick CSR/RVR/CVR (CALIB rarely) | no | yes (sys clock) | yes (tick) | yes (SysTick_Config) |
| CCR (DIV_0_TRP, UNALIGN_TRP), SHCSR ENA bits | maybe | yes | rarely | yes |
| CFSR/HFSR/MMFAR/BFAR | no | fault dump | fault hooks | yes |
| CPACR, FPCCR (ASPEN/LSPEN), FPCAR | FP init | yes (FPU on) | yes (port_CM33) | yes |
| MPU TYPE/CTRL/RNR/RBAR/RLAR/MAIR | no | optional | optional (MPU port) | yes |
| SCR (SLEEPDEEP/SLEEPONEXIT) | no | yes (PM) | idle hooks | yes |
| DWT CTRL/CYCCNT + DEMCR.TRCENA | no | timing/benchmarks | optional | yes |
| CPUID, MVFR*, ACTLR, AFSR, STIR | rarely | rarely | no | definitions only |
| ITNS, NSACR, AIRCR.BFHFNMINS/PRIS, SAU | TZ-later | TZ-later | TZ-later | TZ-later |
