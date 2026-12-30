# Milestone: external-connections

Status: planning; the concept's direction agreed with the human (2026-12-30), its milestone review not done, no feature
started.

## Goal
Models outside the MCU connect to its pins: a flash, a sensor, a display, a test partner. A wire carries levels or a
voltage over time, so that firmware that toggles GPIOs and a hardware peripheral drive the same external model. The
design is the [concept](concept.md).

Done when:
- a board of one chip and external models runs on one bus, its wiring checked by the compiler;
- an SPI frame published ahead and the same frame by GPIO writes give an external model equal words at equal instants,
  and its answer on MISO reaches both;
- `sigbench`'s kernel K3 `serial` and K5's pin matrix run in `./x bench`;
- an analog value reaches a consumer through a wire;
- the cost of a bit-banged edge and of a read of a pin's level is measured, and the human has the numbers;
- the benchmarks that use no wire stay within 2 %;
- `./x gate` passes on the tip.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 1 | `Wave` and its two questions, the level just before an instant and the next edge after it, against a brute-force oracle that lists every edge | | open |
| 2 | The board: names for models with no target, the chip's lists over the board's state, and one external model | | open |
| 3 | `Drive`, `PinSignal` without `Analog`, and the net, with a bench GPIO pad; the [measurements](concept.md#performance) of a bit-banged edge and of a read of `IDR` | 1, 2 | open |
| 4 | `SpiDecoder` and the answer on MISO; its test runs every mode and word length by hardware frames and by GPIO writes, cuts frames at every edge, and expects equal results | 3 | open |
| 5 | The UART decoder, with `sigbench`'s kernel K3 `serial`, then K5's pin matrix | 3 | open |
| 6 | `Analog`, with the first model that reads or drives a voltage | 3 | open |

## Out of scope
Two connected MCUs, the gating of a clock inside a chip, and a trace of a wire's changes: backlog
[ideas](../../backlog/ideas.md), `B-multi-mcu`, `B-clock-gating`, and `B-wire-trace`.

## Decisions
The human's, 2026-12-30:
- Every external line is representable as high and low over time. Why: bit banging a protocol must work against the same
  models as the hardware peripheral.
- The forms of a wave are a closed set. Why: every pin has one type, so a pin can switch its source and the compiler
  checks the wiring; a value stays `Copy` with no `dyn`; and the edge arithmetic is in one tested place.
- One MCU and external models; not two MCUs. Why: an external model shares the chip's agenda, where a second core needs
  its own synchronization.
