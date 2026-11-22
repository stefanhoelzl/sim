# RCC requirements

Model: `sim_periph_stm32::rcc::Rcc`
Sources: RM0456 Rev 7 ch. 11 (pp.483-609) plus §2.3.2 Table 6 (p.145) and §22.3 Table 186 (p.913); SVD
`CMSIS/SVD/STM32U585.svd` (Keil STM32U5xx_DFP 3.2.0); ES0499 Rev 12; DS13086 Rev 10 (start-up times, stub only);
STM32CubeU5 HAL d88042d as second opinion. Printed page = PDF page.
Instances: RCC, one instance.
Read first: [timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md),
[USART decisions](../usart/decisions.md) (policies P2, P5, P7, and P8), [TZEN = 0](../../../sim-cortex-m/spec/ref/tzen0.md),
[acceptance-boot amendment](spec-acceptance-boot.md)

The RCC produces the clock lines and the peripheral resets of the machine from its registers. Real behavior is
modeled only for what the bench firmware needs. The original scope of this spec is a `plat_init`
(`bench/firmware/targets/u585/plat.c`) of four read-modify-writes (AHB1ENR.GPDMA1EN, AHB2ENR1.GPIOAEN,
APB1ENR1.TIM2EN..TIM4EN, APB2ENR.USART1EN) on the reset clock tree (`plat.h`: MSIS 4 MHz, all prescalers 1, timer
clock 4 MHz, USART1 kernel clock = PCLK2), with no bench code touching any other RCC register, the clock switch,
FLASH_ACR, or PWR (both planners grepped; the reconciler re-read `plat.c`, `plat.h`, `stm32.h`, and the scenarios).
The bench runs at 160 MHz: `plat_clock_160mhz` (`plat.c`) sets PWR VOSR, FLASH_ACR, PLL1, and the clock switch.
The [acceptance-boot amendment](spec-acceptance-boot.md) widens the scope to it (the `plat_init` row of
"HAL and bench flag sequences"). This spec leaves out (no requirement, no storage beyond the SVD) low-power modes
(Stop, Standby, and Shutdown entry and exit, SMENR/SRDAMR/STOPWUCK semantics, autonomous mode), voltage scaling
(PWR), clock measurement through timers, access wait states (cost model only, not observable in L3), and electrical
oscillator properties. Decisions that pick the RM over the U5-family SVD, and the port names for the implementer, are in
[decisions.md](decisions.md); conflicts in [conflicts.md](conflicts.md); the planners' extractions in
`archive/extractions/rcc/` at `922dd838`.

```text
 MSIS 4 MHz ──► sysclk ──► HPRE ──► hclk ──┬──► PPRE1..3 ──► pclk1, pclk2, pclk3 ──┐
                                           ├──► / 8 ──► systick_ref_ck            │
                                           ▼                                      │
 ENR bit of a peripheral ─────────────►  gate ◄───────────────────────────────────┘
                                           │
                                           └──► <periph>_hclk, _pclk, _ker_ck
 RSTR bit of a peripheral, system reset ──► OR ──► <periph>_rst
```

## Terms
- `hc`: one cycle of the `hclk` line (250 ns after reset).
- Clock line: an RCC `Clock` output (frequency or off); the names are in [decisions.md](decisions.md).
- `t_w`: the instant of the bus write.
- Origin and status of a requirement: every requirement gives its origin (`A:`/`B:` IDs, mapping table at the end)
  and its status: `agreed`, `resolved` (conflict decided with evidence, [conflicts.md](conflicts.md)), `one-sided`
  (one planner, checked against the source), `new` (found during reconciliation), or `decided` (the sources do not
  decide it; the decision is recorded in [conflicts.md](conflicts.md)). No requirement is UNRESOLVED.
- Scope tags: `v1: in` = modeled. `v1: stub` = register storage per SVD (that storage is `in`: layout, reset values,
  read-back and access rules are `in` requirements), behavior not modeled. Stub tests are tagged `[stub]`
  (policy P5, [USART decisions](../usart/decisions.md)): planned only, written as code when the requirement is
  promoted.
- Policies reused from the [USART decisions](../usart/decisions.md): P2 reserved bits read 0 and ignore writes
  (writable mask = SVD fields, minus the bits [decisions.md](decisions.md) D-RCC-7 declares reserved on the U585), P5,
  P7 (write-only registers read 0), P8 (sub-word accesses act per byte lane, without a warning), and the global
  [timing convention](../../../sim-board-stm32u585/spec/ref/timing-convention.md).
- TrustZone: v1 runs with TZEN = 0 ([tzen0.md](../../../sim-cortex-m/spec/ref/tzen0.md)), all RCC registers
  non-secure [RM0456 r7 §11.5.1 p.506].

## Ports
The ports are in [decisions.md](decisions.md) "Ports". Each input takes a change of its source as the
[input sampling](../README.md#input-sampling) rule says:

| Input | Sampling | Cite or decision | Instant against a reaction in the source's instant |
|---|---|---|---|
| `reset` | framework-sampled, root clock, `k = 1` | model decision ([input sampling](../README.md#input-sampling)); RCC-010-system-reset, RCC-088-system-reset-or | later by 1 ps: the registers and every `*_rst` output change 1 ps after the line. Moves `rcc_periph_reset.rs` (the two tests that drive `reset` and read the outputs in the drive's instant: hc(10), hc(13), hc(9)). The tests of `tests/rcc/` read one cycle after the assertion: unchanged. |
| `lse` | polled (clock) | RCC-092-lserdy-set..RCC-096-lsesysrdy-clear, RCC-117-lsesysen-before-lserdy, RCC-118-lseon-clear-sysrdy: whether it runs is read at the `BDCR` write | none |
| `dbp` | polled | RCC-090-bdcr-dbp-gate: read at the `BDCR` write; PWR-026-dbp-output changes in the `DBPR` write instant [RM0456 r7 §10.10.11 p.458] | none |

The inputs of stub requirements are not ports of the model: no modeled behavior reads them, so each gets its port
when its requirement is promoted. These are the reset sources `nrst`, `sysresetreq`, `iwdg_reset`, and `wwdg_reset`
(RCC-074-reset-source-flags, RCC-075-sysresetreq-flag; at promotion framework-sampled, root clock, `k = 1`) and the
HSE crystal `hse` (RCC-066-hse-oscillator; at promotion polled, as a clock). Until then the `CSR` reset flags keep
their power-on value through every system reset (RCC-010-system-reset).

## Instances, layout, access

## RCC-001-register-window RCC register window
Status: in (v1)
The RCC register block shall be at 0x4602_0C00 (non-secure) with a secure alias at 0x5602_0C00, 1 KB.
Cite: [RM0456 r7 §2.3.2 Table 6 p.145]  SVD: RCC 0x46020C00, SEC_RCC 0x56020C00  Src: A-001, B-001 agreed.

## RCC-002-register-offsets Register offsets
Status: in (v1)
The RCC shall place its registers at CR 0x000, ICSCR1 0x008, ICSCR2 0x00C, ICSCR3 0x010, CRRCR 0x014, CFGR1 0x01C,
CFGR2 0x020, CFGR3 0x024, PLL1CFGR 0x028, PLL2CFGR 0x02C, PLL3CFGR 0x030, PLL1DIVR 0x034, PLL1FRACR 0x038, PLL2DIVR
0x03C, PLL2FRACR 0x040, PLL3DIVR 0x044, PLL3FRACR 0x048, CIER 0x050, CIFR 0x054, CICR 0x058, AHB1RSTR 0x060, AHB2RSTR1
0x064, AHB2RSTR2 0x068, AHB3RSTR 0x06C, APB1RSTR1 0x074, APB1RSTR2 0x078, APB2RSTR 0x07C, APB3RSTR 0x080, AHB1ENR
0x088, AHB2ENR1 0x08C, AHB2ENR2 0x090, AHB3ENR 0x094, APB1ENR1 0x09C, APB1ENR2 0x0A0, APB2ENR 0x0A4, APB3ENR 0x0A8,
AHB1SMENR 0x0B0, AHB2SMENR1 0x0B4, AHB2SMENR2 0x0B8, AHB3SMENR 0x0BC, APB1SMENR1 0x0C4, APB1SMENR2 0x0C8, APB2SMENR
0x0CC, APB3SMENR 0x0D0, SRDAMR 0x0D8, CCIPR1 0x0E0, CCIPR2 0x0E4, CCIPR3 0x0E8, BDCR 0x0F0, CSR 0x0F4, SECCFGR 0x110
and PRIVCFGR 0x114, with the field layout of the SVD.
Cite: [RM0456 r7 §11.8.53 Table 119 pp.604-609; §11.8.1-§11.8.52 headers]  SVD: RCC.* addressOffset (52 registers,
all agree)  Src: A-003, B-002 agreed.

## RCC-003-reserved-writable-bits Reserved bits and writable bits
Status: in (v1)
The RCC shall read reserved bits as 0 and ignore writes to them. Writable bits are the SVD fields, except the bits of
peripherals that the U585 does not have (decisions.md D-RCC-7). Resulting masks of the four bench registers: AHB1ENR
0xD107_110F, AHB2ENR1 0xD9BF_55FF, APB1ENR1 0x017E_483F, APB2ENR 0x0067_7800; CFGR2 0x001F_077F (no DPRE).
Cite: [RM0456 r7 §11.8 field tables "Res., must be kept at reset value"; per-bit notes "only available on some
devices ... consider this bit as reserved"]  SVD: field lists  Src: A-027, B-004 agreed; absent-device bits resolved
(CONFLICT-RCC-04). Policy P2.

## RCC-004-read-only-fields Read-only fields ignore writes
Status: in (v1)
The RCC shall ignore bus writes to read-only fields (CR.MSISRDY, MSIKRDY, HSIRDY, HSI48RDY, SHSIRDY, HSERDY,
PLL1RDY..PLL3RDY; CFGR1.SWS; ICSCR1.MSICAL0..3; ICSCR3.HSICAL; CRRCR.HSI48CAL; CIFR; CSR reset flags bits 31:25)
and still take the writable bits of the same write. CICR shall read 0.
Cite: [RM0456 r7 §11.8.1 p.512, §11.8.2 p.516, §11.8.4 p.519, §11.8.5 p.520, §11.8.6 p.520, §11.8.19 p.537,
§11.8.20 p.539 (CICR "w"), §11.8.50 p.600]  SVD: read-only fields (CR ro mask 0x2A02_A424), CICR write-only
Src: B-005 one-sided (A covers CIFR/CICR in its rcc_014 test). CICR read value: policy P7.

## RCC-005-access-widths Word, half-word and byte accesses
Status: in (v1)
When the bus makes a word, half-word or byte access to an RCC register, the RCC shall act on the addressed byte lanes
only, without a bus error and without a trace warning: a write changes those lanes, and a read returns them. This
includes a byte access to PLL1FRACR, PLL2FRACR and PLL3FRACR, for which the RM lists only word and half-word access.
Cite: [RM0456 r7 §11.8.1 p.512 "word, half-word, and byte access" (all register headers except §11.8.13 p.531,
§11.8.15 p.533, §11.8.17 p.535: "word and half-word access", no consequence of a byte access stated); §2.1.12 p.133
(the 8- and 16-bit transform is the APB bridges'); Table 6 p.145 (RCC on AHB3)]
Src: A-004, B-006 resolved (CONFLICT-RCC-03: register access is `in`); revised in
[decisions](decisions.md#a-byte-access-to-a-fractional-register-without-a-warning-2026-11-16). Policy P8. Deviation,
HW-CHECK (hw-capture-queue 36): the RM states no answer to a byte access of the three fractional registers, and
firmware that follows their register headers never makes one.

## RCC-006-set-only-bits Set-only bits
Status: in (v1)
ICSCR1.MSIRGSEL, APB1ENR1.WWDGEN and CR.CSSON shall be set-only: writing 1 sets the bit, writing 0 has no effect; a system reset
clears them.
Cite: [RM0456 r7 §11.8.2 bit 23 p.517 ("rs", "Write 0 has no effect"); §11.8.33 bit 11 p.562-564 ("rs", "set by
software ... reset by hardware system reset"); §11.8.1 bit 19 p.513 (CSSON "rs", "set only and is cleared by
reset")]  SVD: all read-write (decisions.md D-RCC-4)  Src: B-032, B-064 one-sided; CSSON new (citation check) (A has MSIRGSEL set-only inside its stub A-043). WWDG option-byte set (WWDG_SW = 0): excluded (option bytes
not modeled; default WWDG_SW = 1).

## RCC-007-csr-range-write-gate CSR range writes gated by MSIRGSEL
Status: in (v1)
While ICSCR1.MSIRGSEL = 0, bus writes to CSR.MSISSRANGE and CSR.MSIKSRANGE shall be ignored; while MSIRGSEL = 1 they
shall be stored, without changing the running MSIS/MSIK frequency.
Cite: [RM0456 r7 §11.8.50 bits 15:12 and 11:8 p.601 ("can be written only when MSIRGSEL = 1"; range "used after
exiting Standby mode")]  SVD: CSR.MSISSRANGE, MSIKSRANGE  Src: B-034 one-sided.

## RCC-008-seccfgr-tzen0 SECCFGR with TZEN 0
Status: in (v1)
While TZEN = 0, RCC_SECCFGR shall read 0 and ignore bus writes.
Cite: [RM0456 r7 §11.8.51 p.602 ("When the system is not secure (TZEN = 0), this register is read as 0, and the
register write is ignored")]
SVD: SECCFGR resetValue 0  Src: A-025, B-053 agreed.

## RCC-009-plain-storage Remaining writable bits plain storage
Status: in (v1)
Every writable bit that no other requirement gives a behavior shall be plain read/write storage without effect in v1
(e.g. CR.MSIKERON, HSIKERON, CSSON storage per RCC-006-set-only-bits; CFGR1.STOPWUCK, STOPKERWUCK, MCOSEL; ICSCR2; ICSCR3.HSITRIM; PLLxCFGR/DIVR/FRACR; CIER;
the RSTR, ENR and SMENR bits; SRDAMR; CCIPR1..3; PRIVCFGR).
Cite: [RM0456 r7 §11.8.1-§11.8.48, §11.8.52]  SVD: read-write fields  Src: A-054, B-064 resolved (CONFLICT-RCC-02:
storage of stub-feature registers is `in`). Their behavior is the `[stub]` requirements RCC-060-hpre-decode..RCC-087-rstr-release.

## Reset

## RCC-010-system-reset System reset restores registers
Status: in (v1)
When the system reset input is asserted, the RCC shall return every register to its reset value, except the CSR reset
flags (bits 31:25), CR.HSEBYP (bit 18), CR.HSEEXT (bit 20), and BDCR, which keep their value; the clock lines shall
follow the reset register values.
Cite: [RM0456 r7 §11.3.2 p.484 (system reset); §11.8.1 p.512 ("HSEBYP and HSEEXT are cleared upon power-on reset.
They are not affected upon other types of reset"); §11.8.50 p.600 ("Reset by system reset, except reset flags by power
reset only"); §11.8.49 p.597 ("Any internal or external reset does not have any effect on these bits")]
Src: B-051, A-024 agreed (A in its harness `sys_reset()`); CR.HSEBYP and CR.HSEEXT added by a later behavior question
(decisions.md "System reset keeps CR.HSEBYP and CR.HSEEXT"). Which flag the reset sets: RCC-074-reset-source-flags (stub).

## RCC-011-cr-reset CR reset value
Status: in (v1)
On reset, CR shall read 0x0000_0035 (MSISON, MSISRDY, MSIKON, MSIKRDY set).
Cite: [RM0456 r7 §11.8.1 p.512]  SVD: 0x00000035  Src: A-005, B-010 agreed.

## RCC-012-icscr1-reset ICSCR1 reset value
Status: in (v1)
On reset, ICSCR1 shall read 0x4400_0000: MSISRANGE = 4, MSIKRANGE = 4, MSIRGSEL = 0, MSIBIAS = 0, and MSICAL0..3 = 0
(the documented constant for the factory-programmed fields, decisions.md D-RCC-6).
Cite: [RM0456 r7 §11.8.2 p.516 "0x440X XXXX, X is factory-programmed"]  SVD: 0x44000000  Src: A-006, B-011 agreed
(OPEN-RCC-1 / OPEN-1 resolved by D-RCC-6).

## RCC-013-icscr2-reset ICSCR2 reset value
Status: in (v1)
On reset, ICSCR2 shall read 0x0008_4210.
Cite: [RM0456 r7 §11.8.3 p.518]  SVD: 0x00084210  Src: A-007, B-012 agreed.

## RCC-014-icscr3-crrcr-reset ICSCR3 and CRRCR reset values
Status: in (v1)
On reset, ICSCR3 shall read 0x0010_0000 and CRRCR 0x0000_0000 (factory-programmed HSICAL and HSI48CAL = 0, D-RCC-6).
Cite: [RM0456 r7 §11.8.4 p.519 "0x0010 0XXX", §11.8.5 p.520 "0x0000 0XXX"]  SVD: 0x00100000, 0  Src: A-008, B-013
resolved (B tagged stub; CONFLICT-RCC-02).

## RCC-015-cfgr1-cfgr3-reset CFGR1 and CFGR3 reset values
Status: in (v1)
On reset, CFGR1 and CFGR3 shall read 0x0000_0000.
Cite: [RM0456 r7 §11.8.6 p.520, §11.8.8 p.524]  SVD: 0  Src: A-009, A-011, B-015 agreed.

## RCC-016-cfgr2-reset CFGR2 reset value
Status: in (v1)
On reset, CFGR2 shall read 0x0000_0000 (the STM32U585 value; the SVD 0x0000_6000 is the U59x/5Ax/5Fx/5Gx value).
Cite: [RM0456 r7 §11.8.7 p.522 "0x0000 0000 (for STM32U535/545/575/585)"]  SVD: 0x00006000 (decisions.md D-RCC-1)
Src: A-010, B-016 agreed.

## RCC-017-pll-regs-reset PLL register reset values
Status: in (v1)
On reset, PLL1CFGR, PLL2CFGR, PLL3CFGR, PLL1FRACR, PLL2FRACR and PLL3FRACR shall read 0, and PLL1DIVR, PLL2DIVR and
PLL3DIVR shall read 0x0101_0280.
Cite: [RM0456 r7 §11.8.9-§11.8.17 pp.525-535]  SVD: 0 / 0x01010280  Src: A-012, A-013, B-014, B-026 resolved (B
tagged stub; CONFLICT-RCC-02).

## RCC-018-cier-cifr-reset CIER and CIFR reset values
Status: in (v1)
On reset, CIER and CIFR shall read 0.
Cite: [RM0456 r7 §11.8.18 p.536, §11.8.19 p.537]  SVD: 0  Src: A-014, B-026 resolved (CONFLICT-RCC-02).

## RCC-019-rstr-reset RSTR registers reset to zero
Status: in (v1)
On reset, AHB1RSTR, AHB2RSTR1, AHB2RSTR2, AHB3RSTR, APB1RSTR1, APB1RSTR2, APB2RSTR and APB3RSTR shall read 0.
Cite: [RM0456 r7 §11.8.21-§11.8.28 pp.540-552]  SVD: 0  Src: A-015, B-022 agreed.

## RCC-020-ahb1enr-reset AHB1ENR reset value
Status: in (v1)
On reset, AHB1ENR shall read 0xD000_0100 (bits 31, 30, 28 and 8 set), not the SVD value 0xD020_0100 (which adds
DCACHE2EN, absent on the U585).
Cite: [RM0456 r7 §11.8.29 p.553 "0xD000 0100 (for STM32U535/545/575/585)"]  SVD: 0xD0200100 (D-RCC-2)
Src: A-016, B-017 agreed.

## RCC-021-ahb2enr1-reset AHB2ENR1 reset value
Status: in (v1)
On reset, AHB2ENR1 shall read 0xC000_0000 (SRAM3EN, SRAM2EN).
Cite: [RM0456 r7 §11.8.30 p.556 "0xC000 0000 (for STM32U575/585/59x/5Ax/5Fx/5Gx)"]  SVD: 0xC0000000
Src: A-017, B-018 agreed.

## RCC-022-ahb2enr2-reset AHB2ENR2 reset value
Status: in (v1)
On reset, AHB2ENR2 shall read 0x0000_0000, not the SVD value 0x8000_0000.
Cite: [RM0456 r7 §11.8.31 p.560 "0x0000 0000 (for STM32U535/545/575/585)"]  SVD: 0x80000000 (D-RCC-3)
Src: A-018, B-019 agreed.

## RCC-023-other-enr-reset AHB3ENR and APBENR reset values
Status: in (v1)
On reset, AHB3ENR shall read 0x8000_0000 (SRAM4EN), and APB1ENR1, APB1ENR2, APB2ENR and APB3ENR shall read 0.
Cite: [RM0456 r7 §11.8.32 p.561, §11.8.33 p.562, §11.8.34 p.564, §11.8.35 p.566, §11.8.36 p.568]  SVD: agree
Src: A-019, A-020, B-020, B-021 agreed.

## RCC-024-smenr-reset SMENR reset values
Status: in (v1)
On reset, every writable bit of AHB1SMENR, AHB2SMENR1, AHB2SMENR2, AHB3SMENR, APB1SMENR1, APB1SMENR2, APB2SMENR and
APB3SMENR shall read 1 (reserved bits: P2, decisions.md D-RCC-8).
Cite: [RM0456 r7 §11.8.37-§11.8.44 pp.569-585 "0xFFFF FFFF"]  SVD: 0xFFFFFFFF  Src: A-021, B-023 resolved (B tagged
stub; CONFLICT-RCC-02).

## RCC-025-ccipr-srdamr-reset CCIPR and SRDAMR reset values
Status: in (v1)
On reset, SRDAMR, CCIPR1, CCIPR2 and CCIPR3 shall read 0 (USART1SEL = 00: PCLK2; SYSTICKSEL = 00: HCLK/8).
Cite: [RM0456 r7 §11.8.45 p.587, §11.8.46 p.589, §11.8.47 p.592, §11.8.48 p.595]  SVD: 0  Src: A-022, B-024 agreed.

## RCC-026-csr-power-on CSR power-on value
Status: in (v1)
At power-on, CSR shall read 0x0C00_4400 (BORRSTF, PINRSTF, MSISSRANGE = 4, MSIKSRANGE = 4). After a system reset
MSISSRANGE and MSIKSRANGE shall read 4 again and the reset flags shall keep their values.
Cite: [RM0456 r7 §11.8.50 p.600 (reset value; "except reset flags by power reset only"), p.601 ("After a NRST pin or a
power-on reset ... the range is always 4 MHz")]  SVD: 0x0C004400  Src: A-024, B-025, B-051 agreed.

## RCC-027-bdcr-privcfgr-power-on BDCR and PRIVCFGR power-on values
Status: in (v1)
At power-on, BDCR and PRIVCFGR shall read 0. While the PWR backup-domain write protection is active (PWR_DBPR.DBP = 0;
always in v1, PWR is not modeled), bus writes to BDCR shall be ignored.
Cite: [RM0456 r7 §11.8.49 p.597 ("0x0000 0000 (for STM32U575/585)"; note: "After reset, these bits are then
write-protected, and DBP must be set ... before these can be modified"); §11.8.52 p.603]  SVD: 0  Src: A-023 (stub,
storage part promoted), B-026; write protection new (from A-023's stub note). Behavior with DBP = 1: RCC-086-bdcr-controls (stub).

## Enable registers (bench `plat_init`)

## RCC-030-enable-bits-storage Peripheral enable bits stored
Status: in (v1)
AHB1ENR.GPDMA1EN (bit 0), AHB2ENR1.GPIOAEN (bit 0), APB1ENR1.TIM2EN, TIM3EN, TIM4EN (bits 0..2) and APB2ENR.USART1EN
(bit 14) shall be read/write; a read-modify-write that sets one of them shall leave every other bit unchanged.
Cite: [RM0456 r7 §11.8.29 p.555, §11.8.30 p.559, §11.8.33 p.564, §11.8.35 p.567]  SVD: same positions
Src: A-026, B-060..B-063 agreed.

## RCC-031-bench-plat-init Bench plat_init sequence
Status: in (v1)
`derived:` from reset, the bench `plat_init` sequence (AHB1ENR |= 1; AHB2ENR1 |= 1; APB1ENR1 |= 7; APB2ENR |= 1<<14)
shall leave AHB1ENR = 0xD000_0101, AHB2ENR1 = 0xC000_0001, APB1ENR1 = 0x0000_0007 and APB2ENR = 0x0000_4000.
Premise: RCC-020-ahb1enr-reset, RCC-021-ahb2enr1-reset, RCC-023-other-enr-reset, RCC-030-enable-bits-storage.  Cite: [bench/firmware/targets/u585/plat.c]  Src: A-028, B-060 agreed.

## Clock tree after reset

## RCC-040-sysclk-reset sysclk at reset
Status: in (v1)
From power-on (t = 0) and after every system reset, the `sysclk` line shall be MSIS at 4 MHz: SW = SWS = 00,
MSISRDY = 1, and with MSIRGSEL = 0 the MSIS range comes from CSR.MSISSRANGE = 4.
Cite: [RM0456 r7 §11.4 p.485 ("MSIS is used as system clock source after startup from reset, configured at 4 MHz");
§11.4.9 p.498; §11.8.2 bit 23 p.517; §11.8.50 bits 15:12 p.601; Table 113 p.490 (range 4 = 4 MHz)]
SVD: CFGR1.SW/SWS, CR.MSISRDY, CSR.MSISSRANGE  Src: A-034, B-030, B-031 agreed.

## RCC-041-hclk-divider hclk from HPRE
Status: in (v1)
The `hclk` line shall be `sysclk` divided by the HPRE factor; at reset HPRE = 0 (not divided), so `hclk` = 4 MHz.
`hclk` is the clock of the AHB bus, the core (processor clock), memories and DMA.
Cite: [RM0456 r7 §11.8.7 bits 3:0 p.524 (0xxx: not divided); Figure 38 p.487 ("To AHB bus, core, memory and DMA")]
SVD: CFGR2.HPRE  Src: A-035, B-035 (reset part), B-041 agreed. Other HPRE codes: RCC-060-hpre-decode (stub).

## RCC-042-pclk-dividers pclk lines from PPRE
Status: in (v1)
The `pclk1`, `pclk2` and `pclk3` lines shall be `hclk` divided by PPRE1, PPRE2 and PPRE3; at reset all three are
"not divided", so each is 4 MHz.
Cite: [RM0456 r7 §11.8.7 bits 6:4, 10:8 pp.523-524; §11.8.8 bits 6:4 p.525]  SVD: CFGR2.PPRE1/PPRE2, CFGR3.PPRE3
Src: A-036..A-038, B-036..B-038 (reset parts) agreed. Other codes: RCC-061-ppre-decode (stub).

## RCC-043-timer-clock-x1 Timer clock with prescaler 1
Status: in (v1)
While the APB1 (APB2) prescaler is 1, the APB1 (APB2) timer clock shall equal `pclk1` (`pclk2`); at reset it is 4 MHz.
Cite: [RM0456 r7 §11.4.15 p.500 ("If the APB prescaler equals 1, the timer clock frequencies are set to the APB
domain frequency")]  SVD: CFGR2.PPRE1/PPRE2  Src: A-033, B-039 (x1 part) agreed. x2: RCC-062-timer-clock-x2 (stub).

## RCC-044-systick-ref-clock SysTick reference clock
Status: in (v1)
While CCIPR1.SYSTICKSEL = 00, the `systick_ref_ck` line shall be `hclk` / 8 (500 kHz at reset).
Cite: [RM0456 r7 §11.8.46 bits 23:22 p.590 ("00: HCLK/8 selected"); §11.4 p.486 ("The RCC feeds the Cortex system
timer (SysTick) external clock with the AHB clock (HCLK) divided by eight")]  SVD: CCIPR1.SYSTICKSEL
Src: B-040 one-sided (reset part; the machine wires it to the core's `reference_clock`). LSI/LSE: RCC-072-systicksel-decode (stub).

## RCC-045-usart1-kernel-clock USART1 kernel clock
Status: in (v1)
While CCIPR1.USART1SEL = 00 and the line is enabled (RCC-053-usart1-kernel-gate), the `usart1_ker_ck` line shall be `pclk2` (4 MHz with
the reset prescalers). At reset USART1EN = 0, so the line itself is off (RCC-053-usart1-kernel-gate).
Cite: [RM0456 r7 §11.8.46 bits 1:0 p.592 ("00: PCLK2 selected"); §11.4 p.486 (U(S)ARTx receive an independent kernel
clock selected in RCC_CCIPRx)]  SVD: CCIPR1.USART1SEL  Src: A-032, B-042 (reset part) agreed. Other selections:
RCC-071-usartsel-decode (stub).

## Peripheral clock gating

## RCC-050-bus-clock-gating Bus clock gating
Status: in (v1)
While its enable bit is 0, the RCC shall hold each of these clock lines off: `gpdma1_hclk` (AHB1ENR.GPDMA1EN, from
`hclk`), `gpioa_hclk` (AHB2ENR1.GPIOAEN, from `hclk`), `tim2_pclk`/`tim2_ker_ck`, `tim3_pclk`/`tim3_ker_ck`,
`tim4_pclk`/`tim4_ker_ck` (APB1ENR1.TIM2EN..TIM4EN; bus clock from `pclk1`, timer clock from the APB1 timer clock),
`usart1_pclk` (APB2ENR.USART1EN, from `pclk2`). While the bit is 1 (after the latency of RCC-051-clock-enable-latency) the line shall run at
its source frequency. After reset all these lines are off.
Cite: [RM0456 r7 §11.4.24 p.503 ("Each peripheral clock can be enabled by the corresponding EN bit"); §11.4 p.486
("All the peripheral clocks are derived from their bus clock ... except [the kernel-clock peripherals]"); §11.4.15
p.500; §11.8.29/30/33/35]  SVD: GPDMA1EN, GPIOAEN, TIM2EN..TIM4EN, USART1EN  Src: A-029, A-033, B-044..B-047 agreed.

## RCC-051-clock-enable-latency Clock turn-on latency
Status: in (v1)
When software sets one of the enable bits of RCC-050-bus-clock-gating at `t_w`, the gated line shall turn on at the start of the second
cycle of that peripheral's bus clock (`hclk` for AHB, `pclk1`/`pclk2` for APB) after the cycle running at `t_w`; a
frequency change in between rescales the remaining cycles. For a write on the cycle grid at reset clocks that is
`t_w` + 500 ns. Before that instant the line stays off.
Cite: [RM0456 r7 §11.4.24 p.503 ("After the enable bit is set, there the clock is active after 2 cycles of the
peripheral bus clock"); specs/architecture/builder-and-ports.md "Clocks" item 5 (latencies are the producer's own
timers) and the orchestrator's architecture guidance of 2026-10-20 (the clock line turns on 2 bus cycles after the
write)]  Src: A-030, B-048 resolved (CONFLICT-RCC-09: A bounded, B exact); aligned to the cycle grid 2026-10-22
(A-clock-own-output).

## RCC-052-clock-disable-latency Clock turn-off latency
Status: in (v1)
When software clears one of the enable bits of RCC-050-bus-clock-gating at `t_w`, the gated line shall turn off at the start of the next `hclk`
cycle after the one running at `t_w` (`t_w` + 1 hc for a write on the grid).
Cite: [RM0456 r7 §11.4.24 p.503 (no disable latency given); timing convention item 1]  Src: A-031, B-048/rcc_044
agreed; aligned to the cycle grid 2026-10-22 (A-clock-own-output).

## RCC-053-usart1-kernel-gate USART1EN gates kernel clock
Status: in (v1); Conflicts: CONFLICT-RCC-08; Notes: decided
While APB2ENR.USART1EN = 0, the `usart1_ker_ck` line shall be off; USART1EN gates the kernel clock as it gates
`usart1_pclk`. Turn-on and turn-off instants as RCC-051-clock-enable-latency, RCC-052-clock-disable-latency. UNCLEAR in the RM (it is silent on whether EN gates an
independent kernel clock); this reading is the orchestrator decision, a hardware capture may override it.
Cite: [RM0456 r7 §11.4.24 p.503 ("peripheral clock"), p.503 Stop-mode text ("this clock is distributed to all enabled
peripherals"); §11.4 p.486]  Src: A-032 (OPEN-RCC-4), B-047 (OPEN-4): both leave it open, both recommend "gated".

## RCC-054-board-clock-wiring Board bus-clock wiring
Status: in (v1)
The SoC shall place GPDMA1, FLASH, GPIOA, TIM2, TIM3, TIM4 and USART1, at every window it maps each at, behind the
RCC's gate of the peripheral's enable bit (`rcc.gpdma1_bus()`, `rcc.flash_bus()`, `rcc.gpioa_bus()`,
`rcc.tim2_bus()`, `rcc.tim3_bus()`, `rcc.tim4_bus()` and `rcc.usart1_bus()`, the lines `gpdma1_hclk`, `flash_hclk`,
`gpioa_hclk`, `tim2_pclk`, `tim3_pclk`, `tim4_pclk` and `usart1_pclk`), so that while that line is off every bus
access to the peripheral gets the gate's answer of RCC-119-gated-access-answer.
Cite: [RM0456 r7 §11.4.24 p.503 ("When the peripheral clock is not active, read or write accesses to the peripheral
registers are not supported"); specs/architecture/memory-access.md (the RCC clock gate is memory access middleware in
front of the peripheral)]  Src: A OPEN-RCC-5, B OPEN-3 resolved by decided architecture (CONFLICT-RCC-10); revised in
[decisions](decisions.md#the-gate-in-place-of-the-bus-clock-inputs-2026-11-20). Test level: machine (L4 board
wiring), not the single-model `Harness`.

## RCC-119-gated-access-answer Access while a bus clock is off
Status: in (v1); Conflicts: none; Notes: HW-CHECK
While a gated bus-clock line of RCC-050-bus-clock-gating or RCC-111-extra-clock-gating is off, including the two
cycles of RCC-051-clock-enable-latency, the RCC's gate in front of that line's peripheral shall answer every bus access
to the peripheral's registers itself, without passing it on: a read returns 0 and a write is ignored, without a bus
error, without a trace warning, and without waiting for the line to turn on.
Cite: [RM0456 r7 §11.4.24 p.503 ("When the peripheral clock is not active, read or write accesses to the peripheral
registers are not supported"; no answer stated), the same note under §11.8.29 p.553, §11.8.30 p.556, §11.8.31 p.560,
§11.8.32 p.561, §11.8.33 p.562, §11.8.34 p.564, §11.8.35 p.566]; answer decided in
[decisions](decisions.md#the-answer-of-an-access-while-a-bus-clock-is-off-2026-11-18). Deviation, HW-CHECK
(hw-capture-queue 38): no vendor document states the answer, and firmware that follows §11.4.24 never makes such an
access.

## Stub behavior
All requirements of this section are `v1: stub`: register storage per RCC-009-plain-storage; the behavior below is not
modeled.


## RCC-060-hpre-decode HPRE decoding
Status: stub (v1)
When CFGR2.HPRE is written, `hclk` shall become `sysclk` / 1 (0xxx), 2 (1000), 4 (1001), 8 (1010), 16 (1011), 64 (1100),
128 (1101), 256 (1110) or 512 (1111), from `t_w` + 1 hc (old `hclk`).
Cite: [RM0456 r7 §11.8.7 bits 3:0 p.524; timing convention item 1]  Src: A-040, B-035 resolved (CONFLICT-RCC-01).

## RCC-061-ppre-decode PPRE decoding
Status: stub (v1)
When CFGR2.PPRE1/PPRE2 or CFGR3.PPRE3 is written, `pclk1`/`pclk2`/`pclk3` shall become `hclk` / 1 (0xx), 2 (100),
4 (101), 8 (110) or 16 (111), from `t_w` + 1 hc.
Cite: [RM0456 r7 §11.8.7 pp.523-524, §11.8.8 p.525]  Src: A-041, B-036..B-038 resolved (CONFLICT-RCC-01).

## RCC-062-timer-clock-x2 Timer clock doubling
Status: stub (v1)
While the APB1 (APB2) prescaler is not 1, the APB1 (APB2) timer clock and the TIM2..TIM4 timer clocks shall be twice
`pclk1` (`pclk2`).
Cite: [RM0456 r7 §11.4.15 p.500]  Src: A-042, B-039 (x2 part) resolved (CONFLICT-RCC-01).

## RCC-063-msi-range MSI range selection
Status: in (v1); Notes: promoted
While MSIRGSEL = 1, MSIS (MSIK) shall run at the ICSCR1.MSISRANGE (MSIKRANGE) range; while MSIRGSEL = 0 at the
CSR.MSISSRANGE (MSIKSRANGE) range. Ranges 0..15: 48, 24, 16, 12, 4, 2, 4/3 (OPEN-RCC-S1), 1, 3.072, 1.536, 1.024,
0.768 MHz, 400, 200, 400/3 (OPEN-RCC-S1), 100 kHz. A range written while MSIS is on takes effect at the start of the next `hclk` cycle after the one running at `t_w` (`t_w` + 1 hc for a write on the grid).
`derived:` (OPEN-RCC-S1) ranges 6 and 14 are the exact fractions 4/3 MHz and 400/3 kHz: Table 113 gives "around"
1.33 MHz and 133 kHz, the MSIRC1 (4 MHz) and MSIRC3 (400 kHz) oscillators divided by 3 (extraction-b OPEN-2); `Freq`
is an exact fraction.
Cite: [RM0456 r7 §11.4.3 Table 113 p.490; §11.8.2 pp.516-517; §11.8.50 p.601]  Src: A-043, B-031, B-033 resolved
(CONFLICT-RCC-01); aligned to the cycle grid 2026-10-22 (A-clock-own-output).

## RCC-064-hsi16-oscillator HSI16 oscillator
Status: stub (v1)
When CR.HSION is set, HSIRDY shall set after the HSI16 start-up time and an HSI16 16 MHz line shall run; when HSION is
cleared, HSIRDY shall clear six HSI16 cycles later.
Cite: [RM0456 r7 §11.4.2 p.489; §11.8.1 bits 8, 10 p.514; DS13086 r10 HSI16 tsu p.220]  Src: A-044, B-080 agreed.
Timing: start-up OPEN-T-RCC-1.

## RCC-065-msi-ready MSIS and MSIK ready flags
Status: stub (v1)
When MSISON (MSIKON) is set, MSISRDY (MSIKRDY) shall set once the oscillator is stable; when cleared, the ready flag
shall clear six cycles of that oscillator later. MSISON shall stay 1 while MSIS is the system clock.
Cite: [RM0456 r7 §11.8.1 bits 5:0 p.515; §11.4.3 p.491]  Src: A-045, B-082 agreed.

## RCC-066-hse-oscillator HSE oscillator
Status: stub (v1)
When HSEON is set, HSERDY shall set once the board HSE source is stable; when HSEON is cleared, HSERDY shall clear six
HSE cycles later. HSEBYP and HSEEXT shall be writable only while HSEON = 0.
Cite: [RM0456 r7 §11.4.1 p.488; §11.8.1 bits 20:16 p.513]  Src: A-046, B-081 agreed.

## RCC-067-pll-lock PLL lock
Status: stub (v1)
When PLLxON (x = 1..3) is set, PLLxRDY shall set once the PLL is locked; PLLxSRC, PLLxM, PLLxN, PLLxRGE, P, Q, R
shall not change while the PLL is on.
Cite: [RM0456 r7 §11.4.6 pp.493-495 (note p.494); §11.8.9 bits 11:8 p.526 (PLL1M "can be written only when the
PLL1 is disabled"); §11.8.1 bits 29:24 pp.512-513; DS13086 r10 tLOCK p.227]  Src: A-047, B-083
agreed. Timing: OPEN-T-RCC-1.

## RCC-068-pll-vco-frequency PLL VCO frequency
Status: stub (v1)
The PLLx VCO shall run at Fref × (N + FRACN / 2^13) with Fref = Fin / (PLLxM + 1), N = DIVR.PLLxN + 1 and FRACN
counted only while PLLxFRACEN = 1; outputs P, Q, R shall be Fvco / (divider field + 1).
Cite: [RM0456 r7 §11.4.6 pp.493-495; §11.8.9 pp.525-527; §11.8.12 pp.530-531]  Src: B-084 one-sided (A deferred the
formula to promotion).

## RCC-069-sysclk-switch System clock switch
Status: stub (v1)
When CFGR1.SW is written, the RCC shall switch `sysclk` to the selected source (00 MSIS, 01 HSI16, 10 HSE, 11 PLL1 R)
once it is ready and then set SWS to the same value.
Cite: [RM0456 r7 §11.4.9 pp.497-498; §11.8.6 pp.520-522]  Src: A-048, B-085 agreed. Timing: OPEN-T-RCC-2.

## RCC-070-clear-in-use-oscillator Clearing oscillator in use
Status: stub (v1)
While HSI16, HSE or PLL1 is the system clock (directly or through PLL1), clearing HSION, HSEON or PLL1ON shall have no
effect.
Cite: [RM0456 r7 §11.4.9 p.498; §11.8.1 bits 8, 16, 24 pp.513-514]  Src: B-086, A-046/A-047/A-048 parts agreed.

## RCC-071-usartsel-decode USARTxSEL decoding
Status: stub (v1)
CCIPR1.USART1SEL = 01, 10, 11 shall select SYSCLK, HSI16, LSE as the USART1 kernel clock; USART2SEL, USART3SEL,
UART4SEL and UART5SEL shall select PCLK1, SYSCLK, HSI16, LSE for those instances.
Cite: [RM0456 r7 §11.8.46 pp.591-592]  Src: A-049, B-042 (01..11 part) resolved (CONFLICT-RCC-01).

## RCC-072-systicksel-decode SYSTICKSEL decoding
Status: stub (v1)
CCIPR1.SYSTICKSEL = 01 (LSI) and 10 (LSE) shall select that clock as `systick_ref_ck`.
Cite: [RM0456 r7 §11.8.46 bits 23:22 p.590]  Src: B-040 (B excluded the LSI/LSE options; kept as stub, new).

## RCC-073-rmvf-clear-flags RMVF clears reset flags
Status: stub (v1)
When software writes CSR.RMVF = 1, the RCC shall clear LPWRRSTF, WWDGRSTF, IWDGRSTF, SFTRSTF, BORRSTF, PINRSTF and
OBLRSTF.
Cite: [RM0456 r7 §11.8.50 bit 23 p.601]  Src: A-050, B-070 resolved (CONFLICT-RCC-05). RMVF read-back:
OPEN-RCC-S2.

## RCC-074-reset-source-flags Reset source flags
Status: stub (v1)
When a reset occurs, the RCC shall set the flag of its source (NRST pin: PINRSTF, IWDG: IWDGRSTF, WWDG: WWDGRSTF,
brown-out: BORRSTF, option-byte load: OBLRSTF, illegal low-power entry: LPWRRSTF); flags survive system resets.
Cite: [RM0456 r7 §11.3.1-§11.3.2 pp.483-485; §11.8.50 pp.600-601]  Src: B-071, A OPEN-RCC-3 agreed. Ports: reset
source inputs (decisions.md). Internal sources also setting PINRSTF: OPEN-RCC-S3.

## RCC-075-sysresetreq-flag SYSRESETREQ sets SFTRSTF
Status: stub (v1)
When a reset is caused by SYSRESETREQ, the RCC shall set SFTRSTF.
Cite: [RM0456 r7 §11.3.2 p.484; §11.8.50 bit 28 p.600]  Src: B-072 one-sided.

## RCC-076-ready-interrupts Ready flag interrupts
Status: stub (v1)
When a ready flag (LSIRDYF, LSERDYF, MSISRDYF, MSIKRDYF, HSIRDYF, HSERDYF, HSI48RDYF, SHSIRDYF, PLLxRDYF) is
set in CIFR and enabled in CIER (CSSF goes to the NMI instead: RCC-083-css-failure), the RCC shall assert its interrupt output (NVIC line 9; line 10 RCC_S is the secure
alias); writing 1 to the CICR bit shall clear the flag.
Cite: [RM0456 r7 §11.7 Table 118 pp.510-511; §11.8.18-§11.8.20 pp.536-540; §22.3 Table 186 p.913]  Src: A-002, A-051,
B-003, B-091 resolved (CONFLICT-RCC-07). Timing: convention item 2.

## RCC-077-rstr-assert RSTR bit asserts reset output
Status: in (v1); Notes: promoted
When software sets an RSTR bit of the table below at `t_w`, the RCC shall assert the reset output of that peripheral
at the start of the next `hclk` cycle after the one running at `t_w` (`t_w` + 1 hc for a write on the grid), and hold
it asserted while the bit is 1. The bit stays 1 until software clears it (no automatic clear). The other outputs do not
change.

| Output | Register.bit | Peripheral |
|---|---|---|
| `gpioa_rst` | AHB2RSTR1.GPIOARST bit 0 | GPIOA |
| `gpdma1_rst` | AHB1RSTR.GPDMA1RST bit 0 | GPDMA1 |
| `tim2_rst`, `tim3_rst`, `tim4_rst` | APB1RSTR1.TIM2RST..TIM4RST bits 0..2 | TIM2..TIM4 |
| `usart1_rst` | APB2RSTR.USART1RST bit 14 | USART1 |

The reset output acts whether the peripheral's enable bit (ENR) is 0 or 1; RM0456 is silent on this, the rule is the
human decision of 2026-10-31.
These are all blocks the U585 board instantiates besides the RCC (crates/sim-board-stm32u585/src/lib.rs); every other
RSTR bit stays plain storage (RCC-009-plain-storage) without an output.
Cite: [RM0456 r7 §11.8.21 p.541, §11.8.22 p.545, §11.8.25 p.548, §11.8.27 p.551 ("set and cleared by software",
"1: Reset the ...")]  SVD: RCC.AHB1RSTR.GPDMA1RST, AHB2RSTR1.GPIOARST, APB1RSTR1.TIM2RST/TIM3RST/TIM4RST,
APB2RSTR.USART1RST  Timing: timing convention item 1b in the `hclk` domain, the same grid rule as RCC-052-clock-disable-latency; the RM gives
no instant (OPEN-T-RCC-3).
Why `in` now (was stub, CONFLICT-RCC-06): the stub existed because the bench never writes RSTR. The acceptance boot
(HAL `__HAL_RCC_xxx_FORCE/RELEASE_RESET`, archive/reviews/2026-10-21-rcc-boot-scope.md at 922dd838) and the framework decision that
the chip's reset controller generates each peripheral reset (external-interfaces.md §7, builder-and-ports.md "Power
and reset") need real outputs. Decision: human 2026-10-31 "(a)".
Src: A-052, B-049, B-050 (CONFLICT-RCC-06), promoted.

## RCC-087-rstr-release RSTR bit releases reset output
Status: in (v1)
When software clears an RSTR bit of RCC-077-rstr-assert at `t_x` while the system reset input is released, the RCC shall release
the reset output of that peripheral at the start of the next `hclk` cycle after the one running at `t_x` (`t_x` + 1 hc
for a write on the grid).
Cite: [RM0456 r7 §11.8.27 p.551 ("set and cleared by software")]  SVD: as RCC-077-rstr-assert  Timing: as RCC-077-rstr-assert (OPEN-T-RCC-3).

## RCC-088-system-reset-or System reset forces outputs
Status: in (v1)
While the system reset input is asserted, the RCC shall hold every output of RCC-077-rstr-assert asserted: each output is the system
reset OR its RSTR bit. The assertion and the release happen at the input's delivery, 1 ps after the line changes
(Ports; no further delay, convention item 2: wire); the RSTR bits are 0 after the system reset (RCC-010-system-reset, RCC-019-rstr-reset), so
every output is released with the input.
Cite: [RM0456 r7 §11.3.2 p.484 (system reset resets all registers); §11.8.21 p.541 (peripheral reset bits)]
SVD: as RCC-077-rstr-assert  Timing: convention item 2.

## RCC-089-reset-wiring Board reset wiring
Status: in (v1); Notes: machine
The U585 board shall wire each output of RCC-077-rstr-assert to the `reset` input of its peripheral (`rcc.gpioa_rst` ->
`gpioa.reset` etc.) and shall no longer wire the system reset controller's line to those inputs; the RCC itself and the
core stay on the system reset line.
Cite: specs/architecture/builder-and-ports.md "Power and reset"; specs/architecture/external-interfaces.md §7;
crates/sim-periph-stm32/spec/rcc/decisions.md ports table (human 2026-10-21, item A-rcc-periph-reset).
Test: crates/sim-board-stm32u585/tests/rcc_089_periph_reset_wiring.rs (`rcc_089_*`, probe on the real board via
`Board::with_probe`; human 2026-10-31 "exact probe test on the real board wiring").

## RCC-078-msi-trim MSI trim calibration
Status: stub (v1)
When ICSCR2.MSITRIMx is written, ICSCR1.MSICALx shall become MSITRIMx plus the factory calibration of that MSI RC.
Cite: [RM0456 r7 §11.8.2 bits 19:0 p.518]  Src: A-053 one-sided.

## RCC-079-privcfgr-access PRIVCFGR access gating
Status: stub (v1)
While PRIVCFGR.NSPRIV (SPRIV) = 1, unprivileged accesses to the non-secure (secure) RCC registers shall read 0 and
ignore writes.
Cite: [RM0456 r7 §11.5.2 pp.508-509; §11.8.52 p.603]  Src: A-055, B-092 agreed.

## RCC-080-seccfgr-tzen1 SECCFGR with TZEN 1
Status: stub (v1)
While TZEN = 1, each SECCFGR bit shall make its RCC bits secure: non-secure reads of them return 0 and non-secure
writes are ignored; a non-secure write to SECCFGR is ignored and raises an illegal-access event.
Cite: [RM0456 r7 §11.5.1 p.506, Table 117 pp.506-508; §11.8.51 p.602]  Src: B-093 one-sided.

## RCC-081-bus-disable-bits Bus disable bits
Status: stub (v1)
CFGR2.AHB1DIS, AHB2DIS1, AHB2DIS2, APB1DIS, APB2DIS and CFGR3.AHB3DIS, APB3DIS = 1 shall switch off the peripheral
clocks of that bus, except the units the RM exempts.
Cite: [RM0456 r7 §11.8.7 bits 20:16 pp.522-523; §11.8.8 bits 17:16 p.525]  Src: B-052 one-sided.

## RCC-082-mco-output MCO output
Status: stub (v1)
CFGR1.MCOSEL and MCOPRE shall select and divide the clock on the MCO output.
Cite: [RM0456 r7 §11.8.6 bits 30:24 pp.520-521; §11.4.22 p.501]  Src: B-087 one-sided.

## RCC-083-css-failure Clock security system
Status: stub (v1)
With CR.CSSON = 1, an HSE failure shall switch HSE off, set CSSF, raise the NMI and, if HSE (directly or through PLL1)
drove `sysclk`, switch `sysclk` to the STOPWUCK oscillator and disable PLL1.
Cite: [RM0456 r7 §11.4.11 pp.498-499; §11.8.1 bit 19 p.513]  Src: B-088 one-sided.

## RCC-084-msi-pll-mode MSI PLL mode
Status: stub (v1)
CR.MSIPLLEN, MSIPLLSEL and MSIPLLFAST shall control the MSI PLL mode (LSE needed; hardware clears MSIPLLEN when LSE
stops).
Cite: [RM0456 r7 §11.4.3 p.491; §11.8.1 bits 3, 6, 7 pp.514-515]  Src: B-089 one-sided.

## RCC-085-hsi48-shsi-stub HSI48 and SHSI start
Status: stub (v1)
CR.HSI48ON and SHSION shall start HSI48 and SHSI and set HSI48RDY and SHSIRDY when stable.
Cite: [RM0456 r7 §11.8.1 bits 15:12 pp.513-514]  Src: B-090 one-sided.

## RCC-086-bdcr-controls BDCR controls with DBP
Status: stub (v1)
While PWR DBP = 1, BDCR shall be writable and control LSE, LSI, the RTC clock, LSCO and BDRST.
Cite: [RM0456 r7 §11.8.49 pp.597-599]  Src: A-023 (behavior part) one-sided.

## Errata
See [errata.md](errata.md) (ES0499 r12): 0 reflected, every RCC-related erratum excluded with a reason.

## HAL and bench flag sequences
Every step of these flows is checked and covered by a requirement.

| Flow | Steps | Requirements |
|---|---|---|
| bench `plat_init` | AHB3ENR.PWREN and AHB1ENR.FLASHEN, PWR VOSR = VOS range 1 + BOOSTEN (poll VOSRDY, BOOSTRDY), FLASH ACR latency 4, PLL1CFGR (MSIS, M = 1, REN) and PLL1DIVR (N = 80, R = 2), CR.PLL1ON (poll PLL1RDY), CFGR1.SW = PLL1 (poll SWS): SYSCLK 160 MHz (since 2026-11-02); 4 × `*REG |= bit` (no read-back), then GPIOA MODER RMW and USART1 writes | 007, 020, 021, 023, 030, 031, 050, 051, 054, 063 |
| bench timers / USART | TIM2..4 at 160 MHz (`PLAT_TIMER_CLK_HZ`), USART1 BRR 0x100 at 160 MHz | 042, 043, 045, 050, 053, 063 |
| `__HAL_RCC_xxx_CLK_ENABLE` | `SET_BIT(ENR, bit)`; read-back as delay | 030, 051 |
| `__HAL_RCC_xxx_FORCE/RELEASE_RESET` | set, clear RSTR bit | 009, 077, 087, 088 |
| `SystemInit` / `SystemCoreClockUpdate` | CR = MSISON, CFGR1..3 = 0, CR &= ~(HSEON, CSSON, PLLxON), CIER = 0; reads MSIRGSEL, MSISSRANGE, SWS, HPRE | 004, 006, 009, 011, 012, 015, 026, 040 |
| `HAL_RCC_OscConfig` / `ClockConfig` | xxON, poll xxRDY; prescalers; SW, poll SWS | 060..069 (stub): firmware that polls HSIRDY/PLL1RDY/SWS spins until promoted |
Note: the bench sets GPIOAEN and writes GPIOA MODER several instructions later (> 2 hc), so RCC-054-board-clock-wiring does not drop it.

## Open items for promotion
Stub requirements only; none is on the human list.

- OPEN-RCC-S1 decided at the promotion of RCC-063-msi-range (2026-10-21): exact fractions (`derived:` in RCC-063-msi-range).
- OPEN-RCC-S2 RMVF read value after writing 1.
- OPEN-RCC-S3 whether internal reset sources also set PINRSTF (§11.3.2 p.484: they drive NRST low).
- OPEN-T-RCC-1 oscillator start-up and PLL lock instants (DS13086 gives typ/max only).
- OPEN-T-RCC-2 SWS update instant after a SW write.
- OPEN-T-RCC-3 RESOLVED (human 2026-10-31): the peripheral reset follows the RSTR write by +1 hc for assert and
  release (RCC-077-rstr-assert, RCC-087-rstr-release; hw-capture item 22). The RSTR bit also acts regardless of the peripheral's enable bit.

## ID mapping
Planner IDs (A, B) → reconciled IDs.

A: 001→001, 002→076, 003→002, 004→005, 005→011, 006→012, 007→013, 008→014, 009→015, 010→016, 011→015, 012→017,
013→017, 014→018, 015→019, 016→020, 017→021, 018→022, 019→023, 020→023, 021→024, 022→025, 023→027+086, 024→026+010,
025→008, 026→030, 027→003, 028→031, 029→050, 030→051, 031→052, 032→045+053, 033→043+050, 034→040, 035→041,
036..038→042, 039 withdrawn, 040→060, 041→061, 042→062, 043→063+006, 044→064, 045→065, 046→066, 047→067, 048→069,
049→071, 050→073, 051→076, 052→077, 053→078, 054→009, 055→079.
B: 001→001, 002→002, 003→076, 004→003, 005→004, 006→005, 010→011, 011→012, 012→013, 013→014, 014→017, 015→015,
016→016, 017→020, 018→021, 019→022, 020→023, 021→023, 022→019, 023→024, 024→025, 025→026, 026→017+018+027+008,
030→040, 031→040+063, 032→006, 033→063, 034→007, 035→041+060, 036..038→042+061, 039→043+062, 040→044+072, 041→041,
042→045+071, 044..047→050 (047 also 053), 048→051, 049→077, 050→077, 051→010, 052→081, 053→008, 060..063→030+031,
064→009+006, 070→073, 071→074, 072→075, 080→064, 081→066, 082→065, 083→067, 084→068, 085→069, 086→070, 087→082,
088→083, 089→084, 090→085, 091→076, 092→079, 093→080.
