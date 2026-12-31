// A chip lists at most MAX_CONNECTIONS connections, 1 024: 1 025 don't compile once a bus reads the chip
// (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connection, Consumer, MAX_CONNECTIONS, ModelId, Producer, Target};
use sim::signal::{Digital, Input, Outputs};

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    line: Outputs<Digital, 1>,
    seen: Input<Digital>,
}

struct FromLine;
impl Producer<Crowded> for FromLine {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.line;
}

struct Seen;
impl Consumer<Crowded> for Seen {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Pair) -> &mut Input<Digital> = |p| &mut p.seen;
}

struct Crowded;
impl Chip for Crowded {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<FromLine, 0, Seen>(); MAX_CONNECTIONS + 1];
}

fn main() {
    let _ = Bus::<Crowded>::new(Pair { line: Outputs::new([Digital::LOW]), seen: Input::new(Digital::LOW) });
}
