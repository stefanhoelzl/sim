# Planned USART L3 tests that are not written yet (A-u585-periph-S4 part 2, interface + tests step)

Source: crates/sim-periph-stm32/spec/usart/tests.md (its section "Deferred" and the `[machine]` tags). The repo has no mechanism for tests
that cannot run yet (no expected-fail, `#[ignore]` is forbidden, .claude/agents/reconciler.md), so these are not written;
this file lists each with the reason and what it needs. Whoever adds the missing piece writes them (add-only).
`[stub]` tests (26, USART-092-rts-flow-control..USART-115-ne-fe-modes and `usart_086_stub_sources`) are not listed: they are plan-only until their
requirement is promoted (policy P5). This file is separate from `tests/DEFERRED.md` (RCC, GPIO) because that one
is a protected file (add-only per file) on this branch.

## Needs the machine with the USART wired (`[machine]`; sim-board-stm32u585 builds no USART yet)
- `usart_001_bases_machine` (USART-001-register-windows): the other instances' BRR reading 0 in one machine and the secure alias
  base + 0x1000_0000; the USART2..UART5 parts also wait for MACHINE-INST (the RCC model adds their clock and reset
  lines). The written `usart_001_bases` checks `UsartInstance::base()` and the BRR storage per instance.
- `usart_002_irq_numbers` (USART-002-interrupt-lines): NVIC lines 61..65. The written `usart_002_irq_output` checks the `irq`
  output per instance.
- `usart_003_dma_mapping` (USART-003-dma-request-inputs): GPDMA1 request inputs 24..33. The `dma_tx`/`dma_rx` requesters themselves are
  tested in dma.rs.

## Needs the v2 pin view (uart.md revision 2 v1 deviations, human 2026-10-21)
`Symbol` carries no sub-bit stimulus or noise (P6, U9: NE unreachable in v1), the TX pin is not released (P4, U7),
TXINV/RXINV/SWAP leave the symbols unchanged (U4). Whole tests:
- `usart_024_sample_count` (USART-024-rx-oversampling), `usart_061_glitch_rejected` (USART-061-start-bit-reject), `usart_062_majority` (USART-062-majority-vote),
  `usart_063_noise_ne`, `usart_063_start_noise` (USART-063-noise-flag), `usart_064_onebit`, `usart_064_onebit_start_noise`
  (USART-064-onebit-sampling; the parameter `erratum_2_21_7` exists, but the start-bit noise stimulus does not, so its
  "off" part waits for the pin view too), `usart_034_txinv` (USART-034-tx-inversion), `usart_035_rxinv` (USART-035-rx-inversion),
  `usart_036_swap` (USART-036-pin-swap, also `[machine]`), `usart_038_tx_released` (USART-038-tx-pin-released).
Parts of written tests (comment in the test):
- `usart_014_icr_clear_each`: the NE sub-case (NECF).
- `usart_086_eie`: the NE part (NE ∧ EIE).
The v1 deviation behavior is tested: `usart_034/035/036_v1_deviation`, `usart_038_v1_idle`.

## Met by construction on the line interface (U10)
- `usart_069_second_stop_unchecked`, part "stop1 = 1, stop2 = 0 → FE = 0": `stop_ok` covers the whole stop part,
  so a broken second stop bit alone cannot be sent (spec.md USART-069-second-stop-unchecked).

## Needs `ApbBridge`'s middleware in front of the USART in its harness (item A-access-width)
- `usart_118_subword` (USART-118-sub-word-access, P8): byte/half-word accesses duplicated into all lanes by the APB bridge,
  without a warning, an RDR read of any lane pops. Without the bridge a sub-word access reaches the model and acts on
  its byte lanes, which is not the behavior under test. The pieces exist (`Harness::with(range, middleware)` and
  `ApbBridge`'s middleware form, whose own tests are `sim_periph_stm32::bus`'s `middleware_tests`); the test is not
  written yet.
