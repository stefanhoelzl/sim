# TIM decisions

The later behavior questions on the [TIM requirements](spec.md), each decided by a fresh reconciler against the
sources, with the old text, the new text, and the source.

## Order within one instant
Question: a bus access and an overflow in one instant `t`: which sees the other? The spec's timing note said the
due events run first, then the access, while the human's decision on the order of an instant puts the access first.

Sources: RM0456 r7 gives no order inside one kernel cycle (§55.4.4 p.2244: "no update event occurs until the UDIS
bit has been written to 0"; §55.5.5 p.2322: UIF rc_w0). The order is the simulator's convention: the human's
decision `DP2-ordered-stamps` (reactive-state decisions, with R1 and V3): within one instant the bus accesses come
first, then the hardware's changes, each seeing the writes before it, and a set by the hardware stays set in a
clear's instant ([timelines](../../../../legacy/specs/architecture/timelines.md#details-and-edge-cases)). The count itself
continues before a load of the same instant (R5: the continuations apply first, then the loads), so a CNT write at
an overflow's instant does not cancel that overflow.

Decision: the overflow's update event and its effects are hardware changes after every bus access of their instant.
A read returns the value at its instant, the event included (TIM-051-uif-set-instant: CNT 0 and UIF 1 at the
overflow's instant); TIM has no read side effect, so the place of a read changes nothing else.

Old text (spec.md "Timing"): "A read at the instant of one of the model's own events sees the state after the event
(harness: `advance_to(t)` runs the due events, then the access)."

New text: the items "Order within one instant" and "A read at the instant of one of the model's own events returns
the value at that instant, the event included" of [spec.md](spec.md) "Timing".

Consequence for the model: a UDIS write at an overflow's instant decides that overflow's update event by the written
value, in both directions. The model's earlier rule, that a wrap in the instant of a UDIS clear stays no update
event, followed the old note and goes.

## TIM-049-overflow-udis
Old text: "When the counter overflows while UDIS = 1, the TIM shall generate no UEV (no UIF, no load of
PSC_buf/ARR_act, no DMA request). When the counter overflows while UDIS = 1, the TIM shall still restart the counter
from 0 and keep counting."

New text: the same two sentences, then "When software writes UDIS at `t_w` and the counter overflows at `t_w`, the
TIM shall decide that overflow's UEV by the written value." Test: `tim_049_udis_write_at_overflow`, renamed in
[writes before an update event](#writes-before-an-update-event).

Source: RM0456 r7 §55.4.4 p.2244; the order within one instant above.

## TIM-053-uif-clear
Old text: "... the TIM shall clear UIF at `t_w` without losing a following UEV."

New text: "... the TIM shall clear UIF at `t_w` without losing a UEV at or after `t_w` (a UEV at `t_w` comes after the
write and leaves UIF set)." Test: `tim_053_bench_ack`, with an acknowledge at the rise's own instant.

Source: RM0456 r7 §55.5.5 p.2322 (rc_w0); the order within one instant above.

## TIM-064-ude-gating
The text stands. Its timing line adds that a UEV at `t_w` sees the UDE written at `t_w`. Test:
`tim_064_ude_write_at_overflow`, renamed in [writes before an update event](#writes-before-an-update-event).

Source: RM0456 r7 §55.5.4 p.2321; the order within one instant above.

## Writes before an update event
Question: the tests `tim_049_udis_write_at_overflow`, `tim_064_ude_write_at_overflow`, and the two UDIS tests of
`src/tim/timeline_tests.rs` write UDIS or UDE at a wrap's instant `t_w` and expect the wrap to see the write. On a
`Harness` (`sim_machine`), `advance_to(t_w)` runs every change due at `t_w` before the test's next write, so no harness
test can place a write before the hardware's changes of its instant.

Sources: the order within one instant above, and instants.md "The order of actions in one instant": the machine puts
the CPU's accesses at an instant first. The human decided that the harness gets no new call for this order
(`DP2-harness-order` in the
[reactive-state decisions](../../../../legacy/specs/planned/reactive-state/decisions.md#reactive-state-decisions)).

Decision: TIM-049-overflow-udis and TIM-064-ude-gating keep their text, including the write at `t_w`. Their L3 tests
write one kernel cycle before the wrap, which checks the same rule (the written UDIS decides the next overflow's UEV;
the written UDE gates its DMA request) without the same-instant order. The write at the wrap's own instant is the
machine's order, and board and firmware runs cover it.

Old tests: `tim_049_udis_write_at_overflow` (`w(CR1, ..)@91` at the overflow @91), `tim_064_ude_write_at_overflow`
(`w(DIER, ..)@91` and `@131` at the overflows), `a_udis_clear_at_a_wrap_makes_that_wrap_an_update_event` and
`a_udis_set_at_a_wrap_leaves_that_wrap_without_an_update_event` (UDIS written at the wrap @5).

New tests: `tim_049_udis_write_before_overflow` (writes @90), `tim_064_ude_write_before_overflow` (writes @90 and
@130; the write @130 raises nothing until the UEV @131), `a_udis_clear_before_a_wrap_makes_that_wrap_an_update_event`
and `a_udis_set_before_a_wrap_leaves_that_wrap_without_an_update_event` (writes @4). Same expected values, with the
instants of the write and the fall of the request moved one cycle earlier.

Two more tests depended on the harness's order, now in the opposite direction from the spec:
- `udis_before_the_overflow_suppresses_the_flag_and_its_release_flags_the_next` (`src/tim/lazy_tests.rs`) cleared
  UDIS at @30, a wrap's instant (CNT_EN at @2, ARR = 3), and expected the next event at @34; under TIM-049 the wrap
  at @30 is then an update event. The clear moves to @31, one cycle after the wrap, so @34 is the next overflow by
  the spec.
- `tim_041_udis_sampled_at_transfer` (`tests/tim_gaps.rs`), third run: UDIS cleared at @21, the instant of the ARR
  transfer of `w(ARR, 19)@20`, expected the transfer to see UDIS = 1, the harness's order. The clear moves to @22,
  one cycle after the transfer, with the same expected values.

`tim_053_bench_ack` keeps its acknowledge at the rise's own instant: a set by the hardware stays set in a clear's
instant ([timelines](../../../../legacy/specs/architecture/timelines.md#details-and-edge-cases)), whichever comes first, so
that case does not depend on the harness's order.

## Input sampling of the reactive model
Question (2026-11-13): when does each input take a change, once a reaction across models lands at least one instant
later (spec.md "Input sampling", [input sampling](../README.md#input-sampling))?

Sources: RM0456 r7 gives no synchronizer for the reset input of a block or for the DMA acknowledge; the reset path
has no clock [RM0456 r7 §11.3.2 Fig. 37 p.484]; an asynchronous path is sampled on the root clock with `k = 1`
(`specs/planned/reactive-state/promises.md`, "Inputs and streams"); the acknowledge is an event that the requester
takes in the instant of GPDMA1's write ([DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge), ESC-1).

Decision: `reset` is sampled on the root clock with `k = 1`; TIM-011-reset-input keeps its text (`t_r` names the
reset instant, the delivery). The acknowledge (the input `upd_dma_ack` at the time of this decision; the
acknowledge half of the `Requester<DmaRequest>` field `upd_dma` in phase 3) is polled and noted in the TIM
(`DV3-ack-noted`, an interim deviation that phase 5 removes): the TIM takes each acknowledge with its own instant, so
TIM-061-dma-ack-lower keeps its text and its same-instant rule.

A first decision of the same day sampled `upd_dma_ack` on the root clock and changed TIM-061 to lower the request 1 ps
after the acknowledge. It is withdrawn: the spike of follow-up 6 measured it at +40 % on `s3_timdma`, and the
protected tests of TIM-060-dma-request-raise..TIM-063-dma-independent-uif failed. Withdrawn text (TIM-061): "When
`upd_dma_ack` delivers an acknowledge that GPDMA1 emitted at instant t (delivered at t + 1 ps, Ports), the TIM shall
lower `upd_dma` at the delivery, unless a DMA-requesting UEV occurs from t up to the delivery (then the line stays
high for that new request). If the line is low at t, then the TIM shall take the acknowledge as no effect." Restored
text: the text before it, as spec.md states.

Tests it moves: `tim_011_reset_input` (the falls of `irq` and `upd_dma` at the reset, 1 ps later). No acknowledge
test moves.

## Acknowledge and update event in one instant
Question (2026-11-14): when GPDMA1's acknowledge and a DMA-requesting update event fall in one instant, which wins,
and does the hardware define it apart from the order in which the simulator runs the two models' actions?

Sources: RM0456 r7 gives no waveform of the request and acknowledge and no rule for a shared edge (§55.4.26
Table 571 p.2312: one request signal per source, enabled by UDE; §17.3.3 pp.687-691 and §17.4.11 pp.720-721: the
hardware request and its arbitration, no acknowledge timing); the acknowledge itself is the project's interface
([DMA request acknowledge](../../../../legacy/specs/architecture/external-interfaces.md#dma-request-and-acknowledge), ESC-1).
The GPDMA spec fixes what an acknowledge at t can answer: a line that rises at t is first seen at `next(t)`
(GPDMA-072-request-presence), and the acknowledge comes in the instant of the write that serves a seen request
(GPDMA-075-ack-pulse), so an acknowledge at t always answers a request raised before t, never one raised at t. Across
models the instant has no order of actions (`model.md` "The order of actions in one instant": another model sees
the writes one instant later); the order of the GPDMA's and the TIM's actions in t is the simulator's scheduling,
not the chip's.

Decision: the spec holds. TIM-061-dma-ack-lower already settles the case with its `derived:` same-instant rule
(G-TIM-8, signed off 2026-10-21, hardware-capture queue item 17): a DMA-requesting update event at t keeps the line
high, whatever the order of the two events within t. The rule that gives it with no recorded order: an acknowledge
in instant t clears only what was set before t; it takes effect before every action of the TIM in t, so every set
in t, by a bus access (UG, TIM-046-ug-sets-uif) or by the hardware (an overflow), comes after it and stays. A clear of
UDE in t lowers the line anyway (TIM-064-ude-gating), so no other case of the spec depends on the place of the
acknowledge. A place recorded in a global order of the instant would make the outcome depend on which model the
simulator ran first, and with the acknowledge after the update event it would lose the new request, against
TIM-061-dma-ack-lower.

Text: unchanged. Test added: `tim_061_ack_with_ug` (the update event of a UG write at the acknowledge's instant, in
both call orders of the harness), because `tim_061_ack` covers only an overflow at the acknowledge's instant.

## Acknowledge and update event at one time
Question (2026-11-14): `tim_061_ack_with_ug` drives `dack@60` and then `w(EGR, 1)` as two harness calls. Each
harness call is an instant of its own ([instants](../../../../legacy/specs/architecture/instants.md#details-and-edge-cases)),
so the acknowledge's instant commits `upd_dma` low and the UG's instant commits it high again: the history is
`@51:1, @60:0, @60:1`, and the test expected `@51:1`. The UG-first order shows no change at @60. Does
TIM-061-dma-ack-lower promise that the new request survives, or that the line's history shows no change at t?

Sources: RM0456 r7 defines no shared edge of request and acknowledge (§55.4.26 Table 571 p.2312; §17.4.11
pp.720-721, as in [the decision above](#acknowledge-and-update-event-in-one-instant)). The same-time rule of
TIM-061-dma-ack-lower is `derived:` (G-TIM-8, hardware-capture queue item 17). An acknowledge at t answers only a
request raised before t (GPDMA-075-ack-pulse), and GPDMA1 takes a line that changes at t at `next(t)`, with the value
it holds then (GPDMA-072-request-presence), so no sampling of the line sees a change that ends within t; on silicon
such a dip lies inside one clock cycle and is not observable. What firmware relies on is that the new request
survives and GPDMA1 serves it. A state output delivers its net change per instant
([instants](../../../../legacy/specs/architecture/instants.md#guarantees)): an instant that holds both shows no change.

Decision: TIM-061-dma-ack-lower promises that the new request survives: with a DMA-requesting update event at the
acknowledge's time t, before or after the acknowledge, `upd_dma` is high at the end of t and stays high until a later
acknowledge. It does not promise an unchanged history at t across instants of the same time: an acknowledge taken in
an instant of its own, before the instant of the update event, drops the old request in its instant (the first
sentence of the requirement), and the update event's instant raises the new one (TIM-060-dma-request-raise), a
zero-length low at t. The model's rule stays as [the decision above](#acknowledge-and-update-event-in-one-instant)
states it: the acknowledge clears at the open of t, and every set at t stays.

Old text: "When `upd_dma_ack` pulses at instant t, the TIM shall lower `upd_dma` at t, unless a DMA-requesting UEV also
occurs at t (then the line stays high for that new request). If `upd_dma_ack` pulses while the line is low, then the
TIM shall take it as no effect."

New text: "When GPDMA1 acknowledges the request at time t (an `Ack` noted on `upd_dma`), the TIM shall drop the request
raised before t and lower `upd_dma` in the acknowledge's instant. If a DMA-requesting UEV also occurs at t, before or
after the acknowledge, then the TIM shall keep that new request, so that `upd_dma` is high at the end of t and stays
high until a later acknowledge. If an acknowledge comes while the line is low, then the TIM shall take it as no
effect." Its `Src:` names the promise and the zero-length low.

Test: `tim_061_ack_with_ug` places the UG write and the acknowledge three ways at @60: in one instant
(`same_instant`, as in a machine), `upd_dma` = `@51:1`; as two calls, UG first, `@51:1`; as two calls, the
acknowledge first, `@51:1, @60:0, @60:1`. In each, the line is high at @61 and falls at the next acknowledge, @70.
The one-instant case fails if the acknowledge clears at its own place in the instant instead of at its open.

## The request type of upd_dma
Question (2026-11-15): GPDMA1's request lines are `Handshake<DmaRequest>`, and a requester meets only a handshake of
its own request type, so `upd_dma` becomes a `Requester<DmaRequest>`, the form USART's requests have. Does the move
change a requirement or an expectation of the protected fixture `tests/tim/fixture.rs`?

Sources: `tim_upd_dma` is an output of the timer, the "timer update dma request" [RM0456 r7 §55.4.2 p.2239], and one
of the requests GPDMA1 selects, `tim2_upd_dma`..`tim4_upd_dma` at REQSEL 60, 65, and 71 [RM0456 r7 §17.3.3 Table 137
p.689]. A `DmaRequest` is its line's `Level`, requested while high, and converts both ways without loss
(`sim_iface::DmaRequest`;
[the DMA handshake](../../../../legacy/specs/planned/reactive-state/docs/reference/model/ports.md#the-dma-handshake)).

Decision: a type move only. TIM-060-dma-request-raise..TIM-064-ude-gating keep their text: raising, holding, and
lowering `upd_dma` mean the request and its end. Each fixture line keeps its meaning: the GPDMA1 partner takes the
`Requester<DmaRequest>`, `dma()` maps each request of the history to its `Level` before the same edge filter, and
`dma_level()` reads `is_requested()` for `is_high()`. No expected value or instant moves.

Old text (spec.md ports table, row `upd_dma`): "`Requester<Level>` field: the request out, `fn upd_dma(&self) -> impl
Timeline<Value = Level>`"; spec.md "Update DMA request": "The request is a held `Level` of a `Requester<Level>`";
this file, "Input sampling of the reactive model": "the `Requester<Level>` field `upd_dma`".

New text: "`Requester<DmaRequest>` field: the request out, `fn upd_dma(&self) -> impl Timeline<Value = DmaRequest>`
(requested while the line is high)"; "The request is a held `DmaRequest` of a `Requester<DmaRequest>`, requested
while the line `upd_dma` is high"; "the `Requester<DmaRequest>` field `upd_dma`".

## Port names
Question (2026-11-16, RB-SPECTXT): the ports table names port kinds and methods the model no longer has, and
TIM-070-board-mapping and the test plan name GPDMA1 lines `request[n]` and `ack[n]`, which GPDMA's
[port names](../gpdma/decisions.md#port-names-of-the-request-group-2026-11-14) replaced by the handshake `req[n]`.

Sources: `crates/sim-periph-stm32/src/tim.rs` (the fields `kernel_clock: Polled<Clock>`, `bus_clock: Polled<Clock>`,
`reset: Sampled<Reset>`, `upd_dma: Requester<DmaRequest>`; the output `pub fn event(&self, e: Event)` with
`Event::Update`; the warnings through `fx.warn`); GPDMA-011-request-indexing and GPDMA-120-board-mapping (the handshake
`req[n]`, its request and its acknowledges); the interrupt line `tim_it`, of the capture/compare, update, and break
events [RM0456 r7 §55.4.2 Table 558 p.2239], of which v1 models the update event only.

Decision: rename, keep every behavior. `irq` stays the name in the requirements, and a note under the ports table
says it is `event(Event::Update)`. No test changes: the L3 tests already read `event(Event::Update)`, and
`tim_003_dma_mapping` and `tim_070_board` in `crates/sim-board-stm32u585/tests/tim_dma.rs` test the same lines.

Old text: ports table rows `kernel_clock` and `bus_clock` "`Input<Clock>`", `reset` "`Input<Reset>`", `irq`
"`#[output] fn irq(&self) -> Step<Level>`", `upd_dma` "the acknowledges of GPDMA1 `ack[60/65/71]` in", and a row
"`sys` | framework handle, not a port | in | trace warnings of TIM-072-stub-control-warning."; TIM-070-board-mapping
"`upd_dma` with GPDMA1 `request[60/65/71]` and `ack[60/65/71]` (one handshake per line)"; tests.md and
`tests/tim/DEFERRED.md` `tim_003_dma_mapping` "GPDMA1 `request[60]`/`[65]`/`[71]` goes high ... no other request
input changes", `tim_070_board` "drives GPDMA1 `request[60]`, GPDMA1 `ack[60]` lowers it" and "`upd_dma` to GPDMA1
`request[60/65/71]`, GPDMA1 `ack[60/65/71]` to `upd_dma_ack`".

New text: `kernel_clock` and `bus_clock` "`Polled<Clock>`", `reset` "`Sampled<Reset>`", `irq` "`pub fn event(&self,
e: Event) -> impl Timeline<Value = Level>` with `Event::Update` (an output)" with the note "the interrupt line `tim_it`, in v1 of the update event only", `upd_dma`
"the acknowledges of the
GPDMA1 handshake `req[60/65/71]` in"; the `sys` row replaced by the note "Model warnings (TIM-072-stub-control-warning)
are not a port: the model reports them through its effects (`fx.warn`), and the L3 harness reads them with
`Harness::warnings`."; TIM-070-board-mapping "`upd_dma` with the GPDMA1 handshake `req[60/65/71]`: the request to
the GPDMA and its acknowledges back to `upd_dma`"; the test plan "the request of GPDMA1 `req[60]`/`[65]`/`[71]`
goes high ... no other request changes", "drives the request of GPDMA1 `req[60]`, an acknowledge of `req[60]`
lowers it", "`upd_dma` with the GPDMA1 handshake `req[60/65/71]`, its acknowledges back to `upd_dma`".

## The fixture on Harness and the (x3) tests
Question (2026-11-16, RB-BOARDTEST): the protected fixture `tests/tim/fixture.rs` moved to `sim_machine::Harness`
with port handles and the GPDMA1 `Partner` of `upd_dma` when the TIM became a `#[model]` model, and no reconciler
confirmed the move. Its `unclocked(id, inst)` ignored its instance (`let _ = inst;`), so the (x3) tests, "run for
Tim2, Tim3, Tim4", ran one model three times.

Sources: TIM-006-counter-width: CNT, ARR, and CCR1..CCR4 are 32 bits wide in all three instances, "with the same
register file and behavior" [RM0456 r7 §55.3 Table 556 p.2236; SVD TIM3 and TIM4 `derivedFrom` TIM2]. The model is
`Tim::default()`, a description without parameters (`crates/sim-periph-stm32/src/tim.rs`), so no L3 stimulus can
tell the instances apart. What does tell them apart, the windows, the NVIC lines 45/46/47, and the GPDMA1 requests
60/65/71 (TIM-001-register-windows, TIM-002-interrupt-lines, TIM-003-update-dma-requests), is board wiring, tested
by `tim_001_bases`, `tim_002_irq_numbers`, and `tim_003_dma_mapping` in `crates/sim-board-stm32u585/tests/tim_dma.rs`.

Decision: the move stands. Each fixture call keeps its meaning: privileged word accesses (`Harness::read` and
`write` are `Size::Word` with `Attrs::PRIVILEGED`), `bus_clock` at 4 MHz, `kernel_clock` driven at t = 0, `irq` as the
history of `event(Event::Update)`, `upd_dma` as the history of the partner's request, and `dack` as one `Ack`
pushed on the partner's output, which the TIM takes noted (`DV3-ack-noted`). The instance parameter goes: `Fx::of`
and `Fx::unclocked` are removed, `Fx::new` and `Fx::with_clock` build the one model, and the (x3) tests
`tim_001_instances`, `tim_002_irq_output`, and `tim_006_widths` run once; `tim_025_multitimer` keeps three
harnesses, each a `Tim::default()`. The `Ack` is `Ack::default()`, not a full literal. No expected value or
instant moves.

Old text (tests.md "Fixture"): "tests marked (x3) run for Tim2, Tim3, Tim4."; spec.md "Instances": "one model,
whose constructor parameter (`TimInstance`) selects nothing but the board wiring"; tests.md `tim_025_multitimer`:
"in three harnesses"; `tests/tim/DEFERRED.md`: "checks the storage per instance", "checks the `irq` output per
instance".

New text: "A test marked (x3) states its requirement for TIM2, TIM3, and TIM4: the three are one model without
parameters, with the same register file and behavior (TIM-006-counter-width), so the test runs once on
`Tim::default()`; what tells the instances apart (base, interrupt line, GPDMA1 request) is the board's wiring,
tested by the `[machine]` tests."; "one model without parameters (`Tim::default()`); only the board wiring (base,
IRQ, GPDMA request line) tells them apart"; "each a `Tim::default()` in a harness of its own"; "checks the storage
of the one model", "checks the `irq` output of the one model".

## The tim_025_multitimer row (2026-11-16)
Question (PR-06 6): tests.md marks `tim_025_multitimer` (x3), but by the fixture's rule an (x3) test runs once on
`Tim::default()`, while this test runs three harnesses with three periods; the row also passes 120 columns, and the
test's comment names a "bench".

Decision: the row loses the (x3) mark, since the test is one test of three models, not one test stated for three
instances. Its expected values and instants stay; the test's code stays, and its comment names the three harnesses.

Old text: "tim_025_multitimer (x3)[A+B]: TIM2 `run(39, ..)`, TIM3 `run(99, ..)`, TIM4 `run(249, ..)`, each a
`Tim::default()` in a harness of its own, on one time axis, ... one instance's edges do not move when another runs."

New text: "tim_025_multitimer [A+B]: three harnesses, each a `Tim::default()` standing for TIM2, TIM3, and TIM4, run
`run(39, ..)`, `run(99, ..)`, and `run(249, ..)` on one time axis, ... one model's edges do not move when another
runs."

Source: TIM-025-overflow-period and "The fixture on Harness and the (x3) tests" above.

## The RCC's gate in place of `bus_clock` (2026-11-20)
Question (part 4.13b2): the model's own bus-clock gate (`#[bus_clock(GATE_OFF)]` on the `bus_clock` input) is gone;
the RCC's gate, memory access middleware in front of each TIM (`rcc.tim2_bus()`..`rcc.tim4_bus()`), answers while the
line is off (RCC-119-gated-access-answer; specs/architecture/memory-access.md), and the APB1 bus sits behind
`ApbBridge`'s middleware, not in a segment with the bridge as an element. The TIM's `bus_clock` input gated only its
window, so it goes. What do TIM-070, TIM-071, the Ports, and the fixture say now?
- Decision: TIM-070 and TIM-071 keep their IDs, intent, and tests (`tim_070_board`, `tim_071_bus_off` in
  `crates/sim-board-stm32u585/tests/tim_dma.rs`, unchanged); they name the gate instead of the input. Source: RM0456
  r7 §11.4.24 p.503; §2.1.12 p.133 (the bridge); RCC decisions "The gate in place of the bus-clock inputs".
- Old text of TIM-070: "The U585 board shall map TIM2/TIM3/TIM4 inside the APB1 segment (`ApbBridge`), connect
  `bus_clock` to `tim2_pclk..tim4_pclk`, `kernel_clock` to ...". New: "The U585 board shall map TIM2/TIM3/TIM4 on
  the APB1 bus behind the AHB-to-APB bridge (`ApbBridge`), each behind the RCC's gate of its enable bit
  (`rcc.tim2_bus()`..`rcc.tim4_bus()`, the lines `tim2_pclk..tim4_pclk`), connect `kernel_clock` to ..." (the rest
  unchanged).
- Old text of TIM-071: "While the TIM's bus clock line is off (including the two cycles of
  RCC-051-clock-enable-latency), the TIM shall return 0 to bus reads and ignore writes, without a trace warning."
  New: "While the TIM's bus clock line `timN_pclk` is off (including the two cycles of RCC-051-clock-enable-latency),
  a bus read of the TIM shall return 0 and a bus write shall leave it unchanged, without a trace warning; the RCC's
  gate in front of the TIM answers such an access (RCC-054-board-clock-wiring, RCC-119-gated-access-answer)."
- Also changed: the Ports table and the input sampling table lose the `bus_clock` rows; P8 names the bridge's
  middleware and says the L3 tests make word accesses only (the old "the harness runs with the same bus element" was
  not so: `Harness::of(Tim::default())` has no bridge); the fixture line drops "`bus_clock` at 4 MHz";
  `tests/tim/DEFERRED.md` (`tim_070_board`, `tim_071_bus_off`). The protected `tests/tim/fixture.rs` drops the handle
  and its `h.clock(..)`; no assertion changes (every TIM register stayed reachable with the clock on before, and is
  without a gate now).
