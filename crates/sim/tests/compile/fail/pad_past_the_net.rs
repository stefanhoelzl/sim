// A pad of a net is one of its count of pads: pad 2 of a net of 2 doesn't compile (specs/architecture/pads.md,
// "Guarantees").
use sim::memory::{Bus, Chip, Connection, Model, ModelId, NetOf, PadOf, Producer, Target};
use sim::signal::{MicroVolts, Net, Outputs, Pad, PadOutput, Pull};

const FREE: PadOutput = Pad::new(MicroVolts::ZERO, MicroVolts::ZERO).release(Pull::None);

#[derive(Clone, Debug, PartialEq)]
struct Line {
    pads: Outputs<PadOutput, 1>,
    net: Net<2>,
}

struct Pads;
impl Producer<Wired> for Pads {
    type Outputs = Outputs<PadOutput, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Line) -> &mut Self::Outputs = |l| &mut l.pads;
}

struct Of;
impl NetOf<Wired> for Of {
    type Net = Net<2>;
    const NAME: &'static str = "net";
    const NET: fn(&mut Line) -> &mut Net<2> = |l| &mut l.net;
}

struct Wired;
impl Chip for Wired {
    type State = Line;
    const TARGETS: &'static [Target<Line>] = &[];
    const MODELS: &'static [Model<Line>] = &[<Of as NetOf<Self>>::MODEL];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Pads, 0, PadOf<Of, 2>>()];
}

fn main() {
    let _ = Bus::<Wired>::new(Line { pads: Outputs::new([FREE]), net: Net::new() });
}
