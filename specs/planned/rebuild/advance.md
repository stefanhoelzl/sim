# Advance: how model state moves through time

Status: draft, round 2 of the overall design review (review/synthesis.md root causes B, C, D, F, and build-on-paper
holes 2 to 7, 11 to 14), not agreed, not measured as a whole. One mechanism for deferred work, for the delivery of a
model's outputs to its consumers, and for what ends a run. Built on dependencies.md (the operation record, sources,
dependents), model-api.md (triggers, inputs, streams, transfers), now.md, facts/lessons.md ("Time", "Clocks", "DMA
and transfers"), and the mmio, irq, and DMA spikes.

## The concept
A model's state at an instant t follows from its state before, the operations that reached it, and the triggers
that rose. The framework keeps every model somewhere in the past and brings it to an instant only when something
needs its state there. One operation does that:

```text
 advance(M, to): bring model M to instant `to`
   1. pull: deliver every input of M whose delivered value ends at or before `to` (its producer advances first)
   2. run every trigger of M due before `to` in (instant, declaration, index) order, each at its own instant;
      the transfers M masters run their steps due before `to` in the same order (model-api.md "Transfers")
   3. M is now at `to`; what is due exactly at `to` waits for the order rule below
```

Who calls it: an access by any master at its instant; the agenda, when the core needs something by an instant; a
consumer's pull of one of M's outputs; the framework itself after a handler, for the cascade at one instant. Nothing
else runs model code later than its cause.

`advance(M, t1); advance(M, t2)` equals `advance(M, t2)` for every t1 ≤ t2, so the framework may call it as late as it
likes. This is the lessons' rule written as structure: a lazy advance runs everything due, no model work depends on
where blocks end, every observable position depends on the instant.

## Order within one instant
The accepted TIM and GPDMA specs fix it (R40 item 2, restating R38 Q3): every instant has three phases, and a
position is `Ord = instant << 2 | phase` (core spike, spikes/core.md):
- **phase 0, writes:** every master's writes at the instant, in master-port order (a transfer beat is a write of its
  master, after the CPU's write of the same instant); a write at an instant keeps the event of that instant (a clear
  at `t_w` doesn't remove an overflow due at `t_w`; a `CNT` write at an overflow keeps that overflow);
- **phase 1, what is due:** the triggers and transfer steps due at the instant, a master's triggers after its beats;
- **phase 2, reads:** every read and its read effect, which see phases 0 and 1.

A mark (`Flag`, an acknowledge) is an `Ord`. Checked by spec self-checks (SysTick COUNTFLAG, TIM-053, TIM-029); a
swapped phase order fails all three (core spike).
- **The cascade:** a handler at t that makes another trigger due at t (or its own fall and rise again) runs it right
  after, in declaration order. A cascade has a bound, `cascade-bounded` below; a breach is a bug of the model, and
  the framework reports it as one.
- **Several masters at one instant:** in the fixed order of their master ports in the machine description.
- **Across models:** a delivery lands at the consumer's visible instant (the consumer's input declares it: the same
  instant for a wire, one receiver cycle later for a synchronized pin); the framework adds no synchronizer the spec
  doesn't have (lesson).

## Triggers
A trigger is a `#[when]` of the model (model-api.md): a one-shot crossing, given as a timeless view, and a handler.
- **Armed state:** each trigger (each element of an indexed trigger) has an armed bit. It fires when its crossing
  rises while armed; firing disarms it; the crossing falling re-arms it. The armed bits are model state: they are in
  the snapshot, so a restore at an instant where a rise was due but its handler hadn't run gives the same run as one
  run (the snapshot oracle).
- **The pending set** is derived data: per armed trigger, the instant of its next rise, from the crossing's
  `next_rise_after`, which every one-shot crossing type gives exactly (no stepping through reported changes; review
  build-on-paper 14). It isn't in the snapshot; a restore rebuilds it from the views and the armed bits.
- **Staying current:** a trigger's crossing view records its reads like any view (dependencies.md). When one of them
  changes, the view runs again at the end of that operation and the rise moves or vanishes. No handler plans or
  cancels.
- **Indexed triggers:** `#[when(for c in Channel: ...)]` has one armed bit and one pending entry per element, and the
  handler gets the index. An OR over elements would lose a rise while another element holds (review
  build-on-paper 6).

## Served values end where a trigger can change them
A served value read fields that a pending trigger's handler may write before the value's own end. Writers declare
nothing (lesson): `#[model]` derives each handler's may-write set from its body (R40 item 11, dependencies.md), and a
served value is capped at the next pending trigger whose may-write set meets the fields it read, and at the
delivered end of every input it read. A trigger moving earlier notifies only the values that recorded it. This
replaces the model-wide cap that the DMA spike measured and rejected (+450 to +810 Ir per write) and the cap by the
handler's last write, which the core spike showed fails (spikes/core.md, phase 21).

## Taking in a timeline's arrivals once per operation
A timeline with internal arrivals (a FIFO filled by a source whose items are a function of time) is normalized once
at the start of each operation of its model, before model code runs; the normalization changes no timeline, so its
masks are dropped. Views and effects then see no pending arrivals. Timeline types keep their next change as an
instant, so the check is one compare, and a take-in steps per item with one division only to skip dropped items
(core spike follow-up: D 467 to 341 Ir; catch-up flat in the gap).

## Outputs, inputs, and delivery
An output is a view of its model (an interrupt line, a request, a pin, a wire): it returns a value or a timeline. An
input of a consumer holds what its producer's output last delivered: the timeline, and the instant it is valid until
(a trigger cap of the producer, or never). One mechanism for every consumer:
- **Delivery:** when a producer's output view runs again (one of its reads changed, or its cap passed) and its
  result differs, the framework writes each connected input at the end of the producer's operation. The input is a
  source (dependencies.md): what the consumer derived from it expires. A timeline-valued output (a PWM pin, a pulse
  train, a level that rises at a known instant) is delivered once; its edges are inside the timeline, so a consumer
  derives from it (an `EdgeCount`, its `rose_since`) without a delivery per edge. An output declared as a register field
  (a pin) is delivered from the write mask, with no view and no registration; unconnected outputs cost nothing (core
  spike follow-up: E 161 unconnected, about 85 per changed connected pin).
- **Into a lagging consumer:** a consumer behind the delivery's instant is first advanced to just before it; the
  input then holds the new value from the delivery's instant on, with the old segment's edges folded in by phase
  (core spike; the case of a request into a lazy DMA whose enable firmware clears passes against the eager
  reference).
- **Pull:** a delivered input that ends at or before the position a consumer is advanced to is pulled: the producer
  advances and its output view runs, forced. Each model keeps a tournament tree over its trigger elements, input
  ends, stream heads, and its master's next beat, so an advance with nothing due costs two compares (core spike: 7
  Ir), not a loop over its inputs (GPDMA has 126 request inputs).
- **Streams:** an item output (a received symbol) delivers items with data, in order, at their instants, into an
  8-item queue at the consumer; sends are staged in the producer's operation and delivered at its end, a model
  sending at most 8 items per operation (a bound of the stream type); a full queue advances the consumer through its head
  between operations, so operations never nest; consumers pull their stream
  producers; a consumer's served words are capped at the producer's next send; items in flight are model state (in
  the snapshot). A consumer's `#[when(self.rx.item())]` handler gets each item as an argument (model-api.md "Ports").
  Acknowledges are marks, not items (R40 item 12).

## What ends a run: the agenda
The core runs ahead of every other model. Only what the core observes without accessing a model can end a run early,
and that is the core's own business: its interrupt and reset lines, its event input, and the host's attachments (an
attached pin, a console). So the agenda is a tournament tree keyed by interrupt line (core spike: 77 Ir to move a
key among 128 leaves) holding:
- per line in which the core has interest (dependencies.md "Interest": every line not pending-and-inactive), its
  delivered rise, else the end of its delivery (the tightly coupled interrupt controller is
  part of the core, R38; CPSIE and `MSR BASEPRI` end the run, and the run loop processes the due keys);
- the core's event input (`rxev`) and reset lines, the same way;
- host attachments: a pin written by an operation is delivered when it changes and needs no key; an output a trigger
  drives (the last USART byte before WFI) gives its producer's pending work as a key (the minimum of its tree: its next trigger, or its master's next
  beat for a DMA-fed transmitter) while the host is attached;
- the caps of compiled units that baked a field (below);
- a transfer step that writes a translated code page (model-api.md "Transfers").

The run's deadline is the agenda's minimum (now.md). At an agenda instant the machine advances what the key names and
the core acts; a key that turns out to change nothing costs a run end, never a wrong result. No other model's trigger
is on the agenda: a timer wrapping with its interrupt off, a FIFO filling while firmware polls, a frame nobody waits
for, run at the next access to their model.

## Configuration that compiled code baked
A compiled unit that baked a field of model M (a clock gate, wait states, an MPU region) must not run past a pending
trigger of M that may write that field (a gate that opens two bus cycles after its write: RCC-051; review
build-on-paper 7). The unit registers on M's next pending trigger whose may-write set holds the field (the cap rule
above, applied to the unit); while such a unit is installed, that trigger's instant is an agenda key. Configuration changes
are rare, so the key is rare.

## Order and determinism
- Within a model and one instant: the order rule above; declaration order, then index.
- Across models: deliveries at visible instants; a model advances only to instants at or before the machine's now;
  the machine's now never runs ahead of an agenda instant.
- Pulls recurse along the connection graph. A loop of same-instant connections (a handshake) is broken by the
  producer's own order rule: the producer is advanced only to before the instant, and the same-instant part runs in
  the producer's operation, once. The recursion is bounded by the number of models.

## The interrupt path through it (core spike: T 4.5 k, C 5.4 k, 3 run ends; fail 7 k, R40)
A timer interrupt with its line enabled: the update flag derives from the counter's wraps since a mark, and the line view returns "rises at
the next wrap"; delivered once to the core's line input, the core's interrupt trigger has its rise at that wrap, which
is an agenda key. The run ends there (one run end); the core takes the exception inside the run in Rust pseudocode
(irq spike, R38). The ISR's store to `SR` is an access: the timer advances (one compare), the write, the notification
of the served `SR` word and the line view; the line view runs again and delivers "low, rises at the next wrap". One
run end, one advance per touched model, two view runs and two heap updates per interrupt; paper estimate 5 to 7 k
before a compiled entry and return, to measure in the framework-core spike (R38 Q1).

## The FIFO pop through it (core spike: 341 Ir; target 350, R41)
Firmware polls `RXNE` with the RX interrupt off: the receive line's items arrive as a stream at the USART, which is
advanced only at the poll's access; `RXNE` is served until the next item's instant (its cap); nothing is on the
agenda, because the core doesn't observe the USART's line. The pop: call site 15, the advance delivering the items due
(a handler each, about 20), the pop, the notifications of `RDR` and `ISR` (about 25 each): about 100 Ir, no run end;
to measure in the framework-core spike.

## Mechanisms
| Concept | Mechanism | Replaces |
|---|---|---|
| deferred work | `#[when]` triggers with armed bits, run by `advance` | scheduled events, catch-up, posted effects |
| order within one instant | three phases, `Ord = instant << 2 \| phase` | per-mechanism rules, "strictly after" |
| delivery between models | outputs delivered to read-only inputs, timelines with their end, field outputs for pins, pulls | sampled and pushed inputs, interest bits |
| streams | bounded queues at the consumer, items as handler arguments | legacy stream outputs |
| what ends a run | the agenda: a tournament tree keyed by interrupt line, plus baked-unit caps | the device scan, `Board::next_event` |
| a model's pending work | a per-model tournament tree (triggers, input ends, stream heads, the master's next beat) | the pending set as a sorted list |
| interest | a consumer declares it; the core's interest in a line is off only while it is pending and inactive (dependencies.md "Interest") | observed bits |

## Types
| Invariant | Type |
|---|---|
| only the framework advances a model | `advance` is a method of the framework's model slot; a handler runs only from it |
| operations don't nest | an operation borrows the machine's one `OpToken` (dependencies.md) |
| deferred work is declared | the only causes of a handler are `#[write]`, `#[read_effect]`, and `#[when]` (model-api.md) |
| a trigger fires once per rise | the armed bit, model state, written only by the framework |
| a recurring trigger can't be written | `#[when]` takes a `Crossing`; an input's crossing re-arms only after the handler ran (R40 item 7) |
| a position has a phase | `Ord` packs instant and phase; nothing compares bare instants for order |
| derived data isn't stored | the trees and the agenda are rebuilt on restore; items in flight, armed bits, and delivered inputs (a lagging consumer's folded input can't be re-derived) are stored |

## Invariants not enforced by types
- **`cascade-bounded`:** at one instant a model runs at most twice its number of triggers plus 16 items. Why no
  type: a property of a model's handlers. Exit: none. Tests: asserted by the framework in tests; a model that breaches
  it fails its tests.
- **`stream-sends-bounded`:** a model sends at most 8 items on a stream per operation. Why no type: a property of a
  handler's data. Exit: none. Tests: the framework asserts it in tests; a model that breaches it fails its tests.
- **`next-rise-exact`:** a crossing's `next_rise_after` is exact. Why no type: numeric. Exit: none. Tests: each
  crossing's brute-force oracle.

## Costs (measured in the framework-core spike, spikes/core.md)
- `advance` with nothing due: 7 Ir (target 5); a view re-run with an unchanged read set: 74 Ir (target 60); a key
  move in the agenda: 77 Ir for 128 leaves;
- one hash across 22 configurations (the eager reference among them), 37 spec self-checks; split runs at 1-cycle
  slices and snapshots mid-transfer agree.

## Open
- Whether a consumer may declare an input that never needs delivery between accesses (a pure sample).
- Stream loops (two models sending to each other in one instant) need instant-ordered interleaving: not built.
