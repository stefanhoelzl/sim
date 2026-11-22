# STM32U585 with TZEN = 0: how the Cortex-M33 Security Extension behaves

Answers the open point in crates/sim-cortex-m/spec/ref/README.md ("Cross-cutting open points", second bullet) and
crates/sim-cortex-m/spec/ref/exception-model.md §7 / "Open points". Written per `.claude/skills/distill-reference/SKILL.md`.
Sources (manifest ids): `pm0264-r8`, `rm0456-r7`, `es0499-r12`, `ddi0553-bz`, `trm100230-r1p0-08`. Citation format
as in README.md. PM0264 and RM0456 page = printed page = PDF page.

## Conclusion

- **With TZEN = 0, software sees a Cortex-M33 without the Security Extension.** The core runs in Non-secure state
  only, and every address is Non-secure. Model it as `HaveSecurityExt()` = FALSE. This is the v1 assumption already
  in README.md, and it is now backed by ST sources (evidence below). It is not "TZ core running Secure-only".
- **Confidence: medium-high.** RM0456 says in four independent places that with TZEN = 0 the processor is
  Non-secure. No ST or Arm document states the core-level details for TZEN = 0 (EXC_RETURN bits, ID_PFR1, NSACR,
  AIRCR, the 0xE002xxxx alias), so those details are inferred from the architectural "no Security Extension" rules.
  A short HW capture (list at the end) would raise this to high.
- This design was rejected: "Security Extension present, core held in Non-secure state". Zephyr's U5 build (TZEN = 0)
  starts its threads with EXC_RETURN 0xFFFFFFFD (ES = 1). Under that design every such return would raise a
  SecureFault (INVER) [DDI0553 rB.z §E2.1.420 p.2089]. See section 3.

## 1. What the sources say

### Physical configuration
- The Security Extension is a build-time configuration option of the M33, not a run-time switch
  [100230 r1p0-08 §1.3 p.10].
- STM32U5 is listed with the Security Extension "Yes". The footnote says TrustZone is enabled by the TZEN option
  bit. The SAU has 8 regions and the MPU has 8 Secure + 8 Non-secure regions [PM0264 r8 §2.2 Table 17 p.20].
- So the silicon contains the Security Extension, and TZEN decides what software sees. ST does not document how the
  core is constrained when TZEN = 0 (UNCLEAR, see section 4).

### ST statements about the processor when TZEN = 0
- TrustZone is off by default on all STM32U5 devices and is turned on by setting TZEN at RDP level 0
  [RM0456 r7 §3.5.6 p.168].
- After deactivation the NVIC handles only Non-secure interrupts, and secure registers of TrustZone-aware
  peripherals read as zero and ignore writes [RM0456 r7 §3.5.7 p.169].
- With TZEN = 0, the authentication signals spiden/spniden are redundant, because the processor and all memories
  are Non-secure [RM0456 r7 §75.2.6 p.3502].
- With TrustZone disabled only one SysTick exists (two when the Security Extension is active)
  [RM0456 r7 §22.2 p.912]. A single SysTick is the no-Security-Extension case of the M33 [PM0264 r8 §4.4 p.205].
- Boot with TZEN = 0 uses NSBOOTADD0/NSBOOTADD1 (default 0x0800_0000 / 0x0BF9_0000). The secure boot address
  SECBOOTADD0 applies only with TZEN = 1 [RM0456 r7 §4 Table 25 p.192]. The recommended TZEN = 0 setup is a
  Non-secure boot address in user flash [RM0456 r7 §3.10.2 p.187].
- The SAU+IDAU attribution, secure reset state, fully-secure SAU at reset and banked NVIC are all described only
  for "TrustZone activated" [RM0456 r7 §2.2 p.134; §2.2.1 p.135; §3.5.6 p.168].

### Arm rules for a core without the Security Extension
- Reset goes to Non-secure state, and only Non-secure state exists [100230 r1p0-08 §2.2 p.22]. All memory is
  treated as Non-secure [100230 r1p0-08 §2.4 p.25].
- `IsSecure()` is always FALSE without the Security Extension [DDI0553 rB.z §E2.1.265 p.2033].
- ID_PFR1[7:4] reads 0b0000 without the Security Extension [100230 r1p0-08 §3.1 p.31] [DDI0553 rB.z §D1.2.141 p.1705].

## 2. Consequences for the core model (TZEN = 0 → no Security Extension)

| Item | Behavior to model | Source |
|---|---|---|
| Reset security state | Non-secure. Privileged Thread mode on MSP. Initial SP and PC come from the vector table at the VTOR reset value. | [100230 r1p0-08 §2.2 p.22] |
| VTOR reset value | The M33 loads VTOR_NS from INITNSVTOR[31:7] and VTOR_S from INITSVTOR. With TZEN = 0, ST boots from NSBOOTADDx, which points to INITNSVTOR. The wiring itself is UNCLEAR (not documented). The simulator takes the boot address from its option-byte / BOOT0 configuration. | [100230 r1p0-08 §3.1 p.30] [RM0456 r7 §4 Table 25 p.192] |
| EXC_RETURN produced on entry | S = 0, ES = 0, DCRS = 1, bits [1:0] = 0. Values 0xFFFFFFB0 / B8 / BC (basic frame) and A0 / A8 / AC (extended frame). PM0264 gives the no-Security-Extension layout with bit 6 RES0, bit 5 RES1 and bits 1:0 RES0. | [PM0264 r8 §2.4.7.2 Table 26 p.42] [DDI0553 rB.z §D1.2.96 p.1628-1629] |
| EXC_RETURN accepted on return | S = 1, ES = 1 or DCRS = 0 is UNPREDICTABLE without the Security Extension. **Simulator choice (deterministic): ignore those bits** (treat as S = 0, ES = 0, DCRS = 1) and emit a trace note. Reason: Zephyr's U5 build uses 0xFFFFFFFD for new threads (section 3) and runs on this device. Confirm by HW capture. | [DDI0553 rB.z §E2.1.420 p.2089] |
| AIRCR | BFHFNMINS is RAO/WI and PRIS is RAZ/WI. BusFault, HardFault and NMI behave as the single (Non-secure) state. | [PM0264 r8 §4.3.7 Table 66 p.190] [DDI0553 rB.z §D1.2.3 p.1459] |
| AIRCR.SYSRESETREQ | Works as normal (system reset request). UNCLEAR: PM0264 Table 66 lists SYSRESETREQ as RAZ/WI in the no-Security-Extension table. This contradicts DDI0553, which defines it without any Security Extension condition. It is also how NVIC_SystemReset works. Treated as a PM0264 table error; use DDI0553. | [PM0264 r8 §4.3.7 Table 66 p.191] [DDI0553 rB.z §D1.2.3 p.1461] |
| NSACR (0xE000ED8C) | Reads 0x00000CFF without the Security Extension, so CP10/CP11 are always accessible to Non-secure code. Writes are ignored (derived: a fixed value). | [DDI0553 rB.z §D1.2.181 p.1764] |
| SCS Non-secure alias 0xE002_xxxx | Privileged access: RAZ/WI. Unprivileged access: BusFault (TZ-off rule already in system-registers.md). | [DDI0553 rB.z §B8.2 p.266] |
| SAU (0xE000EDD0-0xE000EDE4) | RAZ/WI, the same as the Non-secure view of an SE core. No SAU effect on attribution. UNCLEAR: whether SAU_TYPE reads 0 or 8 on this part with TZEN = 0. | [DDI0553 rB.z §D1.2.225 p.1823] |
| IDAU | No effect on the core: every address is Non-secure. The IDAU attribution of RM0456 Figure 4 applies only with TrustZone enabled. | [100230 r1p0-08 §2.4 p.25] [RM0456 r7 §2.2 p.134] |
| Banked registers | One copy each of MSP/PSP/MSPLIM/PSPLIM/CONTROL/PRIMASK/BASEPRI/FAULTMASK, SysTick, MPU (8 regions), SCB. | [PM0264 r8 §2.2 Table 17 p.20] [RM0456 r7 §22.2 p.912] |
| SecureFault, SFSR/SFAR | Not present (exception 7 reserved). | [PM0264 r8 §2.4 Table 22 p.31] |
| VLLDM / VLSTM | UNDEFINED, giving UsageFault UNDEFINSTR, because `IsSecure()` is FALSE. | [DDI0553 rB.z §C2.4.367 p.1174; §C2.4.368 p.1177] [PM0264 r8 §3.10.13 p.136] |
| BXNS / BLXNS | UNDEFINED without the Security Extension. | [DDI0553 rB.z §C2.4.29 p.584] |
| SG | Executes as a NOP (its effect is guarded by `HaveSecurityExt()`). | [DDI0553 rB.z §C2.4.180 p.844] |
| TT / TTT | Available. TTA / TTAT are UNDEFINED (they need Secure state). | [DDI0553 rB.z §C2.4.254 p.964] |
| GTZC | TZSC privilege configuration still works with TZEN = 0. TZIC is used only when TZEN = 1. MPCBB SECCFGR/PRIVCFGR reset to 0 (Non-secure, unprivileged). MPCWM registers are not accessible and those memories are Non-secure. | [RM0456 r7 §3.5.4 p.160] [RM0456 r7 §5.4.5 p.203; §5.4.6 p.204] |
| Secure registers in TrustZone-aware peripherals (FLASH, PWR, RCC, ...) | RAZ/WI. | [RM0456 r7 §3.5.7 p.169] [RM0456 r7 §7.5.1 p.308-309] |

## 3. Evidence from firmware (checked in this repo's pinned sources and corpus)

- Zephyr (pinned dccb095, `zephyr/arch/arm/core/cortex_m/thread.c:39-43`) starts never-run threads with EXC_RETURN
  low byte 0xFD unless CONFIG_ARM_NONSECURE_FIRMWARE is set. The corpus hello-world config has
  CONFIG_ARMV8_M_SE=y and neither TRUSTED_EXECUTION_SECURE nor _NONSECURE, so the value is 0xFFFFFFFD (S = 1,
  ES = 1).
  - On an SE core in Non-secure state, this return faults (ES = 1 from Non-secure → SecureFault INVER)
    [DDI0553 rB.z §E2.1.420 p.2089].
  - On an SE core in Secure state, it is valid.
  - Without the Security Extension, it is UNPREDICTABLE.
  - So Zephyr working on this board rules out only the "SE + Non-secure state" design. That is why the simulator
    choice above tolerates these bits.
- STM32CubeU5 (d88042d) `stm32u585xx.h:2527` selects the Secure peripheral aliases only when
  `__ARM_FEATURE_CMSE == 3`. Otherwise the Non-secure aliases are used (for example USART1 at line 3244). TZEN = 0
  firmware is built without CMSE.
- None of the 108 corpus ELFs contains SG, BXNS, BLXNS, TT*, VLLDM or VLSTM (objdump scan). The corpus inventory
  shows no access to SCS.SAU or to the 0xE002E000 alias (crates/sim-board-stm32u585/spec/ref/inventory.md).

## 4. Open points (UNCLEAR) and HW capture list

These cannot be settled from documents. One capture run on B-U585I-IOT02A / NUCLEO-U5 with TZEN = 0
(specs/architecture/testing.md, one-off captures) should record:

1. LR value on entry to an exception handler from Thread/PSP. The no-Security-Extension model expects 0xFFFFFFBC;
   Secure-only would give 0xFFFFFFFD. **This is the most decisive single observation.**
2. ID_PFR1 (0xE000ED40 + 4) bits [7:4]: 0 expected. Note the TRM gives 0b0011 [100230 r1p0-08 §3.1 p.31] and
   0b0001 [100230 r1p0-08 §3.3 p.38] for the SE case; DDI0553 says 0b0001.
3. DAUTHSTATUS (0xE000EFB8) Secure fields.
4. Reads of 0xE002ED00 (CPUID_NS alias) and 0xE002E010 (SysTick_NS): 0 expected.
5. AIRCR read: bit 13 = 1 and bit 14 = 0 expected. Also check that SYSRESETREQ resets the device.
6. NSACR read: 0x00000CFF expected. Also try writing 0.
7. SAU_CTRL / SAU_TYPE reads, and write-then-read of SAU_CTRL.
8. Execute BXNS, VLSTM and TTA: UsageFault UNDEFINSTR expected. Execute SG: no effect expected.
9. Exception return with 0xFFFFFFFD from a PSP thread context: record what the core does (stack used, state).
10. Accesses to the Secure aliases (0x0C00_0000 flash, 0x3000_0000 SRAM, 0x5000_0000 peripherals) with TZEN = 0. The
    IDAU marks them NSC [RM0456 r7 §2.2 Table 3 pp.134-135], but RM0456 does not say whether they alias, fault or
    read as zero when TrustZone is off. crates/sim-periph-stm32/spec/usart USART-001-register-windows assumes the Secure aliases exist.
11. How NSBOOTADDx reaches the core's VTOR reset value (read VTOR right after reset).

## 5. Comparison with crates/sim-cortex-m/spec/ref/README.md

- README open point "with TZEN = 0, does the core behave as `HaveSecurityExt()` = FALSE?". Answer: yes, per RM0456
  §3.5.7, §22.2 and §75.2.6, plus Table 25 (sections 1-2 above). The remaining uncertainty is core-level detail,
  listed in section 4.
- Proposed follow-ups (not done here; only this file was to be written):
  - Change the README bullet to "resolved: no Security Extension with TZEN = 0; see tzen0.md; HW capture pending".
  - Add pm0264-r8 / rm0456-r7 / es0499-r12 to the README source table. They are no longer blocked.
  - In exception-model.md §7, replace the UNCLEAR line with a pointer here, and add the simulator choice for
    S/ES/DCRS on return.
- Related erratum: ES0499 2.2.17 (the bootloader is unusable with TZEN set, STM32U585QII, rev X)
  [ES0499 r12 §2.2.17 p.13]. It does not affect TZEN = 0.
