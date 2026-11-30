# Serial port spec

The requirement spec of the USART and UART instances and its model test plan, with the human's decisions, the errata
check, and the conflict list. The USART was the pilot peripheral of the spec pipeline; its pipeline figures are in
`archive/reviews/pilot-metrics.md` at `922dd838`. The model is
`sim_periph_stm32::usart::Usart`; its tests are in [tests/usart/](../../../../legacy/crates/sim-periph-stm32/tests/usart/) and the `usart_*.rs` files of
[tests/](../../../../legacy/crates/sim-periph-stm32/tests/).

## Reading order
Read the requirements first, then the test plan, then the decisions, errata, and conflicts behind them.

## Files
- [spec.md](spec.md): the USART requirements
- [tests.md](tests.md): the model test plan
- [decisions.md](decisions.md): the human's decisions (conflicts, policies P1-P18, kernel clock change) and the
  requirement promotion log
- [errata.md](errata.md): the ES0499 errata check and the policies P19 and P19a
- [conflicts.md](conflicts.md): the human list, its status, and the open questions
