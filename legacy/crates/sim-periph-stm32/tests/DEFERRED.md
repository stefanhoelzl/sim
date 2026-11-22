# Planned L3 tests that are not written yet (A-u585-periph-S4 part 1, interface + tests step)

The repo has no convention for tests that cannot run yet (no `expected-fail` mechanism, `#[ignore]` is forbidden,
.claude/agents/reconciler.md), so these tests are not written; this file lists them with the reason and what they need.
Source: crates/sim-periph-stm32/spec/rcc/tests.md and crates/sim-periph-stm32/spec/gpio/tests.md. Whoever adds the missing piece writes them (add-only).

## Needs the pin kinds `Drive` / `Resolved` and pin nets (A-machine-1b, docs/reference/interfaces/pin.md)
Whole tests:
- gpio_006_clock_domain (GPIO-006-clock-timing): drive timing at 8 MHz / 1 MHz.
- gpio_041_push_pull (GPIO-041-push-pull-drive), gpio_042_write_to_drive_timing (GPIO-042-drive-timing), gpio_043_open_drain (GPIO-043-open-drain-drive),
  gpio_044_non_output_release (GPIO-044-no-drive-non-output), gpio_045_pulls (GPIO-045-pull-drive), gpio_045_pupdr_reserved_code (GPIO-045-pull-drive,
  CONFLICT-GPIO-09), gpio_046_idr_reads_pin (GPIO-046-idr-pin-level: the input, AF, analog and floating parts are written in tests/gpio_pins.rs; the rest stays here).
  (gpio_047_idr_latency is written: tests/gpio_pins.rs; gpio_048_idr_after_reset: tests/gpio/pins.rs.)
Parts of written tests (the test exists without them, comment in the test):
- gpio_002_offsets: the final `adv(2)`, IDR = 0x5A5A with all pins output.
- gpio_004_reserved_bits: written as gpio_004_reserved_bits_pins (tests/gpio_pins.rs); nothing left.
- gpio_015_reset_input: the drive part (`hist(5)`: one change at the reset instant to `Released`).
- gpio_022_ospeedr_no_effect, gpio_025_hslvr_no_effect: PA5's drive unchanged for every OSPEED5 code / HSLVR.
- gpio_038_odr_any_mode: the drive staying `Released`.
- gpio_039_dma_master_write: 20 drive changes in `hist(5)`, each 1 c after its write.
- gpio_040_idr_read_only: written as gpio_040_idr_read_only_pin (tests/gpio_pins.rs); nothing left.

## Needs the machine (builder, bus layer)
- rcc_054_gated_bus_access (RCC-054-board-clock-wiring, `[machine]` in the plan): the board's placement of GPIOA
  behind the RCC's gate `rcc.gpioa_bus()`. The placement of the others is checked in
  crates/sim-board-stm32u585/tests/: USART1 in `full_wiring.rs` usart1_gated_by_usart1en, TIM2..TIM4 and GPDMA1 in
  `tim_dma.rs` tim_071_bus_off and gpdma_012_bus_clock_off, FLASH in `flash_gating.rs`
  the_flash_registers_follow_flashen.
- The secure aliases of RCC-001-register-window and GPIO-001-port-windows (base + 0x1000_0000): mappings of the machine; the written tests check
  the instance base address and the registers at their offsets only.

- gpio_001_bases: the clause "ODR of the other ports stays 0" needs all nine ports in one machine (the harness
  runs one port window); the written test checks the port's own ODR and the BSRR effect at its own base.
