# ICACHE model tests

The test plan of the [ICACHE requirements](spec.md): one row per test, with the requirements it covers and its
stimulus and expectation.

Code: `crates/sim-periph-stm32/tests/icache/` (one test binary, `main.rs` + `fixture.rs` + `regs.rs` + `status.rs`;
add-only). Register stimulus on a `sim_machine::Harness` of an `Icache` (no firmware; the test core's accesses), a
fresh model at t = 0, privileged word accesses. `hc` = 250 ns (hclk at reset). The `irq` output is read as (instant,
level) changes after power-on.
Expected values come from RM0456 r7 ch. 8 and the SVD; the immediate-invalidate instants from
[D-ICACHE-2](decisions.md#human-decision).

Failure on the unimplemented model: without the model the binary does not compile
(`unresolved import sim_periph_stm32::icache`), so every test below fails.

| Test | Requirement | Stimulus and expectation |
|---|---|---|
| `icache_001_window` | ICACHE-001-register-window | `u585::ICACHE` 0x4003_0400/0x400, `SEC_ICACHE` 0x5003_0400; anchor CR reads 0x4 |
| `icache_002_register_offsets` | ICACHE-002-register-offsets | CR/SR/IER/FCR/HMONR/MMONR/CRR0..3 each at its offset (anchors per register) |
| `icache_003_cr_reset` | ICACHE-003-cr-reset-value | fresh CR = 0x4 |
| `icache_004_ier_reset` | ICACHE-004-ier-reset-value | fresh IER = 0; anchor 0x6 stored |
| `icache_005_crr_reset` | ICACHE-005-crr-reset-value | fresh CRR0..3 = 0x200 |
| `icache_006_en_readback` | ICACHE-006-en-storage | EN set/clear read back in the same instant |
| `icache_006_zephyr_enable_flow` | ICACHE-006-en-storage, ICACHE-007-waysel-write-lock, ICACHE-011-reset-invalidate-done, ICACHE-015-fcr-clears-bsyendf | WAYSEL = 0, BUSYF = 0 loop passes, CBSYENDF, EN set |
| `icache_007_waysel_locked_while_enabled` | ICACHE-007-waysel-write-lock | WAYSEL stored at EN = 0, ignored at EN = 1 |
| `icache_008_cacheinv_reads_zero` | ICACHE-008-cacheinv-reads-zero | CACHEINV reads 0; CR rewrite with CACHEINV = 0 at EN = 1 starts nothing |
| `icache_009_monitor_bits` | ICACHE-009-monitor-bits-storage | bits 16..19 each stored |
| `icache_010_cr_reserved_bits` | ICACHE-010-cr-reserved-bits | 0xFFFF_FFF8 -> 0x000F_0000; 0xFFFF_FFFC -> 0x000F_0004; 0xFFFF_FFFD -> 0x000F_0005 |
| `icache_011_sr_after_reset` | ICACHE-011-reset-invalidate-done | first SR read at t = 0 is 0x2; still 0x2 later |
| `icache_012_cacheinv_completes_immediately` | ICACHE-012-cacheinv-instant | CACHEINV with BSYENDF cleared: SR = 0x2 in the same instant, EN 0 and 1; HAL flow |
| `icache_012_hal_invalidate_flow` | ICACHE-012-cacheinv-instant, ICACHE-015-fcr-clears-bsyendf | HAL_ICACHE_Invalidate: BUSYF check, CACHEINV by RMW, wait skipped, CBSYENDF |
| `icache_013_en_clear_invalidates` | ICACHE-013-disable-invalidate | EN 1 -> 0 with BSYENDF cleared: SR = 0x2 in the same instant; HAL_Disable flow |
| `icache_014_en_set_does_not_invalidate` | ICACHE-014-enable-no-flags | EN 0 -> 1 with BSYENDF cleared: SR stays 0 |
| `icache_015_cbsyendf_clears` | ICACHE-015-fcr-clears-bsyendf | CBSYENDF = 1 clears BSYENDF at once; 0 does not |
| `icache_016_fcr_reads_zero` | ICACHE-016-fcr-reads-zero | FCR write 0x6 reads 0; CERRF leaves SR unchanged |
| `icache_017_sr_read_only` | ICACHE-017-sr-read-only | writing ones to SR changes nothing; ERRF and bits 31:3 are 0 |
| `icache_018_ier_mask` | ICACHE-018-ier-storage | 0xFFFF_FFFF -> 0x6; bit 0 not stored |
| `icache_019_irq_follows_flag_and_enable` | ICACHE-019-bsyend-interrupt | irq edges: enable with flag set, clear, HAL `Invalidate_IT`, ERRIE alone |
| `icache_020_monitors_read_zero` | ICACHE-020-monitors-read-zero | enabled monitors, ICACHE on, time passes: HMONR = MMONR = 0; writes ignored |
| `icache_021_crr_fields` | ICACHE-021-crr-fields-storage | mask 0x97FF_8EFF for all four, distinct values |
| `icache_022_crr_locked_while_enabled` | ICACHE-022-crr-address-lock | BASEADDR/REMAPADDR ignored at EN = 1, accepted at EN = 0 |
| `icache_023_reset` | ICACHE-023-system-reset | dirty CR/IER/CRRx/irq, reset, reset values, SR = 0x2, irq low |
| `icache_024_unmapped_offsets` | ICACHE-024-unmodeled-offsets | 0x18, 0x1C, 0x30, 0x3FC: read 0, write ignored, `Unmapped` warnings |

Not pinned (decided, spec text only): EN written 0 while 0 (D-ICACHE-8), warning on the ignored WAYSEL write, other CRRx fields unlocked
(D-ICACHE-9), reset source (D-ICACHE-4). Open: sub-word accesses (OPEN-C-ICACHE-4). Not testable in model tests: transparency of fetches.
