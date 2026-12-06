# Spike report: TZEN = 0

Status: a spike's report for [feature 1](../spikes.md#spike-2-tzen--0), measured on 966ea64cd with the spike crate
uncommitted, on the attached NUCLEO-U575ZI-Q (DBGMCU_IDCODE 0x2001_6482, FLASH_OPTR 0x1BEF_F8AA, TZEN 0).

## Question
Does the core with TZEN = 0 behave as a Cortex-M33 without the Security Extension: the capture list of
[tzen0.md](../../../hardware/cortex-m33/ref/tzen0.md#4-open-points-unclear-and-hw-capture-list), items 1 to 11,
and capture-queue items 1 and 6? Does a case need any setup of the security state?

## What was built
- The crate of [the board spike](board.md). The spikes' area in SRAM2 at 0x2003_0000 holds:
  - a vector table of 141 entries, whose address goes into VTOR;
  - handlers that are `b .` loops;
  - the setup instructions;
  - the stepped instruction at 0x2003_0900;
  - the stacks, MSP at 0x2003_2000 and PSP at 0x2003_1800.
- SHCSR enables MemManage, BusFault, and UsageFault. DEMCR sets TRCENA and the seven fault catches (VC_HARDERR,
  VC_INTERR, VC_BUSERR, VC_STATERR, VC_CHKERR, VC_NOCPERR, VC_MMERR).
- Each observation starts from a fresh core: a SYSRESETREQ halted by VC_CORERESET, then the area, VTOR, SHCSR, and
  DFSR cleared.
- The debugger writes the registers, the pc, and CONTROL. One instruction is stepped with C_STEP and C_MASKINTS.
  The spike then reads the core registers, CFSR, HFSR, BFAR, and DFSR.
- What software sees comes from stepped loads and stores (`ldr r1, [r0]`, `str r1, [r0]`), not from the debugger's
  own accesses.

## Numbers
| Item | Observation | Expected (tzen0.md) |
|---|---|---|
| 1 | LR on SVC entry from Thread mode on PSP: 0xFFFF_FFBC, privileged and unprivileged; from MSP: 0xFFFF_FFB8 | 0xFFFF_FFBC |
| 2 | ID_PFR1 by stepped load: 0x0000_0200, bits 7:4 = 0 | 0 |
| 3 | DAUTHSTATUS by stepped load: 0x0000_000F (NSID 0b11, NSNID 0b11, SID 0b00, SNID 0b00) | Secure fields 0b00 without the Security Extension [DDI0553 rB.z §D1.2.21 pp.1498-1500] |
| 4 | 0xE002_ED00 and 0xE002_E010, privileged: 0, no fault; unprivileged: BusFault, CFSR 0x0000_8200 (PRECISERR, BFARVALID), BFAR the address | RAZ/WI privileged, BusFault unprivileged |
| 5 | AIRCR 0xFA05_2000: BFHFNMINS (bit 13) 1, PRIS (bit 14) 0. A stepped store of 0x05FA_0004 to AIRCR resets the device: S_RESET_ST, the pc on the flash image's reset vector, VTOR back to 0x0800_0000 | bit 13 = 1, bit 14 = 0; SYSRESETREQ resets |
| 6 | NSACR: load 0; stores of 0, 0xCFF, 0x400, and 3 without a fault, each read back 0; a debugger write of 0xCFF reads back 0; an unprivileged load raises a BusFault (CFSR 0x8200). RAZ/WI | 0x0000_0CFF |
| 6, FP | With NSACR 0: `vmov s0, r0` and `vadd.f32` raise UsageFault NOCP (CFSR 0x0008_0000) with CPACR 0, and complete with CPACR 0x00F0_0000 (S0 written, CONTROL.FPCA set) | CP10 and CP11 always accessible |
| 7 | SAU_CTRL: load 0, store 1, load 0. SAU_TYPE: load 0, store 0xFF, load 0 | RAZ/WI; SAU_TYPE 0 or 8 UNCLEAR |
| 8 | BXNS r0, VLSTM r0, TTA r1, r0: UsageFault UNDEFINSTR (CFSR 0x0001_0000). TT r1, r0 completes (R1 0x000C_0000: R and RW set, MRVALID 0). SG: only the pc moves, by 4 | UNDEFINSTR; TT available; SG a NOP |
| 9 | Return from the SVC handler with LR 0xFFFF_FFFD over a PSP thread frame: no fault; Thread mode, pc after the SVC (0x2003_0902), PSP 0x2003_1800 (the frame popped), CONTROL.SPSEL 1. The same as with 0xFFFF_FFBC | UNPREDICTABLE; the simulator ignores S, ES, and DCRS |
| 10 | Loads from the Secure aliases return the Non-secure addresses' data, without a fault, stepped and by the debugger: 0x0C00_0004 the flash's word 4 (0x0800_0259, its reset vector), 0x3000_0000 SRAM1's marker 0x1234_5678, 0x5602_0C00 RCC_CR 0x35, 0x5000_0000 TIM2_CR1 0 like 0x4000_0000 | not documented |
| 11 | VTOR at reset: 0x0800_0000, NSBOOTADD0R 0x0800_007F bits 31:7 | from NSBOOTADDx, wiring UNCLEAR |

- SHCSR takes 0xF_0000 from the debugger as 0x7_0000: SECUREFAULTENA (bit 19) is RAZ/WI. DSCSR and SFSR read 0.
  DHCSR.S_SDE reads 0, RES0 without the Security Extension [DDI0553 rB.z §D1.2.39 p.1533].
- A second run repeated the stepped loads of items 4, 6, 7, and 10 and of DSCSR and SFSR with R1 set to
  0xDEAD_BEEF before each, so a load that doesn't write R1 shows. Each read the same value.
- Item 10's aliases, again with fresh markers in both directions: SRAM1 0x2000_0010 and 0x3000_0010, SRAM3
  0x2004_0010 and 0x3004_0010, SRAM4 0x2800_0010 and 0x3800_0010, and TIM2_ARR 0x4000_002C and 0x5000_002C (its
  clock on). A store through either address reads back through the other. Flash words 0, 4, 8, 0x100, and 0x1000
  are the same at 0x0800_xxxx and 0x0C00_xxxx.
- The vector catch fires for every fault this spike provokes: BusFault and UsageFault (UNDEFINSTR, NOCP) halt on
  the handler's first instruction with DFSR 0x9 (VCATCH, HALTED). SVC, which has no catch, halts after its entry with
  DFSR 0x1 (HALTED): a halting step ends after an exception entry in any case.

## Verdict
- **The core with TZEN = 0 is a Cortex-M33 without the Security Extension** in all 11 items. The decisive one, the LR
  on exception entry from Thread mode on PSP, is 0xFFFF_FFBC.
- The silicon implements the Security Extension and TZEN enables it [PM0264 r8 §2.2 Table 17 p.20]
  [RM0456 r7 §22.2 p.912]. With TZEN = 0, software sees the view of a core without it:
  - AIRCR.BFHFNMINS is RAO/WI from reset; a core that resets into Secure state resets it to 0
    [DDI0553 rB.z §D1.2.3 p.1459].
  - ID_PFR1 and DAUTHSTATUS, which no security state banks [DDI0553 rB.z §D1.2.141 p.1705]
    [DDI0553 rB.z §D1.2.21 p.1498], read the not-implemented values.
  - DHCSR.S_SDE reads 0, and the core resets into Non-secure state.
- A case needs no setup of the security state, as tzen0.md expects. The core resets to the only state there is.
- tzen0.md's open points, answered:
  - SAU_TYPE reads 0.
  - The Secure aliases alias the Non-secure memory.
  - VTOR at reset is NSBOOTADD0R bits 31:7.
  - A return with S = 1 and ES = 1 behaves as S = 0 and ES = 0, which confirms the simulator's choice to ignore
    those bits.
  - SYSRESETREQ resets the device, so PM0264's RAZ/WI is the table error tzen0.md took it for.
- The one divergence is NSACR, RAZ/WI, which reads 0, not 0xCFF. It doesn't gate FP: CPACR alone decides NOCP. A
  model that returns 0xCFF is wrong in the value software reads, and right in its effect.

## First divergence
Item 6: NSACR reads 0x0000_0000 by a stepped load, against tzen0.md's 0x0000_0CFF, DDI0553's value for a core
without the Security Extension [DDI0553 rB.z §D1.2.181 p.1764]. The debugger reads the same
([board.md](board.md)). The M33 TRM agrees with the board: NSACR resets to 0 [100230 r1p0-08 Table 3-1 p.33] and is
UNKNOWN without the extension [100230 r1p0-08 Table 7-2 p.56]. Every other item matches the no-Security-Extension
reading or settles an UNCLEAR point.
