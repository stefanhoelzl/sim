# Power control spec

The requirement spec of the power control PWR in the acceptance-boot scope (regulator, voltage scaling, booster,
backup-domain access) and its model test plan, with the conflict list. The model is `sim_periph_stm32::pwr::Pwr`; its
tests are in [tests/pwr/](../../../../legacy/crates/sim-periph-stm32/tests/pwr/).

## Reading order
Read the requirements first, then the test plan, then the decisions and the conflicts behind them.

## Files
- [spec.md](spec.md): the PWR requirements
- [tests.md](tests.md): the model test plan
- [decisions.md](decisions.md): the reconciler's decisions on later behavior questions
- [conflicts.md](conflicts.md): the conflicts of the single planner's extraction and their resolutions
