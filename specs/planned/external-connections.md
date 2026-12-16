# Later: external connections

Status: design, not built: the connections milestone built internal connections only, as the human narrowed it
(2026-12-13; `specs/planned/connections/concept.md` at `7363a2d4d`, "Decisions"); backlog `A-external-connections`.
Internal connections: [signals](../architecture/signals.md). Hardware facts:
[signals.md](../hardware/stm32u585/ref/signals.md).

A connection that leaves one chip's models, or whose future its producer knows ahead, needs more than the change events
of [the internal design](../architecture/signals.md): a pin between two chips, a UART's TX and RX lines, a replayed
capture, an analog input. This file keeps their design as the milestone's concept had it from 2026-12-09 to
2026-12-11: signals as waveforms known ahead with revisions, edge lists published ahead, decoders, analog values, and
gating. The milestone that takes `A-external-connections` reconciles it with the internal design, which a level's and
a clock's change events already serve.

```text
 producer ──Signal<T>──► consumer
 a waveform known ahead   evaluates it at its own instants
 revised from an instant  wakes through the chip's agenda
```

## Waveforms known ahead
- **`Signal<T>`**, for any value type `T`, is a waveform of `T` known ahead: the signal's future as far as its producer
  knows it. A constant level, a periodic clock, a UART frame's edges, a replayed capture, and a ramp are waveforms.
- **A revision** at instant t keeps the waveform before t and replaces it from t on; the consumers get it at t. The
  past never changes, so nothing a consumer acted on is undone. A frame cut short by a TX disable is the old edges up to
  t, then the new level.
- **A consumer wakes** only when a waveform it consumes is revised, or when something of its own falls due on it.
- **Waveform forms are open:** a form is a type that implements the waveform trait of its value type (the value just
  before t, the next change after t). Every conversion between instants, edges, and periods is a function of
  `sim::time`, and no form computes one itself.
- **No frame-level signal type.** A replayed capture has only levels, so a receiver decodes edges in any case. Known
  ahead, a frame's edges are decoded at once: at the start bit the receiver reads its sample points from the edge list
  and schedules one wake-up, so the cost is per frame, not per edge.
- **A trace of a signal's revisions** is a debugging feature that costs nothing while off.

## Gating
A clock's waveform gains on and off segments: its edges stop while its gate is off. No kernel of `sigbench` gates a
clock's edges, and a timer whose clock-enable bit is clear keeps counting in the bench models.

## Analog
`sigbench`'s converter holds its input inside its model, as feature 2's C model does; when analog signals are built,
this is their design.
- An analog value is an integer voltage in microvolts. Its forms: constant, piecewise linear, and a sample table.
  Why integers: every host computes the same ADC code; a float through libm may differ between hosts.
- The consumer evaluates it at its own instants: an ADC at its sampling instant. Sample and hold, resolution, and the
  conversion's length are the ADC's model.
- Digital and analog on one pin is the pad's model (drive voltages, thresholds, hysteresis), with the board phase.

## Conversions
Until conversions are built, an output connects only to an input of its own value type, and a consumer that needs
another form decodes its input itself.

`SignalDecoder<F, T>` is the one conversion mechanism. An output connects to an input when their value types are equal
or a decoder from the output's to the input's exists; the wiring is const data, so the compiler checks it.
- **Static:** a decoder the chip's wiring creates and configures once, which nothing changes later: UART frames to
  levels, from the source alone; levels to analog, with the pad's voltages. The consumer sees only its own type.
- **At run time:** a decoder the consumer owns, with its configuration and its decode state (the position in a
  frame). The consumer reconfigures it through `&mut` when firmware writes its configuration (a USART's BRR); that call
  is the instant from which the decoded signal is revised. A change needs no detection.
- **Reusable:** a USART, an LPUART, and a logic analyzer model each hold a UART decoder of the same type.
- **The target type carries everything the consumer can observe:** a UART symbol carries its data, framing error,
  noise, parity error, and break, so that a baud mismatch gives a framing error, never a clean frame.

## Boards and wired nets
Pins between chips, a board's wired nets (open drain, I2C) and their resolution, and the pad's analog model belong to
a board. Inside a chip, several sources reach one line only through logic ([signals](../architecture/signals.md)).

## Decisions
The decisions behind this design are in `specs/planned/connections/concept.md` at `7363a2d4d`, "Decisions", each marked
where the narrowing of 2026-12-13 moved it here.
