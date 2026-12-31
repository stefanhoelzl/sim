// A consumer's MODEL names its model by a target's base: a base that no target has doesn't compile once a
// bus reads the chip (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connection, Consumer, ModelId, Producer, Shape, Target};
use sim::signal::{Digital, Input, Outputs};
use sim_model_bench::memory::Ram;

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    ram: Ram<4>,
    line: Outputs<Digital, 1>,
    seen: Input<Digital>,
}

struct FromLine;
impl Producer<Wired> for FromLine {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(0x100));
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.line;
}

struct Seen;
impl Consumer<Wired> for Seen {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(0x300));
    const INPUT: fn(&mut Pair) -> &mut Input<Digital> = |p| &mut p.seen;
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
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromLine, 0, Seen>()];
}

fn main() {
    let state = Pair { ram: Ram, line: Outputs::new([Digital::LOW]), seen: Input::new(Digital::LOW) };
    let _ = Bus::<Wired>::new(state);
}
