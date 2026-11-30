# ICACHE spec

The requirement spec of the instruction cache ICACHE (its control and status registers) and its model test plan, with the
decisions behind them. The model is `sim_periph_stm32::icache::Icache`; its tests are in
[tests/icache/](../../../../legacy/crates/sim-periph-stm32/tests/icache/).

## Reading order
Read the requirements first, then the test plan, then the decisions behind them.

## Files
- [spec.md](spec.md): the ICACHE requirements
- [tests.md](tests.md): the model test plan
- [decisions.md](decisions.md): the human's scope and timing decisions and the planner's source decisions
