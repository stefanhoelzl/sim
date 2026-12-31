// The connections are in the order of their producers, those with no model first, then those with a target, by the base
// of their model's first target: two producers' targets out of order don't compile once a bus reads the chip, nor
// does a producer with no model after one with a target, nor a model of two targets placed by its second one's base
// (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connection, Consumer, Model, ModelId, Producer, Shape, Target};
use sim::signal::{Digital, Input, Outputs};
use sim_model_bench::memory::Ram;

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    ram: Ram<4>,
    line: Outputs<Digital, 1>,
    seen: Input<Digital>,
}

/// The output of the producer at `BASE`, none for 0.
struct Lines<const BASE: u32>;
impl<C: Chip<State = Pair>, const BASE: u32> Producer<C> for Lines<BASE> {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = if BASE == 0 { None } else { Some(ModelId::Target(BASE)) };
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.line;
}

struct Seen;
impl<C: Chip<State = Pair>> Consumer<C> for Seen {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Pair) -> &mut Input<Digital> = |p| &mut p.seen;
}

/// A RAM of 4 bytes at `base`.
const fn ram(base: u32) -> Target<Pair> {
    Target {
        base,
        shape: Shape::of::<Ram<4>>(),
        read: |p, view, access| sim::memory::read(&mut p.ram, view, access),
        write: |p, view, access, value| sim::memory::write(&mut p.ram, view, access, value),
    }
}

struct Producers;
impl Chip for Producers {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[ram(0x100), ram(0x200)];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<Lines<0x200>, 0, Seen>(), Connection::of::<Lines<0x100>, 0, Seen>()];
}

/// The model of the last target and the first: its producer, named by the first, has its place at the last.
struct TwoTargets;
impl Chip for TwoTargets {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[ram(0x100), ram(0x200), ram(0x300)];
    const MODELS: &'static [Model<Pair>] = &[Model::at(&[0x300, 0x100], |_, _, _| {})];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<Lines<0x100>, 0, Seen>(), Connection::of::<Lines<0x200>, 0, Seen>()];
}

struct HostLast;
impl Chip for HostLast {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[ram(0x100), ram(0x200)];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<Lines<0x100>, 0, Seen>(), Connection::of::<Lines<0>, 0, Seen>()];
}

fn main() {
    let state = Pair { ram: Ram, line: Outputs::new([Digital::LOW]), seen: Input::new(Digital::LOW) };
    let _ = Bus::<Producers>::new(state.clone());
    let _ = Bus::<HostLast>::new(state.clone());
    let _ = Bus::<TwoTargets>::new(state);
}
