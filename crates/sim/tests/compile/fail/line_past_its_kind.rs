// A connection's line is one of the producer's lines of the consumer's kind: of 1 signal and 2 pads, line 1 into a
// digital input and line 2 into a pad's input don't compile, whatever the other kind has
// (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connection, Consumer, ModelId, Producer, Target};
use sim::signal::{Digital, Input, MicroVolts, Pad, PadOutput, PinOutputs, Pull};

const FREE: PadOutput = Pad::new(MicroVolts::ZERO, MicroVolts::ZERO).release(Pull::None);

#[derive(Clone, Debug, PartialEq)]
struct Pins {
    outs: PinOutputs<1, 2>,
    signal: Input<Digital>,
    pad: Input<PadOutput>,
}

struct Outs;
impl<C: Chip<State = Pins>> Producer<C> for Outs {
    type Outputs = PinOutputs<1, 2>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Pins) -> &mut Self::Outputs = |p| &mut p.outs;
}

struct Signal;
impl<C: Chip<State = Pins>> Consumer<C> for Signal {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Pins) -> &mut Input<Digital> = |p| &mut p.signal;
}

struct PadIn;
impl<C: Chip<State = Pins>> Consumer<C> for PadIn {
    type Value = PadOutput;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Pins) -> &mut Input<PadOutput> = |p| &mut p.pad;
}

struct PastTheSignals;
impl Chip for PastTheSignals {
    type State = Pins;
    const TARGETS: &'static [Target<Pins>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Outs, 1, Signal>()];
}

struct PastThePads;
impl Chip for PastThePads {
    type State = Pins;
    const TARGETS: &'static [Target<Pins>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<Outs, 0, Signal>(), Connection::of::<Outs, 2, PadIn>()];
}

fn main() {
    let pins = Pins {
        outs: PinOutputs::new([Digital::LOW], [FREE; 2]),
        signal: Input::new(Digital::LOW),
        pad: Input::new(FREE),
    };
    let _ = Bus::<PastTheSignals>::new(pins.clone());
    let _ = Bus::<PastThePads>::new(pins);
}
