# Flash controller spec

The requirement spec of the FLASH controller, `FLASH_ACR` only (acceptance-boot scope), and its model test plan, with
the decisions behind them. The model is `sim_periph_stm32::flash::Flash`; its tests are in
[tests/flash_acr.rs](../../../../legacy/crates/sim-periph-stm32/tests/flash_acr.rs).

## Reading order
Read the requirements first, then the test plan, then the decisions behind them.

## Files
- [spec.md](spec.md): the FLASH requirements
- [tests.md](tests.md): the model test plan
- [decisions.md](decisions.md): the human's scope decision and the planner's source and timing decisions
