# TIM spec

The requirement spec of the general-purpose timers TIM2, TIM3, and TIM4 and its model test plan, with the conflict
list. The model is `sim_periph_stm32::tim::Tim`; its tests are in [tests/tim/](../../../../legacy/crates/sim-periph-stm32/tests/tim/) and
`tim_gaps.rs` of [tests/](../../../../legacy/crates/sim-periph-stm32/tests/).

## Reading order
Read the requirements first, then the test plan, then the conflicts behind them.

## Files
- [spec.md](spec.md): the TIM2/TIM3/TIM4 requirements
- [tests.md](tests.md): the model test plan
- [conflicts.md](conflicts.md): the conflicts between the planners, the gap decisions, and their resolutions
- [decisions.md](decisions.md): the later behavior questions, each with the old text, the new text, and the source
