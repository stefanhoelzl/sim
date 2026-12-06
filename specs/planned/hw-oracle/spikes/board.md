# Spike report: the board

Status: a spike's report for [feature 1](../spikes.md#spike-1-the-board), measured on 966ea64cd with the spike crate
uncommitted, on the attached NUCLEO-U575ZI-Q (DBGMCU_IDCODE 0x2001_6482).

## Question
Does the U575's core match the U585 values the simulator models
([u585-core-config.md](../../../hardware/cortex-m33/ref/u585-core-config.md)), and does `./x hw`'s container reach
the STLINK-V3E? Recorded without an expected value: DBGMCU_IDCODE, VTOR, FLASH_OPTR, and the DBGMCU freeze bits.

## What was built
- A host crate in `target/spikes/hw-oracle/` (not merged): probe-rs 0.32.0 without default features but
  `builtin-targets`, the target `STM32U575ZITxQ`, and a path dependency on `sim-vectors`. It builds in the dev
  container (`./x env cargo build --release`) and runs under `./x hw`.
- Every access goes through probe-rs's memory interface of core 0: the debug registers, DCRSR/DCRDR for the core
  registers, and DHCSR for the halt and the step. probe-rs's own core state machine isn't used.
- The guard: before any write, the spike reads FLASH_OPTR and refuses TZEN = 1 or an RDP other than 0xAA.
- The halt at reset: DHCSR.C_HALT, DEMCR.VC_CORERESET, then AIRCR.SYSRESETREQ. The spike waits for S_RESET_ST, then
  for S_HALT. At its end it clears DEMCR, resets the halted core, and clears C_DEBUGEN, so the flash image runs from
  its reset vector.
- No flash, option byte, or FLASH register is written.

## Numbers
The readings fall into three groups: what the ISA vectors depend on, the board's configuration that the oracle checks
before it runs, and the characterization of the core's system blocks (SysTick, DWT, FPB, the security registers),
which a later specification of each block takes up.

### The probe and the halt at reset
- The container reaches the probe: `STLink V3 -- 0483:374e:0036004E3331510A33323639`, SWD at 24 000 kHz as asked.
  The host needs a udev rule with `TAG+="uaccess"` for 0483:374e; without it, probe-rs can't open the device.
  The probe's memory access needs the core's clock: with HCLK divided by 16 (RCC_CFGR2.HPRE 0b1011), the accesses at
  24 000 kHz SWD fail, and the board recovers at 200 kHz SWD. The spikes run on the reset clock, HPRE /1.
- The halt at reset: the first DHCSR read after SYSRESETREQ is 0x0200_0001 (S_RESET_ST, C_DEBUGEN), at the halt
  0x0003_0003 (S_HALT, S_REGRDY, C_HALT, C_DEBUGEN). The pc is 0x0800_0258, the flash image's reset vector
  (0x0800_0259), and SP 0x2003_0000, its initial SP: no instruction of the flash image ran. DFSR then reads 0x9
  (VCATCH, HALTED). VTOR reads 0x0800_0000.
- DHCSR with the flash image running and the debugger attached: 0x0500_0001 (S_RESTART_ST, S_RETIRE_ST, C_DEBUGEN).
  After a SYSRESETREQ of the halted core without VC_CORERESET: 0x0300_0009 (S_RESET_ST, S_RETIRE_ST, C_MASKINTS,
  C_DEBUGEN). The warm reset clears C_HALT, so the core runs, and keeps C_DEBUGEN and C_MASKINTS.

### What the ISA vectors depend on
The core and its instruction set options, which decide the encodings that are UNDEFINED, and the fixed context every
case starts from.

| Register | Read | u585-core-config.md | |
|---|---|---|---|
| CPUID | 0x410F_D214 | 0x410F_D214 (r0p4) | same |
| ID_PFR0 | 0x0000_0030 | 0x0000_0030 | same |
| ID_PFR1 | 0x0000_0200 | 0x0000_0200 | same |
| ID_DFR0 | 0x0020_0000 | 0x0020_0000 | same |
| ID_AFR0 | 0x0000_0000 | 0x0000_0000 (assumed) | same |
| ID_MMFR0 to ID_MMFR3 | 0x0010_1F40, 0, 0x0100_0000, 0 | the same | same |
| ID_ISAR0 to ID_ISAR5 | 0x0110_1110, 0x0221_2000, 0x2023_2232, 0x0111_1131, 0x0131_0132, 0 | the same | same |
| MVFR0 to MVFR2 | 0x1011_0021, 0x1100_0011, 0x0000_0040 | the same | same |
| CTR | 0x8000_C000 | 0x8000_C000 | same |
| CLIDR | 0x0000_0000 | 0 | same |
| ACTLR | 0x0000_0000 | 0 | same |
| MPU_TYPE, MPU_CTRL | 0x0000_0800, 0 | 0x0000_0800, 0 | same |
| FPCCR, FPDSCR | 0xC000_0000, 0 | 0xC000_0000, 0 | same |

Recorded besides: CPACR 0, CCR 0x0000_0201, AIRCR 0xFA05_2000, SHCSR 0, DEMCR 0 (after the reset). The view of the
security state with TZEN = 0 is in [the TZEN = 0 spike](tzen0.md).

### The board's configuration, checked before a run
Not a behavior the simulator models: the state the oracle requires of the board.
- DBGMCU_IDCODE 0x2001_6482: DEV_ID 0x482, REV_ID 0x2001, revision X [RM0456 r7 §75.12.4 p.3617].
- FLASH_OPTR 0x1BEF_F8AA: TZEN 0, RDP 0xAA, IWDG_SW 1, IWDG_STOP 1, IWDG_STDBY 1, WWDG_SW 1, nSWBOOT0 0, nBOOT0 1,
  SRAM2_RST 1, SRAM_RST 1. TZEN 0 and RDP 0xAA are the oracle's preconditions, and IWDG_SW 1 keeps a hardware
  watchdog from resetting the board in a run. ST's production value is 0x1FEF_F8AA [RM0456 r7 §7.9.13 p.342]; this
  board differs in nSWBOOT0 only, so it boots from the option bit nBOOT0 (1, main flash) instead of the BOOT0 pin.
  FLASH_NSBOOTADD0R 0x0800_007F, NSBOOTADD1R 0x0BF9_007F, the production values [RM0456 r7 §7.9.14 p.344]
  [RM0456 r7 §7.9.15 p.345].
- DBGMCU_CR 0x0000_0006 (DBG_STOP and DBG_STANDBY), written by probe-rs's attach sequence
  (`vendor/st/sequences/stm32_armv8.rs`, `debug_device_unlock`). Every freeze register (APB1LFZR, APB1HFZR, APB2FZR,
  APB3FZR, AHB1FZR, AHB3FZR) reads 0: no watchdog or timer stops while the core is halted. IWDG_SW = 1, so no
  watchdog runs from reset; the halt at reset keeps the flash image from starting one.

### The characterization of the core's system blocks
Values no instruction's result depends on; the specification of each block takes them up and checks them again.

| Register | Read | u585-core-config.md | |
|---|---|---|---|
| SYST_CSR | 0x0000_0000 | 0 | same |
| SYST_CALIB | 0x0010_03E8 | UNCLEAR: 0x0000_03E8, 0x4000_03E8, or 0xC000_0000 | none of the three |
| FP_CTRL, FP_COMP0-7 | 0x1000_0080, all 0 | 0x1000_0080, 0 | same |
| DWT_CTRL | 0x4000_0000 (with and without DEMCR.TRCENA) | 0x4000_0000 | same |
| NSACR | 0x0000_0000 | 0x0000_0CFF | differs |
| DSCSR | 0x0000_0000 | 0 | same |

Recorded besides: DAUTHSTATUS 0x0000_000F, SAU_CTRL 0, SAU_TYPE 0. SYST_CSR takes CLKSOURCE: 4 written reads 4, 0
written reads 0, so NOREF = 0 (a reference clock exists).

## Verdict
- The U575's core matches the U585 values the simulator models in every register the ISA vectors depend on: CPUID
  r0p4, the ID_* and MVFR registers, CTR, CLIDR, ACTLR, MPU_TYPE, and FPCCR.
- Of the system blocks' values, SYST_CSR, FP_CTRL, and DWT_CTRL match; two registers differ, for their blocks'
  specifications:
  - NSACR reads 0, RAZ/WI: stepped stores of 0xCFF, 0x400, and 3 and a debugger write of 0xCFF all read back 0,
    without a fault; an unprivileged access raises a BusFault ([tzen0.md](tzen0.md)).
    - The silicon implements the Security Extension, which TZEN enables [PM0264 r8 §2.2 Table 17 p.20]
      [RM0456 r7 §22.2 p.912].
    - With TZEN = 0, software sees the not-implemented view: AIRCR.BFHFNMINS RAO/WI at reset
      [DDI0553 rB.z §D1.2.3 p.1459], ID_PFR1 and DAUTHSTATUS, which no security state banks, and DHCSR.S_SDE 0.
    - NSACR 0 departs from that view's "returns 0x00000CFF" [DDI0553 rB.z §D1.2.181 p.1764]. It matches the M33
      TRM: reset 0 [100230 r1p0-08 Table 3-1 p.33], UNKNOWN without the extension
      [100230 r1p0-08 Table 7-2 p.56].
    - FP works with NSACR 0 once CPACR enables CP10 and CP11, so the value gates nothing the core's model does.
  - SYST_CALIB reads 0x0010_03E8: NOREF 0, SKEW 0, TENMS 0x10_03E8. It is stable over 64 reads, 4 resets, stepped
    loads, and changes of SYSTICKSEL, HPRE, and CLKSOURCE; SYST_CALIB_NS (0xE002_E01C) reads 0.
    - TENMS resets to an IMPLEMENTATION DEFINED value [DDI0553 rB.z §D1.2.240 p.1853].
    - The value is RM0456's 0x3E8 [RM0456 r7 §22.2 p.912] plus bit 20, which no document gives.
    - PM0264's NOREF 1 and TENMS 0 [PM0264 r8 §4.4.4 Table 87 p.207] are the generic Cortex-M33 text: NOREF reads
      0 and CLKSOURCE is writable.
- `./x hw`'s container reaches the STLINK-V3E, once the host's udev rule covers it.
- The halt at reset is exact: the core stops on the flash image's reset vector with no instruction run.

## First divergence
NSACR: 0x0000_0000 against the expected 0x0000_0CFF, DDI0553's value without the Security Extension; the M33 TRM's
reset value is 0, as the board reads. Then SYST_CALIB, 0x0010_03E8 against no agreed value. Both belong to the
characterization of the system blocks, not to the ISA vectors. Capture queue item 8 asks for the same reads after a
power-on without a debugger; it waits for that characterization, outside this milestone.
