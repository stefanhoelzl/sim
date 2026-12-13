// A connection's FROM names a target's base: a base that no target has doesn't compile once a bus reads the chip
// (specs/planned/connections/signals.md, Decisions 4).
use sim::memory::{Bus, Chip, Connect, Connection, Shape, Target};
use sim::signal::{Input, Level, Output};
use sim_model_bench::memory::Ram;

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    ram: Ram<4>,
    line: Output<Level>,
    seen: Input<Level>,
}

struct Line;
impl Connect<Wired> for Line {
    type Value = Level;
    const FROM: Option<u32> = Some(0x300);
    const TO: Option<u32> = Some(0x100);
    const OUTPUT: fn(&Pair) -> &Output<Level> = |p| &p.line;
    const INPUT: fn(&mut Pair) -> &mut Input<Level> = |p| &mut p.seen;
}

struct Wired;
impl Chip for Wired {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[Target {
        base: 0x100,
        shape: Shape::of::<Ram<4>>(),
        read: |p, view, access| sim::memory::read(&mut p.ram, view, access),
        write: |p, view, access, value| sim::memory::write(&mut p.ram, view, access, value),
    }];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line>()];
}

fn main() {
    let state = Pair { ram: Ram, line: Output::new(Level::Low), seen: Input::new(Level::Low) };
    let _ = Bus::<Wired>::new(state);
}
