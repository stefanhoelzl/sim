# FLASH model tests

The test plan of the [FLASH requirements](spec.md): one row per test, with the requirement it covers and its stimulus
and expectation.

Code: `crates/sim-periph-stm32/tests/flash_acr.rs` (one test binary; add-only). Register stimulus on a
`sim_machine::Harness` of a `Flash` (no firmware; the test core's accesses), a fresh model at t = 0, privileged word
accesses unless stated. Expected values come from RM0456 r7 and the SVD only. `hc` = 250 ns (hclk at reset); only
used to space the reset.

Failure on the unimplemented model: without the model the binary does not compile
(`unresolved import sim_periph_stm32::flash`), so every test below fails; there is no runtime path in which one passes.

| Test | Requirement | Stimulus and expectation |
|---|---|---|
| `flash_001_window` | FLASH-001-register-window | `u585::FLASH` = 0x4002_2000/0x400, `u585::SEC_FLASH` = 0x5002_2000/0x400; anchor `ACR` write/read |
| `flash_002_acr_at_offset_0` | FLASH-002-acr-offset | write 0x103 at offset 0, read 0x103 at offset 0 |
| `flash_003_reset_value` | FLASH-003-acr-reset-value | fresh `ACR` reads 0; anchor: a stored 0x10F reads back |
| `flash_004_latency_values` | FLASH-004-latency-readback | LATENCY 0, 1, 2, 4, 5, 15 each read back (PRFTEN 0) |
| `flash_005_readback_same_instant` | FLASH-005-latency-same-instant | write 4 then read in the same instant (time unchanged) = 4; HAL pattern MODIFY + first read |
| `flash_006_no_latency_check` | FLASH-006-no-latency-check | all 16 values written and read back, no warning, no bus error |
| `flash_007_prften` | FLASH-007-prften-storage | PRFTEN set/clear with LATENCY 0/5/3, mutual independence (HAL_Init pattern) |
| `flash_008_lpm_sleep_pd_stored` | FLASH-008-lpm-sleeppd-storage | LPM (bit 11) and SLEEP_PD (bit 14) read back, combined with PRFTEN and LATENCY (0x4905) |
| `flash_012_pdreq_and_reserved_read_zero` | FLASH-012-pdreq-reserved-zero | write 0xFFFF_FFFF reads 0x0000_490F; write 0xFFFF_B6F0 reads 0 |
| `flash_009_reset` | FLASH-009-system-reset | 0x10F stored (precondition), `reset` asserted 1 hc then released, `ACR` reads 0 |
| `flash_010_subword` | FLASH-010-access-widths | byte write to offset 1 sets PRFTEN only; byte write to offset 0 keeps PRFTEN; byte/half reads; no warning |
| `flash_011_unmapped_offsets` | FLASH-011-unmodeled-offsets | 0x04, 0x20, 0x28, 0x3FC: read 0, write ignored, one `Unmapped` warning per access; `ACR` intact |

Not testable in model tests: the secure alias mapping (a machine matter; the window constants are checked), the absence of
timing and prefetch effects (no bus in the harness).
