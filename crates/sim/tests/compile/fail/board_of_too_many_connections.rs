// A chip and its board have at most MAX_CONNECTIONS connections together, 1 024: one the chip's and 1 024 the board's
// don't compile once a bus reads the board (specs/architecture/signals.md, "Decisions").
use sim::memory::{Board, Bus, Chip, Connection, Consumer, MAX_CONNECTIONS, Model, ModelId, OnChip, Producer, Target};
use sim::signal::{Digital, Input, Outputs};

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    line: Outputs<Digital, 1>,
    seen: Input<Digital>,
}

struct FromLine;
impl Producer<Lone> for FromLine {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.line;
}

struct Seen;
impl Consumer<Lone> for Seen {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Pair) -> &mut Input<Digital> = |p| &mut p.seen;
}

struct Lone;
impl Chip for Lone {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromLine, 0, Seen>()];
}

struct Crowded;
impl Board for Crowded {
    type Chip = Lone;
    type State = Pair;
    const MODELS: &'static [Model<Pair>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<OnChip<FromLine>, 0, OnChip<Seen>>(); MAX_CONNECTIONS];
    fn chip(state: &Pair) -> &Pair {
        state
    }
    fn chip_mut(state: &mut Pair) -> &mut Pair {
        state
    }
}

fn main() {
    let _ = Bus::<Crowded>::new(Pair { line: Outputs::new([Digital::LOW]), seen: Input::new(Digital::LOW) });
}
