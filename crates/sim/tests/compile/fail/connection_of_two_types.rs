// A connection joins an output to an input of one value type: an output of a level into an input of a clock doesn't
// compile (specs/planned/connections/signals.md, "How it works").
use sim::memory::{Chip, Connect, Target};
use sim::signal::{Input, Level, Output};
use sim::time::Clock;

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    line: Output<Level>,
    clock: Input<Clock>,
}

struct Wired;
impl Chip for Wired {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[];
}

struct Mixed;
impl Connect<Wired> for Mixed {
    type Value = Level;
    const FROM: Option<u32> = None;
    const OUTPUT: fn(&Pair) -> &Output<Level> = |p| &p.line;
    const INPUT: fn(&mut Pair) -> &mut Input<Clock> = |p| &mut p.clock;
}

fn main() {}
