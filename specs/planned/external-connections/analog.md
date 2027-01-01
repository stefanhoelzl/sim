# Feature 8: a voltage on a net

Status: the human agreed the design and the [changes](#changes-after-the-design-review) after its review (2027-01-01);
done, its diff review's findings fixed

Milestone: [external-connections](README.md). Read first: [pads and nets](../../architecture/pads.md),
[conversions between digital and analog](concept.md#conversions-between-digital-and-analog)

Oracle tests: `920e70136` `crates/sim/` `crates/sim-model-bench/` `crates/sim-model-cortex-m/`

## Goal
A net carries a voltage as well as a digital signal. An external source drives a line with a voltage that moves, an ADC
of the chip reads it, and an ordinary pin on the same line reads high or low by its threshold. Done when:
- an ADC reads the voltage that a source drives, equal to a calculation by hand at every instant tested;
- a pin sees a ramp as one edge, at the picosecond where the voltage crosses the threshold;
- the ADC also reads a digital line: the driver's supply for high, 0 V for low;
- no window of a benchmark rises over 2 %, a bit-banged edge stays within the [targets](#performance), and `./x gate`
  passes.

Out: a DAC and a comparator of the chip, an analog mode of the bench GPIO, and any change of `sigbench`'s K4, whose
converter computes its own input.

## Interface
In `sim`, module `signal`. Public API, agreed by the human:

```rust
impl MicroVolts {
    pub const fn from_uv(uv: u32) -> Self;
    pub const fn as_uv(self) -> u32;
}

/// A voltage over time: constant, or linear from one voltage to another and constant before and after.
pub struct Analog { .. }   // two voltages, an instant, and a length, 24 bytes
impl Analog {
    pub const fn hold(voltage: MicroVolts) -> Self;
    /// `from` up to `start`, then linear, and `to` from `start + length` on. A `length` of 0 is a step at `start`.
    pub const fn ramp(from: MicroVolts, to: MicroVolts, start: Instant, length: SimDuration) -> Self;
    /// The voltage from `t` on, rounded to a whole microvolt toward `from`.
    pub fn at(&self, t: Instant) -> MicroVolts;
}

/// What a net carries.
pub enum Waveform { Digital(Digital), Analog(Analog) }

impl Pad {
    /// The output that drives a voltage; `drive` stays the one for a digital signal.
    pub const fn drive_voltage(&self, voltage: Analog) -> PadOutput;
    /// The voltage that a sample at `t` sees, the one 1 ps before `t`; at instant 0, the one before every change at it.
    pub fn voltage(&self, t: Instant) -> MicroVolts;
}

impl<const N: usize> Net<N> {
    pub const fn signal(&self) -> Waveform;   // was Digital
}
```

In `sim-model-bench`, for the project's tests, module `voltage`:
- `Source`: an external model that drives one pad through a list of points, each an instant and a voltage, in the order
  of their instants. The voltage is linear between two points, the first point's before it, and the last point's after
  it. Two points at one instant are a step. It wakes once per distinct instant after 0,
  the last one too, and sets the ramp from there to the next point, or the last voltage. A slot is empty at `Bus::new`,
  so the source also consumes its own net: the delivery at instant 0 makes it act on the points at 0 and set its first
  wake-up, and a later delivery sets the same wake-up again.
- `Adc`: a target with one register, `DR`. A read gives the 12-bit code of the voltage just before it, by a reference
  voltage: `floor(uV × 4096 / reference)`, at most 4095. It takes no time; K4's converter shows a conversion's length.

## How it works
```text
 Source ──drive_voltage──► net ──┬──► GPIO's pad ── above the threshold? ──► IDR, a signal into the chip
                                 └──► Adc's pad ─── voltage(t) ────────────► DR
```

- **A pin reads a voltage** as high where it is above the pad's threshold. A ramp crosses one threshold at most once.
  So the pad gives the models behind it an ordinary `Digital` with one edge, known ahead. No code of a decoder or a
  model changes, and no pad needs a wake-up. Three readers don't take every such edge ([Limits](#limits)). A crossing
  past the last instant gives a level and no edge. For example, a ramp from 0 V to 3.3 V in 1 ms is above 1.65 V, and
  so high, from 0.5 ms and 304 ps on.
- **An ADC reads a digital line** by `Pad::voltage`: the supply that came with the signal where it is high, 0 V where
  low. It is 0 V before anything drove the net. `sample(t)` is high exactly where `voltage(t)` is above the threshold.
  A 1.8 V output reads as code 2 234 of a 3.3 V reference.
- **A released net with no pull** keeps the voltage of the instant of the release.
- **The voltage's own supply** decides nothing: the pad compares the voltage itself.

## One threshold, not two
The [concept](concept.md#conversions-between-digital-and-analog) gave a pad an upper and a lower threshold, with the
last level kept in between. This note keeps the one threshold that `Pad::new` has. Why: with two, a level depends on
the past, which a pad would have to keep. All inputs of a wave change before the first reaction, so a level kept by a
reaction would depend on the order of the connections. The second threshold of a real pin filters noise, and a source
here makes none unless its author writes it. What is lost: a voltage that swings in between the two thresholds of the
real pin makes edges here that the chip wouldn't see.

## Docs
The limits that end: "no analog value" in [pads](../../architecture/pads.md#limits), and the analog values in
[signals](../../architecture/signals.md#limits).

## Mechanisms
`Analog` and `Waveform` in `sim`. They replace nothing. The one edge is a `Digital::bits` of one bit, so `Digital` gets
no new form.

## Performance
A prototype of `Waveform` in pads and nets, host instructions of the access on the bus under callgrind, against
`920e70136`. On the guest, the finished feature costs 1 141 for one pin, 9 834 for 16, and 281 for a poll:

| | before | with `Waveform` | target, on the guest |
|---|---|---|---|
| a write that changes one pin | 1 018 | 1 064 | 1 200 |
| a write that changes 16 pins | 8 929 | 9 695 | 9 900, raised from 9 200 |
| a read of `IDR`, all pins hold | 228 | 228 | 300 |
| a read of `IDR`, one pin's crossing ahead | | 903 | none, as for a pin with a clock |
| a byte of the bench protocol by the peripheral | 16 956 | 17 318 | |
| the same by GPIO writes and reads | 32 260 | 34 869 | |

The rise is about 48 per pin, since each input compares and copies a value of one more kind. Two other forms were
tried: the voltage's case in a function of its own (1 072 and 9 793), and the voltage as a hidden form of `Digital`
(1 082 and 9 848).
A comparison written by hand gives 9 665 and 9 601, and then needs a `Hash` by hand too, for under 1 %.
Over the 69 benchmarks no window rises by more than 0.33 %, `membench-system-packets`; `sigbench` and its kernels rise
by 0.05 % at most (`./x bench 920e70136`). The reviewer measured 0.34 % at most for the table's form.

The [patch](spikes/analog.patch) is the first of these other forms, with a brute-force test of the one edge; the
numbers come from [`analog-toys.sh`](spikes/analog-toys.sh) and [`link-toys.sh`](spikes/link-toys.sh). The table's
form calls the conversion in place instead, and derives every trait.

## Tests
- `Analog` and its edge against a brute force that compares the voltage with the threshold at every picosecond, for all
  small voltages, thresholds, and lengths; and at the largest voltages and instants, a ramp that ends past the last
  instant among them.
- `Pad`: sample, hold, edge, and signal on a ramp, 1 ps before, at, and after the crossing; a step; a voltage equal to
  the threshold; a ramp cut short by another, by a digital signal, and by a release.
- `Pad::voltage` at the instant of a change, at instant 0 with a step there, before anything drove the net, and on a
  digital signal at two supplies; and that it agrees with `sample` at every instant.
- A board with the source, the GPIO model, and the ADC on one net, with the connections in both orders: codes worked out
  by hand, `IDR` around the crossing, a signal that enters the chip at it, and a pin that drives the net itself. The
  GPIO is the net's pad 0 and the source pad 1, since the first pad that drives decides.
- The count of the source's wake-ups, with points at instant 0, two at one instant, and a step at the end. A warmed run
  allocates nothing.

Existing tests that change. Agreed by the human, those that read `Net::signal`:
- `crates/sim/tests/unit/pads.rs` and `crates/sim-model-bench/tests/unit/keyboard.rs` compare with
  `Waveform::Digital(level)` in place of `level`;
- `crates/sim-model-cortex-m/tests/unit/board.rs` compares with `Waveform::Digital(level)` in place of the
  level at an instant.

Agreed after the design review, no expected level among them:
- the doc example of `Net`, which reads `Net::signal`;
- two expected compiler messages, `more_outputs_than_marks.stderr` and `pad_output_into_a_digital_input.stderr` in
  `crates/sim/tests/compile/fail/`: the compiler prints `sim::signal::Digital` for `Digital`, since `Waveform` has a
  variant of that name.

## Limits
- The select line of the bench protocol and the keyboard's play take levels only, no ramp: their models act at a change,
  and not at an edge that lies ahead.
- `Receiver`, the decoder of the bench UART, takes only lines whose edges lie on a bench cycle, since it rounds a change
  up to one. An edge of a ramp between two cycles can give another byte than the same edge by a level.
- No voltage below 0 V, and no loading: two pads that drive one net still don't mix.
- A curve, such as a sine, is a list of ramps, a wake-up of its source for each.

## Decisions
The human's, 2027-01-01:
- One threshold per pad.
- The target of a guest's write that changes 16 pins is 9 900 host instructions in place of 9 200. Why: such a write is
  rare, and one pin stays within its target.
- The public API above, and the edit of the tests that read `Net::signal`.

This design's:
- The source and the ADC are models of the project's tests on a board of their own, not on the bench machine. Why: every
  benchmark program and its numbers stay as they are.
- No DAC. Why: `Pad::drive_voltage` is all it needs of the framework, and the source already uses it.

## Changes after the design review
Agreed by the human, 2027-01-01, and part of the text above. The reviewer built the pad's side: 120 000 random
sequences of ramps, levels, and releases agree with a brute force at every picosecond.
1. **More existing tests change**: a doc example and two expected compiler messages.
2. **`Analog` holds a length, not an end.** Why: a ramp that ends past the last instant got steeper.
3. **`Pad::voltage(t)` is the voltage 1 ps before `t`.** Why: "just before" had two readings for a ramp.
4. **The source listens to its own net**, for its first wake-up, and wakes once per distinct instant.
5. **Three readers don't take every ramp**: select, play, and `Receiver`. Why: each would need a mechanism that no test
   or benchmark needs.
