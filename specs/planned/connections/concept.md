# Connections: signals between models

Status: planning, the concept of the [connections milestone](README.md), agreed with the human in an interview
(2026-12-09), not measured. Hardware facts: [signals.md](../../hardware/stm32u585/ref/signals.md).

Models interact in two ways. A model answers the bus through its view ([views.md](../memory-access/views.md)); and a
model produces a signal that other models consume: the RCC's clocks, a peripheral's interrupt line into the NVIC, an
analog input of an ADC, later a pin between two chips. This concept is the second way, inside one chip, with the timed
events of the models that consume signals: a model that consumes a clock wakes at an instant it computes from it. The
core is a model like every other: it consumes its clock and produces and consumes signals as any model does
([The core](#the-core)).

```text
 producer ──Signal<T>──► consumer
 a waveform known ahead   evaluates it at its own instants
 revised from an instant  wakes through the chip's agenda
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
- **`Signal<T>`**, for any value type `T`, is a waveform of `T` known ahead: the signal's future as far as its producer
  knows it. A constant level, a periodic clock, a UART frame's edges, a replayed capture, and a ramp are waveforms.
- **A revision** at instant t keeps the waveform before t and replaces it from t on; the consumers get it at t. The
  past never changes, so nothing a consumer acted on is undone. A frame cut short by a TX disable is the old edges up to
  t, then the new level.
- **A consumer wakes** only when a waveform it consumes is revised, or when something of its own falls due on it. A
  timer doesn't wake per edge of its clock: it computes its overflow's instant from the clock's waveform.
- **What a wake on a revision costs is measured, not assumed.** `FAILED_APPROACHES.md` records +32.7 % on s3_timdma
  for "waking a noted input's model for every change in an entry of its own"; its tag `[legacy]` says it belongs to
  legacy's mechanism (an entry of legacy's instant machinery per change), which the rebuild doesn't have, so its number
  doesn't carry over. Feature 5 measures a wake per revision, a direct call through the const wiring, against the
  alternative its fix names (the revision only updates the consumer's state and its slot; the work runs when the slot
  falls due) on the study's kernels, and the human decides on the numbers.
- **A sample at instant t sees the value just before an edge at t**, as a flop samples the value from before its edge.
  So the order in which models run at one instant changes no result, with no commit phase; a cascade through samples
  takes a cycle per stage, as in hardware.
- **Waveform forms are open:** a form is a type that implements the waveform trait of its value type (the value just
  before t, the next change after t). Every conversion between instants, edges, and periods is a function of
  `sim::time`, tested exhaustively, and no form or model computes one itself. Why: the reason legacy closed its forms
  (R40.1, "all evaluation of time in one reviewed place") was the framework's own evaluation in generated code, which
  the rebuild doesn't have; what remains of it is the time arithmetic, where legacy's clock bugs were.
- **A level signal is not a timeline of a model's state.** `FAILED_APPROACHES.md` ("Timeline forms for discrete
  state", R43) dropped `Step`, `Flag`, `Latch`, and `Delayed` for a model's discrete state: such state is fields. A
  signal is the interface between two models, not a model's state; a level's usual waveform is a constant until its
  next revision, which is a field with a change, as R43 asks.
- **No frame-level signal type.** A replayed capture has only levels, so a receiver decodes edges in any case. Known
  ahead, a frame's edges are decoded at once: at the start bit the receiver reads its sample points from the edge list
  and schedules one wake-up, so the cost is per frame, not per edge.

### Clocks
- A clock's waveform is a rational period (an exact ratio of picoseconds) and an anchor (the instant of one edge).
  On and off segments (gating) stay design: no kernel gates a clock's edges, so this milestone doesn't build them.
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

### Analog
Design, not built in this milestone (the human, 2026-12-11): `sigbench`'s converter holds its input inside its model,
as feature 2's C model does; when analog signals are built, this is their design.

- An analog value is an integer voltage in microvolts. Its forms: constant, piecewise linear, and a sample table.
  Why integers: every host computes the same ADC code; a float through libm may differ between hosts.
- The consumer evaluates it at its own instants: an ADC at its sampling instant. Sample and hold, resolution, and the
  conversion's length are the ADC's model.
- Digital and analog on one pin is the pad's model (drive voltages, thresholds, hysteresis), with the board phase.

## Conversions
Design, not built in this milestone (the human, 2026-12-11): here an output connects only to an input of its own value
type, and a consumer that needs another form decodes its input itself, as `sigbench`'s UART receiver decodes its
line's levels. When conversions are built, this is their design.

`SignalDecoder<F, T>` is the one conversion mechanism. An output connects to an input when their value types are equal
or a decoder from the output's to the input's exists; the wiring is const data, so the compiler checks it.
- **Static:** a decoder the chip's wiring creates and configures once, which nothing changes later: UART frames to
  levels, from the source alone; levels to analog, with the pad's voltages. The consumer sees only its own type.
- **At run time:** a decoder the consumer owns, with its configuration and its decode state (the position in a
  frame). The consumer reconfigures it through `&mut` when firmware writes its configuration (a USART's BRR); that call
  is the instant from which the decoded signal is revised. A change needs no detection.
- **Reusable:** a USART, an LPUART, and a logic analyser model each hold a UART decoder of the same type.
- **The target type carries everything the consumer can observe:** a UART symbol carries its data, framing error,
  noise, parity error, and break, so that a baud mismatch gives a framing error, never a clean frame.

## Wiring
- The connections are const data of the `Chip` type, as its targets are: every connection is known to the compiler,
  and nothing is wired at run time.
- A signal has one producer and any number of consumers.
- Fan-in is a model: an OR model, or the consumer's logic over several inputs. Inside a chip, several sources reach one
  line only through logic; wired nets (open drain, I2C) are a board's, later.
- A route firmware selects (the EXTI's line mux, a GPIO's alternate function, an ADC's channel) is a model's own mux,
  not a change of the wiring.

## Timed events and the core
```text
 agenda: one slot per model ──min──► the core's run ends at the head ──► the due models wake, at their instant
                    ▲                                                            │
                    └──── a model callback during the run moved a slot ◄─────────┘ revisions, new instants
```
- **The agenda:** one per chip, one slot per model, holding the model's next wake-up instant. The model merges its own
  timers and handles everything due when it wakes (legacy: the order of a model's own timers then doesn't matter). Its
  shape is const, from a list of the chip's models that the `Chip` type gains beside `TARGETS`; its slots are run-time
  state. No allocation and no scan per run.
- **Where it lives:** beside the chip's state, so that a callback reaches it through the handle the bus passes with an
  access, as it passes the `View`. Feature 5's note names the `Chip` item, the handle, and the structure that keeps the
  minimum (a scan over the slots against a tournament tree over them) with its measured cost per update, the move to a
  later instant included (`FAILED_APPROACHES.md`: a scan per deadline cost +2.9 k host instructions per interrupt).
- **The run:** the core's budget ends at the agenda's head; the due models wake between runs, at their exact instant.
- **During a run:** only an access that runs a model's callback can move a slot or revise a signal, since plain bytes
  run no model code. So the check whether the run's end moved earlier sits on that path alone, and the run then ends at
  the instruction boundary the new end gives (backlog `A-access-reports-change`).
- **Leaving a block in the middle** has no mechanism yet: the exit for changed code patches code, which the exceptions
  milestone rules out for a stop; the stepping version is entered only at a block's start; and memory-access's patched
  exit can't be reused (backlog `A-access-reports-change`). Every access of `membench-registers` runs a callback, so the
  2 % target rests on this check's cost. Feature 5 spikes the mechanism before its note, measures it on
  `membench-registers`, names the exit it reuses or adds, and the check compiles out for a chip with no slot.
- **Order at one instant:** the core's access at instant t comes before the models due at t, which a sample before the
  edge makes consistent: a model's change at t is seen from after t (`FAILED_APPROACHES.md`: a step visible at its own
  instant made the run loop spin). A callback that reaches a model first brings the model up to the access's instant,
  handling everything due before it: a run overshoots its end by its last instruction, and an `LDM` or `STM` makes
  several accesses after a callback moved the head (`FAILED_APPROACHES.md`, "Catch-up from the due instant"). Feature 5
  tests that no result changes with where runs split, at every boundary.

## The core
The core is a model like every other: a producer and a consumer of signals, with an agenda slot.
- It consumes its clock as a `Signal<Clock>`: a revision during a run ends the run at the next instruction boundary,
  through the same check as any callback (the exceptions milestone: an access that changes the clock ends the run). Its
  time is a count of edges of its anchored clock, not cycles at one constant clock.
- Its run's `Budget` carries the core's clock numbered from the run's first cycle, with no start of its own, so
  that an access's instant is the clock's edge of its cycle, rounded up once (feature 3; changes of the run interface
  agreed by the human, 2026-12-09 and 2026-12-10).
- It produces signals as any model (sleep state, an event output).
- **Interrupt lines are inputs of the core model.** Its interrupt controller (the NVIC on its PPB) is part of the core
  model, called synchronously, never a model of its own joined to the core by signals: the core's exception sequences
  (return, deactivation, the tail-chain check, late arrival, escalation) read and change the controller's state several
  times within one step, which a signal seen after its edge can't serve (`FAILED_APPROACHES.md`, "Splitting the core's
  exception state into peripherals"). So the framework adds nothing for interrupts beyond connections: a revision of a
  core input ends a run at the next instruction boundary and wakes a sleeping core; how the core latches a line,
  prioritizes, and preempts is the core model's (backlog `A-nvic-scb-systick`).
- **The event input** (Armv8-M's RXEV, which the EXTI drives on the U585) is a core input as well: a revision sets the
  event register and wakes a `WFE`, with no interrupt controller. It isn't built in this milestone: the study found
  no firmware that sleeps on it without an interrupt ([signal-report.md](signal-report.md#the-event-input)); it comes
  with `A-nvic-scb-systick`, as do interrupt lines as core inputs and a sleeping core's wake.
- The loop "run the core to the agenda's head, wake the due models, run again" replaces `CortexM::run_until`; feature
  5's note names its owner.

## Host and tests
- Host code and tests drive a signal only between runs, as a revision at the current instant, and read any waveform and
  the agenda's head at any time.
- A trace of a signal's revisions is a later debugging feature that costs nothing while off.

## Cost
- What takes no part costs nothing: the 59 benchmarks use no signal and stay within 2 %.
- A revision costs per consumer; a wake-up costs per due model; the check on the callback path costs per callback. The
  benchmarks of the [milestone](README.md#benchmarks) measure each in host instructions.

## Out of scope
Boards, pins between chips, wired nets and their resolution; the pad's analog model; a frame-level shortcut beside the
edges, until a profile asks for it; the trace of revisions; any STM32U585 or Cortex-M model (the NVIC, SysTick, the
RCC, a timer, a USART, an ADC).

## Decisions
The human's, 2026-12-09, in the interview:
- The mechanism only, generic over the value type and proven on bench models. Why: no real peripheral exists yet.
- A connection is a waveform known ahead, revised from an instant. Why: a consumer wakes only for a change or for its
  own due instant, not per edge or per clock cycle.
- Latency is the producer's and the consumer's; the wire adds none. Why: so the hardware does it, and every stated
  delay of RM0456 sits there.
- A sample at an edge's instant sees the value before it. Why: as a flop; no order among models at one instant.
- `SignalDecoder<F, T>` is the one conversion, static in the wiring or owned by the consumer. Why: one mechanism; a
  run-time decoder keeps its configuration and decode state, and its reconfiguration is the revision's instant. Not
  built in this milestone (2026-12-11). Why: a smaller first milestone; a consumer decodes its input itself meanwhile.
- No frame-level signal type. Why: a replayed capture has only levels.
- Analog values are integer microvolts. Why: every host gives the same result. Not built in this milestone
  (2026-12-11). Why: a smaller first milestone; K4's converter holds its input itself.
- Clocks have a rational period and an anchor. Why: exact derived clocks that keep their source's phase.
- An edge is at its instant, its exact value rounded up, and every comparison is between instants (2026-12-11,
  feature 3, in place of 2026-12-10's exact comparisons). Why: one integer time line, whose functions agree with each
  other; nothing scheduled on an edge happens before it has fallen, and the error is under a picosecond.
- Gating stays design in this milestone (2026-12-10, feature 3). Why: no kernel gates a clock's edges; a timer whose
  clock-enable bit is clear keeps counting.
- Waveform forms are open; the time arithmetic is only in `sim::time`. Why: R40.1's reason that remains.
- The wiring is const data of the `Chip`; one producer per signal; fan-in is a model. Why: as the targets; a chip
  combines sources only through logic.
- One agenda per chip, one slot per model; the run ends at its head; only a callback can move it during a run. Why: no
  allocation, no scan, and no check on plain accesses.
- Host code drives signals between runs and observes them at any time.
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
  user in the milestone.
