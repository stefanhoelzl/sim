# GPIO errata check (ES0499 Rev 12)

Source: ES0499 r12. The summary Table 3 (pp.2-5) and Table 4 (pp.5-6) were scanned in full. The model follows rev U.

| Erratum | X/W/U | Effect on the model |
|---|---|---|
| 2.4.1 Extra current with GPIOs as I2C alternate functions (p.17) | A/-/- | excluded: does not apply to rev U, and the effect is electrical only. |
| 2.2.20 Full JTAG configuration without the NJTRST pin (PB4) loses the debugger (p.14) | A/A/A | excluded: no debug probe pin is modeled. PB4 register behavior is unchanged (reset AF + pull-up, GPIO-010-moder-reset, GPIO-012-pupdr-reset). |
| 2.2.1 LSE disturbed by PC13 transitions (p.7) | N/N/N | excluded: analog effect on the LSE. Pin activity on PC13 changes no GPIO register. |
| 2.3.1 LPTIM3_IN1/IN2 GPIO protected by LPTIM1SEC (pp.16-17) | A/-/- | excluded: does not apply to rev U, and TrustZone is off. |
| 2.14.1 TSC_G3_IO1/TSC_G1_IO4 removed from the datasheet; still present in silicon on PC2/PC3 (pp.27-28, documentation) | n/a | excluded for v1: AF routing is a stub (GPIO-060-alternate-output, GPIO-061-alternate-input). When it is promoted, the AF table must keep these entries. |

Counts: 0 reflected, 5 excluded. Planner A listed 2.4.1. Planner B listed 2.4.1 and 2.2.20. The reconciliation added
2.2.1, 2.3.1 and 2.14.1.
