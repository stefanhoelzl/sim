# Reset and clock control spec

The requirement spec of the reset and clock control (RCC) and its model test plan, with the acceptance-boot amendment,
the reconciler's decisions, the errata check, and the conflict lists. The model is `sim_periph_stm32::rcc::Rcc`; its
tests are in [tests/rcc/](../../../../legacy/crates/sim-periph-stm32/tests/rcc/) and the `rcc_*.rs` files of [tests/](../../../../legacy/crates/sim-periph-stm32/tests/).

## Reading order
Read the requirements first, then the acceptance-boot amendment, which widens them, then the test plans, then the
decisions, errata, and conflicts behind them.

## Files
- [spec.md](spec.md): the RCC requirements
- [spec-acceptance-boot.md](spec-acceptance-boot.md): the acceptance-boot amendment, with its amendments to
  accepted requirements
- [tests.md](tests.md): the model test plan
- [tests-acceptance-boot.md](tests-acceptance-boot.md): the model test plan of the amendment
- [decisions.md](decisions.md): source decisions (RM over SVD), the ports, and the requirement promotion log
- [errata.md](errata.md): the ES0499 errata check
- [conflicts.md](conflicts.md): the conflicts between the planners and their resolutions
- [conflicts-acceptance-boot.md](conflicts-acceptance-boot.md): the conflicts of the amendment and the human's
  decisions on them
