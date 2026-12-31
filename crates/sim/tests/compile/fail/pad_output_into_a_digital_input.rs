// A connection's ends carry one value type: a pad's output into a digital input doesn't compile
// (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connection, Consumer, ModelId, Producer, Target};
use sim::signal::{Digital, Input, MicroVolts, Outputs, Pad, PadOutput};

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    pads: Outputs<PadOutput, 1>,
    seen: Input<Digital>,
}

struct Pads;
impl Producer<Wired> for Pads {
    type Outputs = Outputs<PadOutput, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.pads;
}

struct Seen;
impl Consumer<Wired> for Seen {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Pair) -> &mut Input<Digital> = |p| &mut p.seen;
}

struct Wired;
impl Chip for Wired {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Pads, 0, Seen>()];
}

fn main() {
    let pad = Pad::new(MicroVolts::ZERO, MicroVolts::ZERO);
    let _ = Bus::<Wired>::new(Pair {
        pads: Outputs::new([pad.drive(Digital::LOW)]),
        seen: Input::new(Digital::LOW),
    });
}
