// A connection's line is a line of its producer's outputs: line 2 of a producer of 2 doesn't compile
// (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connection, Consumer, ModelId, Producer, Target};
use sim::signal::{Digital, Input, Outputs};

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    lines: Outputs<Digital, 2>,
    seen: Input<Digital>,
}

struct Lines;
impl Producer<Wired> for Lines {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.lines;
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
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Lines, 2, Seen>()];
}

fn main() {
    let _ = Bus::<Wired>::new(Pair { lines: Outputs::new([Digital::LOW; 2]), seen: Input::new(Digital::LOW) });
}
