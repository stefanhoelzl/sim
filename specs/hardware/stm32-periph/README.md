# STM32 peripheral requirement specs

The requirement specs and model test plans of the STM32 peripheral models: one directory per peripheral, each
requirement in EARS form with an ID such as `USART-012-ue-protected-fields` and a citation, with its test plan and
its conflicts. The spec pipeline that produces them is in the [extractor](../../../.claude/agents/extractor.md) and
[reconciler](../../../.claude/agents/reconciler.md) agent files. Implementers don't change a file here; a fresh
reconciler decides a question about one. The reference notes they cite are in [stm32u585/ref/](../stm32u585/ref/)
and [cortex-m33/ref/](../cortex-m33/ref/). The model's crate, its requirement tests, and any register override are
where the peripheral feature's design puts them. While a peripheral is in the spec pipeline, the extractions stay in
the session's scratchpad, out of the repository. The extractions of the earlier peripherals are in
`specs/archive/extractions/` under `specs/` at commit `922dd838`.

## Reading order
In each peripheral directory, read `spec.md` (the requirements) first, then `tests.md` (the requirement-to-test plan),
then, where they exist, `decisions.md` (decisions), `errata.md` (ES0499 errata handling), and `conflicts.md`
(reconciliation points and their resolutions). Each directory's `README.md` lists its files.

## Files
- [flash/](flash/README.md): FLASH controller, `FLASH_ACR` only (acceptance-boot scope)
- [gpdma/](gpdma/README.md): GPDMA1 general-purpose DMA, coupled with TIM through request and acknowledge
- [gpio/](gpio/README.md): GPIO ports
- [icache/](icache/README.md): ICACHE, its control and status registers only
- [pwr/](pwr/README.md): PWR power control, acceptance-boot scope (regulator, voltage scaling, booster, and
  backup-domain access)
- [rcc/](rcc/README.md): reset and clock control, with the acceptance-boot amendment
- [tim/](tim/README.md): TIM2/TIM3/TIM4 general-purpose timers
- [usart/](usart/README.md): USART and UART, the pilot peripheral of the spec pipeline

## Input sampling
How each input of a peripheral model takes a change of its source: the rule behind the "Input sampling" table in
each model's `spec.md` "Ports" section. The specs here were written against the legacy framework's design, which
this rule and its links come from; the model API of a peripheral feature's design decides it for the rebuild.
An effect that crosses from one model to another lands at least one instant later, except a pure derivation: clock
derivation, wire resolution, or a value read through a polled input
(promises, `4aadb1006:legacy/specs/planned/reactive-state/promises.md#instants`).

| Kind | What the receiver sees | Instant against a reaction in the source's instant |
|---|---|---|
| polled | the source's timeline, read where the model needs it; no reaction | unchanged |
| polled and noted | the source's changes with their instants, taken by the receiver's own rule at its own next event (`DP3-noted-polled`) | unchanged |
| model synchronizer (requirement ID) | the change, taken by the synchronizer that the receiver's own spec states; the framework samples nothing in addition | unchanged |
| framework-sampled (clock, `k`) | the change, captured at the first edge of the clock after it and delivered at the `k`-th edge, with a reaction | later: at the `k`-th edge |

- A clock input is polled: the model derives its clocks from the source's clock in the source's instant. A model
  that acts on a clock change (a stop, a start, a frequency change) reacts to its own view of the polled clock, in
  the change's instant.
- A level that a model reads only where it acts (a gate read at a register write, a pin read by a bus read) is
  polled.
- An input whose receiver's spec states its synchronizer is a model synchronizer, and the framework doesn't sample it
  again: sampled twice, a GPDMA request (GPDMA-072-request-presence) is seen one cycle late.
- Every other input with a reaction, where RM0456 r7 names no synchronizer, is framework-sampled on the root clock
  with `k = 1`: a change at `t` is delivered at `t` + 1 ps. Model decision
  (promises (`4aadb1006:legacy/specs/planned/reactive-state/promises.md#inputs-and-streams`): "Paths that are
  asynchronous in hardware are sampled on the root clock with `k = 1`"): the system reset path has no clock in it
  [RM0456 r7 §11.3.2 Fig. 37 p.484], and RM0456 gives no synchronizer for the reset input of a block or for a
  board's enable line.
- A DMA acknowledge, the input half of a `Requester`, is polled and noted in the requester (`DV3-ack-noted`, an
  interim deviation of the legacy framework): the requester takes each acknowledge with its own instant, so a
  requirement that acts in the acknowledge's instant (TIM-061-dma-ack-lower) keeps it
  (DMA request acknowledge, `4aadb1006:legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge`).
- So a reset reaction runs 1 ps after its reset line asserts, and each sampled hop on the way (the reset
  controller's line, the RCC's reset outputs) adds 1 ps. In a requirement, "the reset instant" and the `t_r` of
  "when the reset input is asserted at `t_r`" name the instant the model takes the reset: its delivery, 1 ps after
  its line asserts. The guest sees no difference: the core makes its accesses on processor clock edges, and an
  access in the reset line's own instant comes before the reset's reaction (the order of actions in one instant),
  so it reads the same values.
- A received UART stream (a symbol at its start-bit middle) is sampled on the root clock with `k = 1`, and the
  receiver takes each item at its emission instant, the delivery minus 1 ps; the delivery itself is the receiver's
  wake. So the receiver's own synchronizer (USART-124-line-start-receive) runs from the hand-over instant, as before.
- Each model's "Input sampling" table names the requirements whose instant this moves and the tests they move; its
  `decisions.md` keeps the old and the new text where a requirement's text changes.
