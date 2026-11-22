# Analog interface

Status: signed off, not built
Item: `v2-uart-mechanism`
Crates: `sim-iface`, `sim-machine`
Read first: [analog values](../analog-waveform.md), [interface nets](../interface-nets.md)

The analog interface carries voltages over simulated time on pins and inside the chip. Sources are sensors,
dividers, signal generators, recordings, plants in control loops, DAC (digital-to-analog converter) outputs, and
internal channels (temperature sensor, VREFINT, VBAT/4, VDDCORE). Readers are ADCs (analog-to-digital
converters), comparators, operational amplifiers, and observers. This page is the contract for model authors
who produce or read a voltage. No crate implements the `Waveform` type yet; this page defines it.

## Before you start
- [Pin interface](../../../docs/reference/interfaces/pin.md): on pins, a waveform travels inside the pin drive.
- [Analog values](../analog-waveform.md): the design of the waveform type.
- [Interface nets](../interface-nets.md): net delivery.
- [Ports](../../architecture/ports.md): reactions; conditional reactions
  (`when` guards, `#[on(input, when = ..)]`).

## Types
```rust
pub enum Segment {
    Hold   { value: MicroVolts, duration: SimDuration },   // constant `value` for `duration`
    Linear { to: MicroVolts, duration: SimDuration },      // linear from the previous segment's end value to `to`
}

pub enum Repeat { Once, Times(u32), Forever }

#[derive(Clone)]
pub struct Waveform { /* segments: Arc<[Segment]> (+ hidden start times), start: Instant, repeat: Repeat,
                         scale: Ratio, offset: MicroVolts */ }

impl Waveform {
    pub fn constant(v: MicroVolts) -> Self;                                    // no segments, offset = v
    pub fn starting_at(t: Instant) -> Self;                                    // builder:
    pub fn hold(self, value: MicroVolts, duration: SimDuration) -> Self;
    pub fn linear(self, to: MicroVolts, duration: SimDuration) -> Self;
    pub fn repeat(self, r: Repeat) -> Self;
    pub fn scale(self, s: Ratio) -> Self;
    pub fn offset(self, o: MicroVolts) -> Self;
    pub fn sampled(t: Instant, interval: SimDuration, samples: &[MicroVolts]) -> Self;   // linear between samples
    pub fn build(self) -> Result<Self, WaveformError>;                         // only error: total length overflow

    pub fn value_at(&self, t: Instant) -> MicroVolts;
    pub fn next_crossing(&self, threshold: MicroVolts, dir: Direction, from: Instant) -> Option<Instant>;
    pub fn next_crossing_between(&self, lo: MicroVolts, hi: MicroVolts, from: Instant) -> Option<Instant>;
}
```
The port kind is `Waveform` (a state value). On pins the waveform travels inside the pin interface
(`Drive::Waveform`), and readers get `Resolved::analog`, a lazy `Analog` view with the same queries; see
[Pin interface](../../../docs/reference/interfaces/pin.md). Internal channels are plain `Waveform` ports.

```text
 producer ── Waveform ──► net ── Waveform (cheap clone, Arc) ──► ADC: value_at(sample time)
 (generator, plant,       (net change per instant)               comparator: next_crossing(..)
  DAC, internal source)                                          observer
```

## Rules
1. A waveform is a voltage over absolute simulated time, `table(t) × scale + offset`.
   - Segments run in order with relative durations.
   - A `Linear` segment starts at the previous segment's end value. For the first segment the previous one is
     the last (cyclic, also in the first period).
   - A jump is a `Hold` of duration 0.
   - The period is the sum of the durations.
   - With `Once`, the last value holds after the end. With `Times(n)` and `Forever`, the waveform repeats.
   - An empty waveform is the constant `offset`.
   - `start` is part of the value: equal waveforms are the same voltage over time, and restarting an identical
     curve is a change.
2. Delivery follows every state value: one net change per instant. A waveform is cheap to clone (`Arc`), so
   receivers compute what they need: `value_at` at a sample time, `next_crossing*` for timers. There is no event
   per sample and no query to the source.
3. Producers are regular `Peripheral` models: signal generators, recording players, plants, the DAC, VREFBUF, and
   internal sources. A plant computes a new waveform when its input changes, or steps with a trigger on its own stamp. A loop
   without delay within one instant is a model error (the machine reports oscillation without time progress).
4. Pins: one net per pin carries digital and analog values; the resolution table is in [Pin interface](../../../docs/reference/interfaces/pin.md).
   - Digital readers of a waveform drive get levels through VIL and VIH with hysteresis (board parameters).
   - A waveform plus a strong drive, or several waveforms, is contention.
   - The net computes threshold crossings of a waveform drive only for parties whose `level` reaction is active
     (a `when` guard that holds); other digital readers evaluate at the read time.
   - Bus nets drive their pins' bit patterns as compact `PinPattern`s. Analog readers of such a pin get the pattern
     as 0 V / VDD holds through `Analog::Pattern`, answered from the runs: no table is built and nothing is
     allocated per transfer.
5. Internal channels are wired at the SoC level: `TempSensor` (the temperature is a host input), `Vrefint`, the
   VBAT/4 divider, DAC to ADC wires, and VDDCORE. The calibration values (TS_CAL1, TS_CAL2, VREFINT_CAL) are
   defined once in the chip description and used by both the system memory region and the sources.
6. References and supplies (VREF+, VDDA, VBAT) are pin nets defined by the board; VREF+ can also come from
   VREFBUF. The ADC and the DAC use VREF+ at conversion time.
7. Pin net behavior: the pin net that carries `Drive::Waveform` is a wire and delivers in the instant of a change.
   Bus nets drive their pin patterns from the start instant with the starts collected so far. The
   timing of the net models' pin drives and of detach are framework guarantees (see
   [Interface nets](../interface-nets.md#guarantees)).

## Example
The sketch shows the shape of a producer and two readers; it is not compiled.
```rust
// signal generator (board component)
pub fn out(&self) -> Waveform { self.sine.clone() }            // built once at reset: sampled table, Forever
// ADC conversion at time `now`
let v = self.in_n[ch].get().value_at(now);
let code = v * FULL_SCALE / self.vref.get().analog.value_at(now);
// comparator: plan the next output change
self.edge.start_at(w.next_crossing(self.threshold, Direction::Rising, now)?);
```

## Limits
The interface has no voltage dividers between drivers (a divider on the board is one source), no source
impedance, no leakage, no ADC sampling capacitor, no noise (a producer can add it to its table), and no
currents.

## Next steps
- [Pin interface](../../../docs/reference/interfaces/pin.md): the pin drives and the analog view.
- [Interface reference](README.md): the other interfaces.
