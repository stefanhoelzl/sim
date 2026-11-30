# Direct memory access spec

The requirement spec of the general-purpose DMA controller GPDMA1 and its model test plan, with the conflict list. The
model is `sim_periph_stm32::gpdma::Gpdma`; its tests are in [tests/gpdma/](../../../../legacy/crates/sim-periph-stm32/tests/gpdma/) and
`gpdma_gaps.rs` of [tests/](../../../../legacy/crates/sim-periph-stm32/tests/).

## Reading order
Read the requirements first, then the test plan, then the decisions and the conflicts and gap decisions behind them.

## Files
- [spec.md](spec.md): the GPDMA1 requirements
- [tests.md](tests.md): the model test plan
- [decisions.md](decisions.md): the reconciler's decisions on later behavior questions
- [conflicts.md](conflicts.md): the conflicts between the planners, the gap decisions, and their resolutions
