# Milestone: external-connections

Status: planning; the [concept](concept.md) agreed with the human (2026-12-30), the milestone review done and its
findings settled below, the spike done ([report](spike-report.md)) and decided, features 1 and 3 to 8 done.

## Goal
Models outside the MCU connect to its pins: a flash, a sensor, a display, a test partner. Every digital
signal inside a chip or a model is high and low over time; pads and nets between them add released lines and pulls.
Firmware that toggles GPIOs and a hardware peripheral so drive the same external model.

Done when:
- `Digital` is the one value type of internal digital signals, and `sigbench` gives the results it gives with `Level`,
  `Pulses`, and `Clock`;
- a board of one chip and external models runs on one bus, its wiring checked by the compiler;
- an exchange of the bench protocol by its peripheral and the same exchange by GPIO writes give an external model equal
  words at equal instants, and its answer reaches both, also where a frame is cut at any edge;
- `sigbench`'s kernel K3 `serial` and K5's pin matrix run in `./x bench`;
- a voltage reaches a consumer through a net;
- the human has decided on the measured cost of a bit-banged edge on a port of 16 pins, before feature 5 starts;
- the benchmarks that exist before the milestone stay within 2 %;
- `./x gate` passes on the tip.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 0 | Spike, a report: `Digital` in place of `Level`, `Pulses`, and `Clock` on the existing benchmarks; interrupt lines and a clock that stops as `Digital` into the core; a delivery that visits only the outputs that were set; one bit-banged edge. Over 2 %, the human decides on the numbers | | done ([report](spike-report.md)) |
| 1 | [Digital signals](digital-signals.md): `Digital` in place of `Level`, `Pulses`, and `Clock`, against a brute-force oracle that lists every edge; the delivery that visits only the outputs that were set; the core on a clock that stops | 0 | done |
| 2 | The delivery that visits only the outputs that were set | | in feature 1 |
| 3 | [Boards](boards.md): the chip's lists over the board's state, merged with the board's; models with a name in place of a target, a model of several targets, connections made from their two ends, and one external model | 1 | done; the spike's [report](board-report.md) |
| 4 | [Pads and nets](pads.md): supplies, thresholds, and pulls, with a bench GPIO model of two ports and its mux; outputs of two value types in one model | 3 | spike done ([report](pads-report.md)) and decided; done |
| 5 | [The bench protocol](link.md): a bench peripheral that shifts a word out and in by a clock and two data lines, with a GPIO as select, an external model that answers, and the decoder of both; the same exchange by GPIO writes, cut at every edge | 4 | done |
| 6 | [The bench UART](uart.md) with its decoder, and `sigbench`'s kernel K3 `serial` | 4 | done |
| 7 | [The keyboard](keys.md), an external model that replays a list of key changes, and K5's pin matrix; the mix with K3 and the new K5 | 4 | done |
| 8 | [A voltage on a net](analog.md): `Waveform` and `Analog`, its conversion by the pad's threshold, a source that drives a voltage, and an ADC that reads it | 4 | done |

Features 6 and 7 add their models to the C model that QEMU and Renode run, too.

## Public API
`Digital`, `Analog`, `Waveform`, `PadOutput`, `PadInput`, `Pull`, the pad, the net, the decoders, and
the board's type are public API: a model's or a board's author writes against them. Each design note gives its part word
for word for the human to agree.

## Out of scope
- The decoders of real protocols, such as SPI: each comes with its first real peripheral.
- Open drain and pads that drive against each other: with I2C.
- Two connected MCUs, and a trace of a net's changes: backlog [ideas](../../backlog/ideas.md), `B-multi-mcu` and
  `B-net-trace`.

## Decisions
The human's, 2026-12-30:
- Every external line is representable as high and low over time. Why: bit banging a protocol must work against the same
  models as the hardware peripheral.
- The forms of a digital signal are a closed set. Why: every internal signal has one type, so the compiler checks the
  wiring; a value stays `Copy` with no `dyn`; and the edge arithmetic is in one tested place.
- One MCU and external models; not two MCUs. Why: an external model shares the chip's agenda, where a second core needs
  its own synchronization.

The human's, 2026-12-30, on the milestone review:
- `Digital` is the one type of internal digital signals, clocks and triggers among them, where the spike's numbers allow
  it. Why: one mechanism; a gated clock is a `Hold`, and a periodic trigger is published once.
- Internal digital signals are only high and low; released lines and pulls exist only at pads. Why: no model behind a
  pad has to handle them.
- Protocol models connect only to the GPIO model, which muxes them to pins and alone has the external connections. Why:
  so the chip does it, and a signal has one connection, not one per pin it can reach.
- An edge of the old signal at the instant of a change counts. Why: a model that woke for it has acted on it.
- The bus visits only the outputs that were set. Why: a GPIO model has hundreds, of which a write changes few.
- An artificial bench protocol, not a bench SPI. Why: it proves the mechanism with no real protocol's rules.
- Open drain and conflicts wait for I2C. Why: no mechanism without a user in the milestone.
- `Waveform` is a digital or an analog signal, and only a conversion between the two needs voltages. Why: a digital
  signal is high or low and nothing more.
- A pad's output names its supply, and the net passes it on. Why: a pad finds an output too weak for it, and an ADC
  reads the driver's voltage, not its own chip's.

The human's, 2026-12-30, on the spike:
- `Digital` replaces all three types, with the marks and the levels read in place from the start, so features 1 and 2
  are one. Why: alone it costs over 2 %, with both it is below the base.
- A clock input counts only the ticks a signal has itself; an edge input also counts the jump at a change. Why: a switch
  of clocks would otherwise give a tick that neither clock has.
- The core takes no bit-banged clock. Why: a run's budget holds one periodic clock.
- The milestone goes on with a bit-banged edge above its target; feature 4 measures it with pads, and the human decides.

The human's, 2026-12-31, on the spike of the board:
- The compiler makes a board's lists from the chip's. Why: a chip's author writes nothing for boards; the other way
  costs no compile time but every list in a harder form.
- A model with no target has a name. Why: stable Rust can't compare types in a constant.
- One way to write a connection, a producer's line to a consumer, also inside a chip, in place of `Connect`.
- A model lists its targets itself.
- Outputs of two value types in one model come with feature 4, their first user.

The human's, 2026-12-31, on the spike of pads and nets:
- The target of a bit-banged edge is 1 200 host instructions for one pin and 9 200 for 16. Why: fast enough for now, by
  the [estimate](concept.md#performance) of the real-time factor.
- A net is a model of its own, not a step of the bus's delivery.
- `IDR` has a read callback, not bytes that a guard protects. Why: it is simple, and needs nothing from the framework.
- A model's signals and pads are in one list of outputs.

The human's, 2027-01-01, on the bench protocol:
- A byte exchanged by the peripheral at 16 662 host instructions, both ends included, is fast enough for now: by
  estimate 3.6 to 5.3 times real time at 1 MHz, and 0.4 to 0.6 at 10 MHz without a pause. A decoder that reads a whole
  word at once waits for a real peripheral that needs it.

The human's, 2027-01-01, on the bench UART:
- The mix `sigbench` takes K3 in with feature 7, when K5's pin matrix changes its shares too. Why: its numbers then
  change once.

The human's, 2027-01-01, on a voltage on a net:
- A write of the guest that changes 16 pins may cost 9 900 host instructions, in place of 9 200. Why: a net then carries
  a voltage too, such a write is rare, and one pin stays within 1 200. It costs 9 834; the 9 800 agreed first came from
  numbers of the bus access alone.
- A pad has one threshold, not two. Why: with two, a level depends on the past, and so on the order of the connections.
