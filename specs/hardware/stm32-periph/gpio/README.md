# GPIO spec

The requirement spec of the GPIO ports and its model test plan, with the reconciler's decisions, the errata check, and
the conflict list. The model is `sim_periph_stm32::gpio::Gpio`; its tests are in [tests/gpio/](../../../../legacy/crates/sim-periph-stm32/tests/gpio/) (GPIO-048 in
`pins.rs`) and [tests/gpio_pins.rs](../../../../legacy/crates/sim-periph-stm32/tests/gpio_pins.rs) (GPIO-046, GPIO-047).

## Reading order
Read the requirements first, then the test plan, then the decisions, errata, and conflicts behind them.

## Files
- [spec.md](spec.md): the GPIO requirements
- [tests.md](tests.md): the model test plan
- [decisions.md](decisions.md): source decisions (RM over SVD), the ports, and implementer notes
- [errata.md](errata.md): the ES0499 errata check
- [conflicts.md](conflicts.md): the conflicts between the planners and their resolutions
