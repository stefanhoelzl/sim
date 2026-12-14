# Connections: signals between models

Status: planning, the concept of the [connections milestone](README.md), agreed with the human in an interview
(2026-12-09), narrowed by the human to internal connections (2026-12-13), not measured. Hardware facts:
[signals.md](../../hardware/stm32u585/ref/signals.md). External connections:
[external-connections.md](external-connections.md).

Models interact in two ways. A model answers the bus through its view ([views.md](../memory-access/views.md)); and a
model produces a signal that other models consume: the RCC's clocks, a peripheral's interrupt line into the NVIC, a
timer's trigger into another timer. This concept is the second way, between the models of one chip, with the timed
events of the models that consume signals: a model that consumes a clock wakes at an instant it computes from it. A
signal has one of three value types: `Level` (interrupt lines, enables, resets), `Pulses` (a trigger's pulses, as a
running count), and `Clock` (`sim::time`'s anchored clock). The core is a model like every other: it consumes its clock
and produces and consumes signals as any model does ([The core](#the-core)).

```text
 producer's operation at t ──► its output's value changes ──► change: t, value before, value after
                                                                   │ the chip's const connections
                                                                   ▼
                                          each consumer's reaction at t, with its target's View
```

## How the hardware carries a signal
- A digital connection is a wire of levels. A frame, a pulse, and a DMA handshake are sequences of levels over time;
  "state" and "event" are abstractions over them, not kinds of wire.
- The producer's output changes at an edge of the producer's clock: a flop, or logic over flops (an interrupt line is
  the OR of flags and their enables, in the flag's cycle, [timing convention](../../hardware/stm32u585/ref/timing-convention.md)
  rule 2).
- The wire adds no time. Logic on it (an OR, a mux, a divider) settles within the cycle.
- The consumer sees the level at its next clock edge, and through a synchronizer of its own across asynchronous clock
  domains. A pulse with no edge of the consumer's clock inside it isn't seen (the NVIC; a timer's trigger lasts at least
  2 destination cycles, [signals.md](../../hardware/stm32u585/ref/signals.md)).
- So latency is the producer's and the consumer's, never the wire's: every delay RM0456 states is a producer's register
  or a consumer's synchronizer. Most are unstated; each becomes a model decision under the timing convention or a
  capture on hardware ([capture queue](../../hardware/capture-queue.md)).

## Signals
- **A signal is a value that changes at instants**, not a waveform known ahead. Its value types are `Level`,
  `Pulses`, and `Clock`. A trigger is `Pulses`, a running count whose change carries the pulses that came, since a
  pulse as a `Level` set and cleared within one operation is no change (`FAILED_APPROACHES.md`, "Interest keyed on
  'line disabled' loses pulses").
- **A producer sets its output's value** during one of its operations: a bus callback, its own wake-up, or its
  reaction to a change of an input. The operation's instant is the change's instant. A value equal to the current one
  is no change, so a loop of models ends where nothing changes.
- **The one event is a change:** its instant, the value before, and the value after. The framework delivers it at that
  instant to each consumer's reaction, which gets its target's `View`, so that it can update its register bytes (the
  human, 2026-12-13). A delivery allocates nothing.
- **The changes of one instant go in waves**, breadth first: a wave commits the change of every input it reaches
  before any reaction runs, so each input takes the value its producer's operation ended with; the reactions then run,
  and the outputs they set make the next wave, until a wave changes no input (`FAILED_APPROACHES.md`, "A commit phase
  that goes slot by slot"). The order of the chip's connections changes no result, loops included
  ([signals.md](signals.md#how-it-works)).
- **A consumer subscribes to events:** on change of an input (feature 4), and at edge n or every k edges of a clock it
  consumes (feature 5, through the agenda, [Timed events](#timed-events-and-the-core)). A consumer wakes only for an
  event it subscribed to, or for something of its own that falls due. A timer doesn't wake per edge of its clock: it
  computes its overflow's instant from the clock's value.
- **What a reaction per change costs is measured, not assumed.** `FAILED_APPROACHES.md` ("Waking a noted input's model
  for every change") records +32.7 % on s3_timdma for waking a model for every change in an entry of its own; its tag
  `[legacy]` says it belongs to legacy's mechanism (an entry of legacy's instant machinery per change), which the
  rebuild doesn't have, so its number doesn't carry over. Feature 5 measures a reaction per change, a direct call
  through the const wiring, against the alternative that entry names (the change only updates the consumer's state and
  its slot; the work runs when the slot falls due) on the study's kernels, and the human decides on the numbers.
- **A sample at instant t sees the value just before t**, as a flop samples the value from before its edge; a change
  at t is seen from after t. So the order in which models run at one instant changes no result; a cascade through
  samples takes a cycle per stage, as in hardware.
- **The time arithmetic is only in `sim::time`:** every conversion between instants, edges, and periods is a function
  of `sim::time`, tested exhaustively, and no model computes one itself. Why: legacy's clock bugs were in time
  arithmetic spread over its models (R40.1, "all evaluation of time in one reviewed place").
- **A level signal is not a timeline of a model's state.** `FAILED_APPROACHES.md` ("Timeline forms for discrete
  state", R43) dropped `Step`, `Flag`, `Latch`, and `Delayed` for a model's discrete state: such state is fields. A
  signal is the interface between two models, not a model's state; a level is a value with a change, as R43 asks.

### Clocks
- A clock's value is `sim::time`'s anchored clock (feature 3): a rational period (an exact ratio of picoseconds) and
  an anchor (the instant of one edge). Its future edges are known ahead through its value; its edges are never events,
  only a change of the clock is (a switch of source, a new divider, a new period).
- Edge n falls exactly at anchor + n x period, and is at its instant: that value rounded up to a picosecond, once,
  the same on every host. Every comparison of an instant with an edge compares instants, on one integer time line: a
  sample at t sees the edges whose instants lie before t, the bench rule counts those at or before t, and a run ends
  at the first edge whose instant is at or after t, so an edge's instant leads back to the edge. Nothing scheduled on
  an edge happens before it has fallen, and no comparison is off by more than a picosecond ([clocks.md](clocks.md)).
- A divider's edges are every k-th edge of its source, from a phase on its source's grid, so a derived clock keeps its
  source's phase; a mux selects clocks that keep running, anchored, while unselected (legacy: an unanchored mux
  restarted HSI16's grid, `FAILED_APPROACHES.md`, "Time and clocks").
- The constants of a conversion are computed once per change of the clock, not per conversion (legacy: a u128
  division per conversion).
- This lifts the whole-picosecond limit of `sim::time::Clock` (48 MHz, 120 MHz; backlog `A-clock-definitions`).
- Gating, a clock's edges stopped while its gate is off, is out of the milestone
  ([external-connections.md](external-connections.md#gating)).

### Analog
Out of the milestone (the human, 2026-12-11 and 2026-12-13): `sigbench`'s converter holds its input inside its model.
The design of analog signals is in [external-connections.md](external-connections.md#analog).

## Conversions
Out of the milestone (the human, 2026-12-11 and 2026-12-13): an output connects only to an input of its own value type.
The design of `SignalDecoder` is in [external-connections.md](external-connections.md#conversions).

## Wiring
- The connections are const data of the `Chip` type, as its targets are: every connection is known to the compiler,
  and nothing is wired at run time.
- A connection joins an output to an input of the same value type; a connection of two value types doesn't compile.
- A signal has one producer and any number of consumers.
- Fan-in is a model: an OR model, or the consumer's logic over several inputs. Inside a chip, several sources reach one
  line only through logic; wired nets (open drain, I2C) are a board's
  ([external-connections.md](external-connections.md#boards-and-wired-nets)).
- A route firmware selects (the EXTI's line mux, a GPIO's alternate function, an ADC's channel) is a model's own mux,
  not a change of the wiring.

## Timed events and the core
```text
 agenda: one slot per model ──min──► the core's run ends at the head ──► the due models wake, at their instant
                    ▲                                                            │
                    └──── a model callback during the run moved a slot ◄─────────┘ changes, new instants
```
- **The agenda:** one per chip, one slot per model, holding the model's next wake-up instant. The model merges its own
  timers and handles everything due when it wakes (legacy: the order of a model's own timers then doesn't matter). Its
  shape is const, from a list of the chip's models that the `Chip` type gains beside `TARGETS`; its slots are run-time
  state. No allocation and no scan per run.
- **Timed filters:** a consumer of a clock subscribes at edge n, or every k edges, of that clock. The framework computes
  the edge's instant from the clock's value through `sim::time` and holds it in the consumer's slot; a change of the
  clock recomputes it. Feature 5's note names how a filter counts its edges across a change of its clock.
- **Where it lives:** beside the chip's state, so that a callback reaches it through the handle the bus passes with an
  access, as it passes the `View`. Feature 5's note names the `Chip` item, the handle, and the structure that keeps the
  minimum (a scan over the slots against a tournament tree over them) with its measured cost per update, the move to a
  later instant included (`FAILED_APPROACHES.md`: a scan per deadline cost +2.9 k host instructions per interrupt).
- **The run:** the core's budget ends at the agenda's head; the due models wake between runs, at their exact instant.
- **During a run:** only an access that runs a model's callback can move a slot or change a signal, since plain bytes
  run no model code. So the check whether the run's end moved earlier sits on that path alone, and the run then ends at
  the instruction boundary the new end gives (backlog `A-access-reports-change`).
- **Leaving a block in the middle** has no mechanism yet: the exit for changed code patches code, which the exceptions
  milestone rules out for a stop; the stepping version is entered only at a block's start; and memory-access's patched
  exit can't be reused (backlog `A-access-reports-change`). Every access of `membench-registers` runs a callback, so the
  2 % target rests on this check's cost. Feature 5 spikes the mechanism before its note, measures it on
  `membench-registers`, names the exit it reuses or adds, and the check compiles out for a chip with no slot.
- **Order at one instant:** the models due at instant t wake before the core's accesses at t, so a model event at t
  is visible to an access at t, as `sigbench`'s rule asks. A run ends before the first instruction that starts at or
  after the agenda's head, the due models wake, and the core runs on; before any callback at t, the bus wakes every
  model due at or before t, which covers an `LDM`, `STM`, or split access whose earlier access moved the head (the
  human, 2026-12-13, on feature 5's design read; until then the core's accesses at t came first, with a callback
  bringing its own model up to the access's instant). The loop can't spin: a run starts only after every model due at
  the core's now has woken, and a wake-up at t sets its model's next wake-up after t (`FAILED_APPROACHES.md`: a step
  visible at its own instant made legacy's run loop spin, where the core's accesses at t came first). Feature 5 tests
  that no result changes with where runs split, at every boundary.

## The core
The core is a model like every other: a producer and a consumer of signals, with an agenda slot.
- It consumes its clock as a `Clock` signal: a change of it during a run ends the run at the next instruction
  boundary, through the same check as any callback (the exceptions milestone: an access that changes the clock ends
  the run). Its time is a count of edges of its anchored clock, not cycles at one constant clock.
- Its run's `Budget` carries the core's clock numbered from the run's first cycle, with no start of its own, so
  that an access's instant is the clock's edge of its cycle, rounded up once (feature 3; changes of the run interface
  agreed by the human, 2026-12-09 and 2026-12-10).
- It produces signals as any model (sleep state, an event output).
- **Interrupt lines are inputs of the core model.** Its interrupt controller (the NVIC on its PPB) is part of the core
  model, called synchronously, never a model of its own joined to the core by signals: the core's exception sequences
  (return, deactivation, the tail-chain check, late arrival, escalation) read and change the controller's state several
  times within one step, which a signal seen after its change can't serve (`FAILED_APPROACHES.md`, "Splitting the
  core's exception state into peripherals"). So the framework adds nothing for interrupts beyond connections: a change
  of a core input ends a run at the next instruction boundary and wakes a sleeping core; how the core latches a line,
  prioritizes, and preempts is the core model's (backlog `A-nvic-scb-systick`).
- **The event input** (Armv8-M's RXEV, which the EXTI drives on the U585) is a core input as well: a change sets the
  event register and wakes a `WFE`, with no interrupt controller. It isn't built in this milestone: the study found
  no firmware that sleeps on it without an interrupt ([signal-report.md](signal-report.md#the-event-input)); it comes
  with `A-nvic-scb-systick`, as do interrupt lines as core inputs and a sleeping core's wake.
- The loop "run the core to the agenda's head, wake the due models, run again" replaces `CortexM::run_until`; feature
  5's note names its owner.

## Host and tests
- Host code and tests set a signal's value only between runs, as a change at the current instant, the core's now,
  never ahead of it, and read any signal's value and the agenda's head at any time.
- A trace of a signal's changes is a later debugging feature that costs nothing while off.

## Cost
- What takes no part costs nothing: the 59 benchmarks use no signal and stay within 2 %.
- A change costs per consumer; a wake-up costs per due model; the check on the callback path costs per callback. The
  benchmarks of the [milestone](README.md#benchmarks) measure each in host instructions.

## Out of scope
External connections, to a later milestone (backlog `A-external-connections`, design in
[external-connections.md](external-connections.md)): pins, lines between chips, UART TX and RX, edge lists published
ahead, revisions, decoders (`SignalDecoder`), analog signals, and gating. Also out: boards, wired nets and their
resolution; the pad's analog model; the trace of changes; any STM32U585 or Cortex-M model (the NVIC, SysTick, the
RCC, a timer, a USART, an ADC).

## Decisions
The human's, 2026-12-09, in the interview:
- The mechanism only, generic over the value type and proven on bench models. Why: no real peripheral exists yet.
  Since 2026-12-13, two value types, `Level` and `Clock`, and since feature 4's design read, `Pulses` as well.
- A connection is a waveform known ahead, revised from an instant. Why: a consumer wakes only for a change or for its
  own due instant, not per edge or per clock cycle. Replaced (2026-12-13) by a value that changes at instants, with
  the change as the one event; the waveform's design moved to
  [external-connections.md](external-connections.md#waveforms-known-ahead).
- Latency is the producer's and the consumer's; the wire adds none. Why: so the hardware does it, and every stated
  delay of RM0456 sits there.
- A sample at an edge's instant sees the value before it. Why: as a flop; no order among models at one instant.
- `SignalDecoder<F, T>` is the one conversion, static in the wiring or owned by the consumer. Why: one mechanism; a
  run-time decoder keeps its configuration and decode state, and its reconfiguration is the revision's instant. Not
  built in this milestone (2026-12-11). Why: a smaller first milestone; a consumer decodes its input itself meanwhile.
  Moved out of the milestone with the external connections (2026-12-13).
- No frame-level signal type. Why: a replayed capture has only levels. Moved out of the milestone with the external
  connections (2026-12-13).
- Analog values are integer microvolts. Why: every host gives the same result. Not built in this milestone
  (2026-12-11). Why: a smaller first milestone; K4's converter holds its input itself. Moved out of the milestone with
  the external connections (2026-12-13).
- Clocks have a rational period and an anchor. Why: exact derived clocks that keep their source's phase.
- An edge is at its instant, its exact value rounded up, and every comparison is between instants (2026-12-11,
  feature 3, in place of 2026-12-10's exact comparisons). Why: one integer time line, whose functions agree with each
  other; nothing scheduled on an edge happens before it has fallen, and the error is under a picosecond.
- Gating stays design in this milestone (2026-12-10, feature 3). Why: no kernel gates a clock's edges; a timer whose
  clock-enable bit is clear keeps counting. Moved out of the milestone with the external connections (2026-12-13).
- Waveform forms are open; the time arithmetic is only in `sim::time`. Why: R40.1's reason that remains. Replaced
  (2026-12-13): a signal has no forms, only a value; the time arithmetic stays only in `sim::time`.
- The wiring is const data of the `Chip`; one producer per signal; fan-in is a model. Why: as the targets; a chip
  combines sources only through logic.
- One agenda per chip, one slot per model; the run ends at its head; only a callback can move it during a run. Why: no
  allocation, no scan, and no check on plain accesses.
- Host code drives signals between runs and observes them at any time. Since 2026-12-13, it sets a value, as a change.
- The timed events are part of this concept. Why: signals are their main source.

The human's, 2026-12-09, from the milestone read:
- The core is a model like every other, a producer and a consumer. Why: one mechanism for every model.
- Interrupts need no framework interface: the controller is part of the core model, and the lines are core inputs on
  connections. Why: the core and its controller can't be split by signals; the rest is the core model's logic.
- Interrupt-driven kernels wait for the NVIC (`A-irqbench-kernels`); this milestone proves a signal into the core with
  the event input, if firmware has the pattern. Why: a minimal NVIC would make this the NVIC's milestone.
- `Budget`'s start is an edge of the anchored clock; since 2026-12-10, the clock numbered from the run's first cycle,
  no `start`. Why: a rational period rounds once, from the anchor.
- Only the forms and decoders the agreed kernels use are built; the rest stays design. Why: no mechanism without a
  user in the milestone. Replaced (2026-12-13) by the narrowing to internal connections, which builds no forms and no
  decoders.

The human's, 2026-12-13:
- Internal connections only: signals between the models of one chip, of two value types, `Level` (interrupt lines,
  enables, resets, timer triggers) and `Clock` (`sim::time`'s anchored clock). External connections (pins, lines
  between chips, UART TX and RX), edge lists published ahead, revisions, decoders, analog signals, and gating go to a
  later milestone (`A-external-connections`), their design kept in
  [external-connections.md](external-connections.md). Why: external connections, a UART line
  among them, are a concern of their own, handled separately; a smaller milestone keeps the chip's own lines and clocks.
- A signal is a value that changes at instants. A producer sets its output's value during one of its operations; the
  one event is a change, with its instant, the value before, and the value after. Why: for levels and clocks a change
  event says all a revision would; revisions only served lines published ahead, which are external.
- The framework delivers a change at its instant to each consumer's reaction, which gets its target's `View`. Why: a
  consumer updates its register bytes, which firmware reads without a callback.
- The chip's connections are const data, type-checked, and a delivery allocates nothing. Why: every connection is
  known to the compiler; the coding guidelines' "No allocation on a hot path", and changes run inside callbacks.
- A clock's future edges are known ahead through its value; its edges are never events, only a change of the clock is.
  Why: a consumer computes its instants from the value, so a clock costs nothing per edge.
- Consumers subscribe to events: on change (feature 4), and at edge n or every k edges of a clock (feature 5, through
  the agenda). Why: a consumer wakes only for what it asked for.

The human's, 2026-12-13, on feature 4's design read ([signals.md](signals.md#decisions)):
- A third value type, `Pulses`, a running count of a trigger's pulses, whose change carries how many came. Why: a
  one-cycle pulse as a `Level` set and cleared in one operation is no change, and a pulse would be lost.
- Host code changes a value at the core's current instant only. Why: an input keeps only its last change, so a drive
  ahead of the current instant loses the changes before it.
- The changes of one instant go in breadth-first waves, each committing all its changes before any reaction runs, in
  place of depth-first cascades. Why: `FAILED_APPROACHES.md`, "A commit phase that goes slot by slot"; the order of
  the connections then changes no result, loops included.
