# Planned GPDMA1 L3 tests that are not written yet (A-u585-tim-dma, interface + tests step)

Source: crates/sim-periph-stm32/spec/gpdma/tests.md (the `[machine]` tags). The repo has no mechanism for tests that cannot run yet (no
expected-fail, `#[ignore]` is forbidden, .claude/agents/reconciler.md), so these are not written; this file lists each with the
reason and what it needs. Whoever adds the missing piece writes them (add-only). `[stub]` tests (13: GPDMA-018-privileged-channels, GPDMA-045-other-user-errors,
GPDMA-071-shared-request-line, GPDMA-077-block-request, GPDMA-084-master-ports, GPDMA-097-llu-bus-error, GPDMA-104-suspend-idle, GPDMA-110-linked-list-mode..GPDMA-115-autonomous-clock) are not listed: they are plan-only until their requirement is promoted
(policy P5). This file is separate from `tests/DEFERRED.md` and `tests/usart/DEFERRED.md` (protected, add-only).

## Needs the machine with GPDMA1 wired (`[machine]`; sim-board-stm32u585 builds no GPDMA yet)
- gpdma_001_window (GPDMA-001-register-window), machine part: C0SAR written through the secure alias 0x5002_0000 reads back at
  0x4002_009C. The written `gpdma_001_window` checks the SVD window constants (`u585::GPDMA1`, `u585::SEC_GPDMA1`), the
  register at its offset and a transfer.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (gpdma_001_window).
- gpdma_002_irq_numbers (GPDMA-002-channel-interrupts): a completed transfer with TCIE on channel 0, 7, 8, 15 sets NVIC pending
  29, 36, 80, 87. The written `gpdma_002_irq_per_channel` checks the `irq(x)` outputs per channel.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (gpdma_002_irq_numbers).
- gpdma_012_bus_clock_off (GPDMA-012-hclk-gating): `GPDMA1EN` = 0 in the RCC: reads of the window 0, writes ignored without a
  warning, also for a DMA access by another master; after the enable and two `hclk` cycles C0SR = 1. Needs the RCC
  clock gating (RCC-054-board-clock-wiring) and a second bus master.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (gpdma_012_bus_clock_off).
- gpdma_120_board (GPDMA-120-board-mapping): the board build (clock, reset, `irq(x)` -> NVIC 29..36 / 80..87, USART1 `rx_dma`/
  `tx_dma` -> `req[24]`/`req[25]`, TIM2 `upd_dma` paired with `req[60]` (the request in, the acknowledges back to
  TIM2), the acknowledges of `req[25]` unused). Needs TIM2 (item A-u585-tim-dma, TIM part) and the board wiring.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (gpdma_120_board).
- gpdma_121_machine_bus (GPDMA-121-machine-decoding): a byte write to an APB register (USART1 TDR) arrives as a 32-bit write with the
  byte duplicated; a write into a gated window is ignored without DTEF; an unmapped address gives DTEF; a write into
  translated code invalidates the block. Needs the machine's address decoding and the JIT (the harness's test bus has
  no policies, gating or code).
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (gpdma_121_machine_bus).
- gpdma_122_s3_dma (GPDMA-122-s3-configurations): bench S3-dma on the machine: each block's TC at `t_w(EN) + 2048 c`, destination
  verified. (The block timing itself is `gpdma_052_m2m_timing`, S3-dma size.)
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (gpdma_122_s3_dma).
- gpdma_122_s3_timdma (GPDMA-122-s3-configurations): bench S3-timdma with TIM2: BSRR writes at `next(t_UEV)` (the first of a block
  `next(t_UEV) + c`), one per update, none lost across the re-arm; 100 blocks. Needs TIM2 and the machine.
  Written in crates/sim-board-stm32u585/tests/tim_dma.rs (gpdma_122_s3_timdma).

## Harness notes (no test missing, limits the written ones)
- The harness's test memory (`Memory::new`) has no preload: the test core writes the source memory before the test
  starts, and `Fx::acc` keeps only the GPDMA's accesses of `h.accesses(..)` (filtered by master); `Fx::poke` writes a
  single word as the test core too.
- A test memory records only the accesses it served: a hole (`unmap`) is a gap between the placed memories, so a
  refused access is absent from `Fx::acc`. The tests assert a refusal through DTEF at its instant and "no access
  after" through the end of the list.
- The master bus is the handler parameter `bus: &mut dyn Bus`; the harness has one test bus, so the two master ports of
  the machine description (`gpdma.port(0)`, `gpdma.port(1)`, SAP/DAP/LAP) cannot be told apart (GPDMA-084-master-ports
  is a stub).
