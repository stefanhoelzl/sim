# PWR model tests

The test plan of the [PWR requirements](spec.md): one row per test, with the requirements it covers and its stimulus
and expectation.

Code: `crates/sim-periph-stm32/tests/pwr/` (one test binary: `main.rs`, `fixture.rs`, `regs.rs`, `reset.rs`,
`timing.rs`, `backup.rs`, `flows.rs`, `warnings.rs`, `gate.rs`; add-only), and `crates/sim-periph-stm32/tests/pwr_backup_reset.rs`
(PWR-036-backup-domain-reset and PWR-037-two-resets-instant, a binary of its own). Register stimulus on a `sim_machine::Harness` (no firmware; the
test core's accesses), a fresh model at t = 0 with `bus_clock` at 4 MHz (`hc` = 250 ns), privileged word accesses
unless stated. `dbp` is read as (instant, level) changes after power-on. Warnings are read without instants. A reset
line is taken 1 ps after it asserts (spec.md "Ports", input sampling). Expected values come from RM0456 r7, DS13086
r10 Table 76, and the SVD only.
Model surface the tests assume: the description `sim_periph_stm32::pwr::Pwr::default()` and the handles of its ports:
inputs `bus_clock` (`Polled<Clock>`, the clock of `hc`), `reset` and `backup_reset` (`Sampled<Reset>`), state
output `dbp` (`Level`) (escalation E1).
`conv` = timing convention 1b (CONFLICT-PWR-01..03): every REGS, VOS, ACTVOS, and BOOSTRDY change takes effect at
exactly t_w + 1 hc; tests assert the old value at t_w (and t_w + 1 hc - 1 ps) and the new one at t_w + 1 hc. No
bounded tests.

Failure on the unimplemented model: without the model the binary does not compile
(`unresolved import sim_periph_stm32::pwr`). The reconciler checked the tests with a temporary do-nothing stand-in
(registers read 0, `dbp` always low, the `#[bus_clock]` gate present; reverted): 35 of 36 tests fail; `pwr_003` passes
there because the stand-in has the gate (the planner saw it fail with the gate removed). Tests of plain storage and
reset values (PWR-001-register-window, PWR-004-privilege-access, PWR-006-cr3-power-on..PWR-011-svmsr-power-on,
PWR-014-cr3-storage, PWR-017-vosr-storage, PWR-018-vos-readback, PWR-020-vos-decrease-rdy, PWR-025-dbp-storage,
PWR-027-ucpdr-storage..PWR-032-past-svd-offsets) would pass on a Default Stub of the PWR window (by analysis; the stub
has other ports, so the binary cannot run against it): the stub already provides SVD storage; those requirements are
storage, so they cannot fail on it. The handshake, `dbp`, reset, and warning tests (PWR-002-register-offsets,
PWR-003-bus-clock-gate, PWR-005-state-retention, PWR-012-system-reset, PWR-013-cr3-reset-fsten,
PWR-015-regsel-set-regs, PWR-016-regsel-clear-regs, PWR-019-vos-increase-rdy,
PWR-021-actvos-follows-vos..PWR-024-boosten-clear-rdy, PWR-026-dbp-output) fail on the stub.

| Test | Requirement | Stimulus and expectation |
|---|---|---|
| `pwr_001_window` | PWR-001-register-window | `u585::PWR` 0x4602_0800/0x400, `SEC_PWR` 0x5602_0800/0x400; anchor VOSR reads 0x8000 |
| `pwr_002_register_offsets` | PWR-002-register-offsets | CR3/VOSR/SVMCR/DBPR/UCPDR/SVMSR at 0x08/0x0C/0x10/0x28/0x2C/0x3C; no warning |
| `pwr_003_bus_clock_gate` | PWR-003-bus-clock-gate | (`gate.rs`: the RCC and the PWR at their SVD windows in one harness, the PWR behind `rcc.pwr_bus()`, `bus_clock` on `pwr_hclk`) from reset (PWREN = 0): VOSR reads 0, a UCPDR write ignored; PWREN set at 4 hc: VOSR 0 at 5 hc, 0x8000 at 6 hc, UCPDR 0; UCPDR = 1, CR3 = FSTEN; PWREN cleared at 8 hc: at 9 hc UCPDR, CR3, VOSR read 0, writes of UCPDR and DBPR ignored (no bus error, `dbp` stays low); PWREN set at 10 hc: at 12 hc UCPDR 1, CR3 FSTEN, VOSR 0x8000, DBPR 0, a write takes effect; no warning |
| `pwr_004_unprivileged_access` | PWR-004-privilege-access | unprivileged write/read of DBPR, UCPDR, SVMCR, CR3, VOSR.VOS; SVMSR read |
| `pwr_005_state_kept_while_bus_clock_off` | PWR-005-state-retention | DBP = 1; VOS 4 -> 1 + BOOSTEN, REGSEL at t_w; clock off at t_w + hc/2 until 10 us: `dbp` high; clock on: VOSR, SVMSR show every change done, CR3, DBPR kept |
| `pwr_006_cr3_reset` | PWR-006-cr3-power-on | fresh CR3 = 0; anchor FSTEN stored |
| `pwr_007_vosr_reset` | PWR-007-vosr-power-on | fresh VOSR = 0x0000_8000 |
| `pwr_008_svmcr_reset` | PWR-008-svmcr-power-on | fresh SVMCR = 0; anchor PVDE |
| `pwr_009_dbpr_reset` | PWR-009-dbpr-power-on | fresh DBPR = 0, `dbp` low; anchor DBP |
| `pwr_010_ucpdr_reset` | PWR-010-ucpdr-power-on | fresh UCPDR = 0; anchor DBDIS |
| `pwr_011_svmsr_reset` | PWR-011-svmsr-power-on | fresh SVMSR = 0x0000_8000 |
| `pwr_012_system_reset_values` | PWR-012-system-reset | all configured and settled, `reset` 1 hc: VOSR 0x8000, SVMCR 0, DBPR 0, UCPDR 0, SVMSR 0x8000; `dbp` falls at the reset instant, 1 ps after `reset` asserts |
| `pwr_012_reset_drops_pending_transition` | PWR-012-system-reset | VOS 4 -> 1 + BOOSTEN + REGSEL at t_w, reset at t_w + hc/2 (changes pending): VOSR/SVMSR at reset values, still after 1 ms |
| `pwr_013_cr3_on_system_reset` | PWR-013-cr3-reset-fsten | CR3 = FSTEN \| REGSEL, reset: CR3 = FSTEN |
| `pwr_035_system_reset_keeps_backup_registers` | PWR-035-system-reset-keeps | BDCR1 = BREN \| MONEN, BDCR2 = VBE \| VBRS, `reset` 1 hc: both kept; BDSR 0, SR.SBF 0 (hardware-set only) |
| `pwr_036_backup_reset_clears_backup_registers` | PWR-036-backup-domain-reset | BDCR1 = BREN \| MONEN, `backup_reset` 1 hc: BDCR1 0, BDSR 0 |
| `pwr_036_backup_reset_keeps_the_rest` | PWR-036-backup-domain-reset | CR3, SVMCR, DBPR, UCPDR, BDCR2, PUCRA set, VOS 4 -> 1 + BOOSTEN at t_w, `backup_reset` from t_w + hc/2 for 1 hc: every value kept, the VOS and booster change completes, SVMSR range 1 with REGS, `dbp` does not fall |
| `pwr_037_both_resets_in_one_instant` | PWR-037-two-resets-instant | DBPR = DBP, BDCR1 = BREN \| MONEN; `reset` and `backup_reset` asserted at t: at t + 1 ps DBPR 0 and BDCR1 0 |
| `pwr_037_system_reset_in_the_backup_reset_instant` | PWR-037-two-resets-instant | DBPR = DBP, BDCR1 set; `backup_reset` at t: at t + 1 ps BDCR1 0, DBPR kept; `reset` at t + 1 ps: at t + 2 ps DBPR 0 |
| `pwr_037_backup_reset_in_the_system_reset_instant` | PWR-037-two-resets-instant | DBPR = DBP, BDCR1 set; `reset` at t: at t + 1 ps DBPR 0, BDCR1 kept; `backup_reset` at t + 1 ps: at t + 2 ps BDCR1 0 |
| `pwr_014_cr3_storage` | PWR-014-cr3-storage | FSTEN read back at once, no SVMSR/VOSR effect after 100 us; 0xFFFF_FFFD -> 0x4; 0xFFFF_FFF9 -> 0; REGSEL at once; 0xFFFF_FFFF -> 0x6 |
| `pwr_015_regs_ldo_to_smps` | PWR-015-regsel-set-regs | conv: REGSEL 0 -> 1: REGS 0 at t_w and t_w + 1 hc - 1 ps, 1 at t_w + 1 hc and later; rewrite keeps it |
| `pwr_015_hal_config_supply_flow` | PWR-015-regsel-set-regs, PWR-016-regsel-clear-regs | `HAL_PWREx_ConfigSupply` SMPS then LDO: each REGS poll passes at its second read (one hc after the write) |
| `pwr_016_regs_smps_to_ldo` | PWR-016-regsel-clear-regs | conv: REGSEL 1 -> 0: REGS 1 at t_w and t_w + 1 hc - 1 ps, 0 at t_w + 1 hc and later |
| `pwr_017_vosr_mask` | PWR-017-vosr-storage | 0xFFFC_FFFF -> writable bits BOOSTEN only; bits 21:19 read 0; writing 0 leaves VOSRDY = 1 |
| `pwr_018_vos_readback` | PWR-018-vos-readback | VOS 01, 10, 11, 00 each read back in the write instant |
| `pwr_019_vosrdy_after_increase` | PWR-019-vos-increase-rdy | conv: 4 -> 1 (LDO): VOSRDY 1 at t_w, t_w + 1 hc - 1 ps, t_w + 1 hc, ACTVOS = range 1 at t_w + 1 hc; 4 -> 3 on the SMPS: the same |
| `pwr_019_zephyr_boot_flow` | PWR-019-vos-increase-rdy, PWR-023-boosten-set-rdy..PWR-028-svmcr-storage | Zephyr order: UCPD_DBDIS, REGSEL = LDO, VOS = 1 + VOSRDY poll (first read), ACTVOS 1 hc later, DBP + poll (first read), IO2SV, BOOSTEN clear/poll 0, set/poll 1 (second poll); no warning |
| `pwr_020_vosrdy_same_or_lower` | PWR-020-vos-decrease-rdy | same range 4: VOSRDY 1 at +1, +5, +405 hc; after range 1: 1 -> 3, 3 -> 4, 4 -> 4: stays 1 |
| `pwr_021_actvos_follows_vos` | PWR-021-actvos-follows-vos | conv: ACTVOS 00 at t_w and t_w + 1 hc - 1 ps, 11 at t_w + 1 hc and after; decrease to 10: 11 at t_x + 1 hc - 1 ps, 10 at t_x + 1 hc |
| `pwr_022_actvosrdy_with_vosrdy` | PWR-022-actvosrdy-always-one | conv: 4 -> 1 and 1 -> 4: ACTVOSRDY 1 at t_w, t_w + 1 hc - 1 ps and t_w + 1 hc, with the new ACTVOS |
| `pwr_022_hal_voltage_scaling_flow` | PWR-022-actvosrdy-always-one, PWR-011-svmsr-power-on, PWR-019-vos-increase-rdy, PWR-021-actvos-follows-vos, PWR-023-boosten-set-rdy | `HAL_PWREx_ControlVoltageScaling(SCALE1)`: ACTVOS 00 first, VOSRDY and ACTVOSRDY polls pass at their first read (1 hc apart), ACTVOS 11; BOOSTRDY poll at its first read (`HAL_RCC_ClockConfig`) |
| `pwr_023_boostrdy_follows_boosten_set` | PWR-023-boosten-set-rdy | conv: range 1 settled, BOOSTRDY 0 without BOOSTEN; BOOSTEN at t_w: 0 at t_w and t_w + 1 hc - 1 ps, 1 at t_w + 1 hc and later |
| `pwr_024_boostrdy_clears` | PWR-024-boosten-clear-rdy | conv: BOOSTEN cleared at t_x: BOOSTRDY 1 at t_x and t_x + 1 hc - 1 ps, 0 at t_x + 1 hc and later |
| `pwr_025_dbp_storage` | PWR-025-dbp-storage | SET_BIT DBP: reads 1 in the same instant; 0xFFFF_FFFF -> 1; 0xFFFF_FFFE -> 0 |
| `pwr_026_dbp_output_follows_dbp` | PWR-026-dbp-output | `dbp` rises in the DBP write instant, no change on a rewrite or on UCPDR/VOSR writes, falls in the clearing write instant |
| `pwr_027_ucpdr_storage` | PWR-027-ucpdr-storage | DBDIS, STBY stored; 0xFFFF_FFFF -> 0x3; unchanged after 10 us |
| `pwr_028_svmcr_storage` | PWR-028-svmcr-storage | IO2SV by RMW (x3); 0xFFFF_FFFF -> 0x7F00_00F0; 0x8000_000F -> 0; PVDLS 101 |
| `pwr_029_svmsr_read_only` | PWR-029-svmsr-read-only | writes of ones and zeros leave SVMSR = 0x8000 |
| `pwr_030_monitor_bits_read_zero` | PWR-030-svmsr-ready-zero | SVMCR 0x7F00_00F0, 1 ms: SVMSR bits 27:24 and 4 read 0 |
| `pwr_031_other_registers_stub_storage` | PWR-031-other-svd-registers | CR1 0 then 0xFE7; SR stays 0; PUCRA 0xBFFF; PDCRI 0xFF; BDCR1 0x11 with DBP = 0; one `Unmodeled` per register in first-access order |
| `pwr_031_first_write_to_read_only_register_warns` | PWR-031-other-svd-registers | BDSR, WUSR (all fields read-only): the first access is a write of 0xFFFF_FFFF, which warns `Unmodeled` once each; both read 0; a later read or write adds no warning |
| `pwr_032_unmapped_offsets` | PWR-032-past-svd-offsets | 0x98, 0xA8, 0x100, 0x3FC: read 0, write ignored, one `Unmapped` per access (3 each) |
| `pwr_033_monitor_poll_warns_once_per_monitor` | PWR-033-svmsr-monitor-warning | no monitor: no warning; AVM2EN: silent until the first SVMSR read, 3 polls give 1 `Model` warning; PVDE adds one |
| `pwr_033_each_monitor_warns_with_its_message` | PWR-033-svmsr-monitor-warning | each of UVMEN, IO2VMEN, AVM1EN, AVM2EN, PVDE: one `Model` warning with its message on the first SVMSR read |
| `pwr_033_disabled_monitor_and_reset` | PWR-033-svmsr-monitor-warning | enable cleared before any read: none; a system reset re-arms the warning |
| `pwr_034_boosten_outside_range_1_2_warns` | PWR-034-boost-vos-warning | BOOSTEN set with VOS 00 / 01: one `Model` warning; rewrite silent; clear and set again: second warning |
| `pwr_034_boosten_in_range_1_2_is_silent` | PWR-034-boost-vos-warning | BOOSTEN set with VOS 10 / 11 (same write, or VOS first as Zephyr): no warning, BOOSTRDY follows |

Coverage: 37 requirements, 48 tests (the HW-CHECK fixup added PWR-033-svmsr-monitor-warning,
PWR-034-boost-vos-warning, and their 5 tests; by analysis the `pwr_033_*` / `pwr_034_*_warns` tests fail on a model
without the warnings, and without the model the binary does not compile; the silent tests are the "shall not" side;
the reset kinds decision added PWR-035-system-reset-keeps and PWR-036-backup-domain-reset with 3 tests: `pwr_035` fails
on a model whose system reset restores the stub registers, `pwr_backup_reset.rs` does not compile without the
`backup_reset` input, and `pwr_036_backup_reset_keeps_the_rest` is the "shall not" side; the decision "Two reset
lines in one instant" added 3 tests, of PWR-037-two-resets-instant since its split from PWR-036, each failing on a
model whose reset of one kind drops the other line's change: `pwr_037_system_reset_in_the_backup_reset_instant`
without the `reset` line's `survives(Backup)`, the other two without the `backup_reset` line's `survives(System)`);
every PWR-001-register-window..PWR-037-two-resets-instant has at least one test named after it; no test without a
requirement. Not tested (no requirement, kept open): OPEN-C-PWR-8, -9 (OPEN-PWR-4 is tested in pwr_022; OPEN-PWR-10
needs no requirement, CONFLICT-PWR-04). `pwr_003_bus_clock_gate` checks the PWR behind the RCC's gate in a harness
with both models, placed as the board places them (decision "PWR-003 behind the RCC's gate"); it fails without the
gate (VOSR reads 0x8000 from reset).
Not testable in model tests: the secure alias and the board's placement of the PWR behind its gate (machine:
RCC-054-board-clock-wiring).
