# Analog values

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-periph`, `sim-machine`
Read first: [analog interface](interfaces/analog.md),
[pin interface](../../docs/reference/interfaces/pin.md), [interface nets](interface-nets.md)

The analog value is a voltage over absolute simulated time, carried as a value like `Clock`. Receivers compute what
they need: there is no event per sample and no query back to the source. One net per pin carries the digital and the
analog view, and bus nets drive their lines with compact patterns. The streaming additions to this design are in
[pins and streaming](pins-and-streaming.md).

```text
 source (generator, plant, DAC, bus net) ── Drive::Waveform / Drive::Pattern ──► pin net
                                                                                    │
                  Resolved { digital (VIL/VIH, hysteresis), analog (lazy view) } ◄──┘ to each party
```

## Concepts
- `Waveform`: a voltage over absolute simulated time, as segments with a start time, a repeat mode, a scale, and an
  offset.
- `Segment`: `Hold` (constant) or `Linear` (linear from the previous segment's end value).
- `Repeat`: `Once`, `Times(u32)`, or `Forever`.
- `Drive::Waveform`: an analog source on a pin net, next to `Strong`, `Weak`, and `Released`.
- `Drive::Pattern`: a compact `PinPattern` handle onto run-length runs of exact `BitTime` quanta, which bus nets use
  for their pin view.

## What users see
```rust,ignore
pub enum Segment {
    Hold   { value: MicroVolts, duration: SimDuration },   // constant
    Linear { to: MicroVolts, duration: SimDuration },      // linear from the previous segment's end value
}
pub enum Repeat { Once, Times(u32), Forever }
pub struct Waveform {
    segments: Arc<[Segment]>,   // + hidden prefix sums (start times): value_at in O(log n)
    start: SimTime,             // absolute start, part of the value
    repeat: Repeat,
    scale: Ratio,               // value = table(t) × scale + offset
    offset: MicroVolts,
}
```
Construction is `Waveform::starting_at(t).hold(..).linear(..).repeat(..)` or
`Waveform::sampled(t, interval, &samples)`. A layer above computes sines and similar shapes. Queries are
`value_at(t)` (ADC sampling), `next_crossing(threshold, direction, from)`, and
`next_crossing_between(lo, hi, from)` (comparator and analog watchdog timers).

## How it works
- Segments run in order with relative durations. A `Linear` segment starts at the previous segment's end value, and
  the first segment's previous segment is the last (cyclic, also for the first period). A jump is a `Hold` of
  duration 0. The period is the sum of the durations. With `Once`, the last value holds after the end. An empty
  waveform is the constant `offset` (`Waveform::constant(v)` is the only constant form). The only error is a total
  length beyond `SimDuration`.
- `start` is part of the value: equal waveforms describe the same voltage over time, and restarting an identical curve
  is a change.
- The `Arc` makes a clone per delivery cheap (per receiver, both ends of a wire). `scale` and `offset` reuse a table
  without recomputing it (for example a plant's normalized `e^(-t/τ)` per PWM edge).
- Producers (signal generators, recording players, plants, a DAC) are regular `Peripheral`s. Control loops close
  through firmware or timers in simulated time. A plant without a closed form steps with its own `Timer`. A loop
  without delay within one instant is a model error (the machine reports oscillation without time progress).
- Nets and pins: one net per pin carries digital and analog. `Resolved { digital, analog }` holds both. The
  resolution table is in the [pin interface](../../docs/reference/interfaces/pin.md): one waveform drive gives a
  digital level through VIL and VIH with hysteresis from `next_crossing`, computed only while a party reacts; a
  waveform with a strong drive, or several waveforms, is contention. `Resolved::analog` is a lazy view (`Analog`)
  computed from the drives, with no allocation per transfer.
- Pin view of buses: bus nets (UART, I2C, SPI; for USB, Ethernet, and CAN, line states only) drive the Pin nets of
  their lines with a compact `PinPattern` (`Drive::Pattern`: open-drain lines are wired-AND) from the start instant,
  with the starts collected so far, and reply-dependent bits from the reply's instant. The pattern is expanded to
  levels or to a waveform only when a party on the pin reads it or has its reaction switched on (see the pin
  interface). Reactions are switched by `#[input(when = ..)]` (see conditional reactions in
  [builder and ports](../architecture/builder-and-ports.md)); while one is inactive, no pattern edges and no waveform
  crossings are generated for that party.
- Internal channels: internal ADC channels are `Waveform` inputs of the ADC, wired at SoC level from regular sources:
  `TempSensor` (the temperature as a host input), `Vrefint` (constant), a VBAT/4 divider component on the VBAT pin
  net, and DAC outputs wired directly. VDDCORE is likewise. The factory calibration values (TS_CAL1, TS_CAL2,
  VREFINT_CAL) are defined once in the chip description and used both in the system memory region and by the
  sources; the sensor computes its voltage from the calibration points, the inverse of the firmware formula.
- References: VREF+, VDDA, and VBAT are pin nets driven by the board (VREF+ also by VREFBUF when enabled). The ADC and
  DAC read VREF+ at conversion time (`code = value / VREF+ × full scale`). Conflicts follow the pin resolution table.

## Limits
- The pin view is one direction ([interface nets](interface-nets.md#details-and-edge-cases)).
- Sines and similar shapes are not part of `Waveform`; a layer above computes them.

## Decisions
- `Waveform` is a value, not a stream of events. Why: receivers compute what they need, with no event per sample.
- `start` is part of the value. Why: a framework-stamped start time cannot express a restart of an identical curve.
- Segments have relative durations, and a jump is a `Hold` of duration 0. Why: it avoids ordering rules for absolute
  point times. Rejected: a separate table type with `length`, absolute point times, `repeat: bool`, and an implicit
  jump back to a start value.
- One net per pin carries digital and analog. Why: a bridge with feedback in both directions would need both nets.
  Rejected: separate analog and digital nets per pin, idle-only pins under alternate functions (IDR, EXTI wake-up on
  RX, ADC, and observers would see wrong values), and resistor networks between drivers.
- Bus nets drive a compact pattern, not a `Waveform`. Why: no allocation per transfer; expansion happens only on
  demand.
