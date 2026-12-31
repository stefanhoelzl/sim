// A producer's MODEL names its model by a name of the chip's models: a name that no model has doesn't compile once a
// bus reads the chip, and the error names the connection (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connection, Consumer, Model, ModelId, Producer, Target};
use sim::signal::{Digital, Input, Outputs};

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    line: Outputs<Digital, 1>,
    seen: Input<Digital>,
}

struct FromLine;
impl Producer<Wired> for FromLine {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Name("absent"));
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.line;
}

struct Seen;
impl Consumer<Wired> for Seen {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Name("net"));
    const INPUT: fn(&mut Pair) -> &mut Input<Digital> = |p| &mut p.seen;
}

struct Wired;
impl Chip for Wired {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[];
    const MODELS: &'static [Model<Pair>] = &[Model::named("net", |_, _, _| {})];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromLine, 0, Seen>()];
}

fn main() {
    let _ = Bus::<Wired>::new(Pair { line: Outputs::new([Digital::LOW]), seen: Input::new(Digital::LOW) });
}
