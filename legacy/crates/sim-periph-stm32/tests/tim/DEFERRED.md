# Planned TIM L3 tests that are not written yet (A-u585-tim-dma, interface + tests step)

Source: crates/sim-periph-stm32/spec/tim/tests.md (the `[machine]` tags). The repo has no mechanism for tests that cannot run yet (no
expected-fail, `#[ignore]` is forbidden, .claude/agents/reconciler.md), so these are not written; this file lists each with
the reason and what it needs. Whoever adds the missing piece writes them (add-only). `[stub]` tests (13,
`tim_080` .. `tim_092`) are not listed: they are plan-only until their requirement is promoted (policy P5).

## Needs the machine with the TIM2..TIM4 and GPDMA1 wired (`[machine]`; sim-board-stm32u585 builds neither yet)
- `tim_001_bases` (TIM-001-register-windows): `r(ARR)` = 0xFFFF_FFFF at 0x4000_0000/0400/0800 + 0x2C and at the 0x5000_xxxx aliases,
  a write to TIM3 leaves TIM2 and TIM4 alone. The written `tim_001_instances` checks the storage of the one model in
  the harness (tests.md "Fixture", (x3)); `TimInstance::base()` is generated.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (tim_001_bases).
- `tim_002_irq_numbers` (TIM-002-interrupt-lines): UIE = 1 and UG on each instance set NVIC pending 45/46/47, only its own. The
  written `tim_002_irq_output` checks the `irq` output of the one model.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (tim_002_irq_numbers).
- `tim_003_dma_mapping` (TIM-003-update-dma-requests): the request of GPDMA1 `req[60]`/`[65]`/`[71]` goes high at the first UEV of TIM2/3/4
  and no other request changes (needs GPDMA1 in the machine).
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (tim_003_dma_mapping).
- `tim_070_board` (TIM-070-board-mapping): the board wiring (the RCC's gate, kernel clock, reset, `irq`, `upd_dma` with the GPDMA1
  handshake `req[60/65/71]`, its acknowledges back to `upd_dma`) with a GPDMA1 channel on REQSEL 60.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (tim_070_board).
- `tim_070_s3_timdma` (TIM-070-board-mapping): bench S3-timdma, GPIOA BSRR receives table word k at the instants GPDMA-122-s3-configurations gives,
  exactly 1000 transfers per block.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (tim_070_s3_timdma).
- `tim_071_bus_off` (TIM-071-bus-clock-off): TIM2EN = 0: reads 0, writes ignored, no warning; 2 pclk1 cycles after TIM2EN = 1 the
  registers answer. TIM2EN is an RCC bit that gates `tim2_pclk`, and the RCC's gate `rcc.tim2_bus()`
  in front of TIM2 answers while the line is off, so the test needs the board's placement with the RCC.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (tim_071_bus_off).

## Stub plan tests (not code, policy P5)
`tim_080_down_count`, `tim_081_center_aligned`, `tim_082_one_pulse`, `tim_083_slave_modes`,
`tim_084_capture_compare`, `tim_085_trgo`, `tim_086_encoder`, `tim_087_uifremap`, `tim_088_dithering`,
`tim_089_dma_burst`, `tim_090_debug_freeze`, `tim_091_stop_mode`, `tim_092_input_selection`.
