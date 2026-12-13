// A chip lists at most MAX_CONNECTIONS connections, 1 024: 1 025 don't compile once a bus reads the chip
// (specs/planned/connections/signals.md, Decisions 1).
use sim::memory::{Bus, Chip, Connect, Connection, MAX_CONNECTIONS, Target};
use sim::signal::{Input, Level, Output};

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    line: Output<Level>,
    seen: Input<Level>,
}

struct Line;
impl Connect<Crowded> for Line {
    type Value = Level;
    const FROM: Option<u32> = None;
    const OUTPUT: fn(&Pair) -> &Output<Level> = |p| &p.line;
    const INPUT: fn(&mut Pair) -> &mut Input<Level> = |p| &mut p.seen;
}

struct Crowded;
impl Chip for Crowded {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line>(); MAX_CONNECTIONS + 1];
}

fn main() {
    let _ = Bus::<Crowded>::new(Pair { line: Output::new(Level::Low), seen: Input::new(Level::Low) });
}
