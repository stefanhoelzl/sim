# RCC errata check

The ES0499 errata check of the [RCC requirements](spec.md). Source: ES0499 Rev 12. The full summary Table 3 (pp.2-5, 2.1.1..2.26.4) and Table 4 (pp.5-6) were scanned. The body text
was searched for RCC registers, oscillators, clock source and reset. The simulator models silicon rev U (policy P19a,
[USART errata](../usart/errata.md)). Status letters are X/W/U.
Rule (the reconciler's errata check): each erratum is either `reflected in <REQ>` or `excluded: <reason>`.

| Erratum | X/W/U | Effect on the model |
|---|---|---|
| 2.2.1 LSE disturbed by PC13 transitions (p.7) | N/N/N | excluded: an analog frequency error that is not register-visible. LSE is stub (RCC-086-bdcr-controls). |
| 2.2.2 MSI frequency too low after Standby/Stop 3 exit (p.8) | A/A/A | excluded: low-power modes are not in v1, and the magnitude is not deterministic. |
| 2.2.3 LSE low drive mode not functional (p.8) | N/-/- | excluded: not on rev U. |
| 2.2.5 Hang-up with a wakeup just before Stop 2/3 (p.8) | A/A/- | excluded: not on rev U, and low-power modes are excluded. |
| 2.2.8 MSIK/HSI16 cannot be stopped when used as kernel clock by ADC/DAC1/MDF1/ADF1 (p.9) | A/A/A | excluded: deterministic, but ADC/DAC/MDF/ADF are not modeled and oscillator on/off is stub (RCC-064-hsi16-oscillator, RCC-065-msi-ready). Reflect it when those blocks are modeled: MDF1, ADF1 and ADC4 request their kernel clock after reset (see 2.9.2). |
| 2.2.9 Backup-domain reset with VBAT = VDD source (pp.9-10) | A/-/- | excluded: not on rev U. |
| 2.2.10 Backup-domain reset with VBAT and VDD from different sources (pp.10-11) | A/A/A | excluded: analog supply behavior. VBAT and the backup domain are not modeled (RCC-027-bdcr-privcfgr-power-on, RCC-086-bdcr-controls). |
| 2.2.12 LSI stays enabled in VBAT mode (p.12) | N/-/- | excluded: not on rev U. |
| 2.2.15 OTG_FS reset by OTGRST and DCMI_PSSIRST (pp.12-13) | A/-/- | excluded: not on rev U. |
| 2.2.16 LSE medium-low drive not available (p.13) | N/-/- | excluded: not on rev U. |
| 2.2.20 Full JTAG without NJTRST (p.14) | A/A/A | excluded: no debug probe pins are modeled. RCC behavior is unchanged (see GPIO errata). |
| 2.2.24 SRAM2/PKA SRAM/ICACHE erased on BDRST (p.15) | N/-/- | excluded: not on rev U. |
| 2.2.27 Spurious MSI PLL unlock (p.16) | P/P/P | excluded: the effect is not deterministic. MSI PLL mode is stub (RCC-084-msi-pll-mode). |
| 2.3.2 TIMICSEL not protected by LPTIM2SEC (p.17) | A/A/A | excluded: TrustZone is off in v1. Reflect it with RCC-080-seccfgr-tzen1 (TZEN = 1) at promotion: CCIPR1.TIMICSEL stays non-secure-writable unless TIM16 or TIM17 is secure. |
| 2.18.2 IWDG stopped when BDRST is set (p.30) | P/P/P | excluded: BDCR behavior (RCC-086-bdcr-controls) and the IWDG are not modeled. Reflect it with RCC-086-bdcr-controls. |
| 2.9.2 ADC clock request active after reset (pp.25-26) | A/A/A | excluded: no ADC in v1 (companion of 2.2.8). |
| 2.9.1, 2.17.1, 2.17.2, 2.20.1, 2.22.3, 2.6.16, 2.25.5, 2.19.3 (peripheral errata that mention RCC clocks/resets only in their trigger or workaround) | various | excluded: they are peripheral behavior, belonging to the specs of ADC, LPTIM, I2C, LPUART, OCTOSPI, OTG and RTC. |
| 2.2.22, 2.2.26 | -/P/-, P/P/- | excluded: not on rev U, and not RCC-specific. |

Counts: 0 reflected, 22 excluded (counting the grouped rows individually: 16 single rows + 8 + 2, minus the duplicate
2.9.2). Planner A listed 2.2.1, 2.2.2, 2.2.3, 2.2.8, 2.2.9, 2.2.10, 2.2.12, 2.2.15, 2.2.16, 2.2.24, 2.2.27, 2.3.2 and
2.9.2. Planner B listed 2.2.2, 2.2.8, 2.2.10, 2.2.20, 2.2.27 and the not-applicable set. The reconciliation added
2.18.2 and the peripheral-side group.
