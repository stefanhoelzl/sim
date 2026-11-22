# sim-periph-stm32 requirement specs

The requirement specs and test plans for the STM32 peripheral models in this crate: one directory per peripheral, each
requirement in EARS form with an ID such as `USART-012-ue-protected-fields` and a citation. The spec pipeline that
produces them is in [specs](../../../specs/process/specs.md). Every file here is protected (add-only,
`crates/*/spec/**` in `tools/gate/protected.toml`). The L3 tests are in [../tests/](../tests/).

## Reading order
In each peripheral directory, read `spec.md` (the requirements) first, then `tests.md` (the requirement-to-test plan),
then, where they exist, `conflicts.md` (reconciliation points and their resolutions), `decisions.md` (human
decisions), `errata.md` (ES0499 errata handling), and `pilot-metrics.md` (pipeline quality figures).

## Files
- [flash/](flash/spec.md): FLASH controller, `FLASH_ACR` only (acceptance boot scope)
- [gpdma/](gpdma/spec.md): GPDMA1 general-purpose DMA, coupled with TIM through request and acknowledge
- [gpio/](gpio/spec.md): GPIO ports
- [icache/](icache/spec.md): ICACHE, control and status only
- [pwr/](pwr/spec.md): PWR power control, acceptance boot scope (regulator, voltage scaling, booster, backup-domain
  access)
- [rcc/](rcc/spec.md): reset and clock control
- [tim/](tim/spec.md): TIM2/TIM3/TIM4 general-purpose timers
- [usart/](usart/spec.md): USART (pilot peripheral of the spec pipeline)

While a peripheral is in the spec pipeline, the planners' extractions are in `<peripheral>/extraction-a/` and
`<peripheral>/extraction-b/` here; once the spec merges they move to
[specs/archive/extractions/](../../../specs/archive/extractions/).
