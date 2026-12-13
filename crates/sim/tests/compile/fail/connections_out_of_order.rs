// The connections are in the order of their producers' bases, the producers with no target first: two producers'
// targets out of order don't compile once a bus reads the chip, nor does a producer with no target after one with a
// target (specs/planned/connections/signals.md, Decisions).
use sim::memory::{Bus, Chip, Connect, Connection, Shape, Target};
use sim::signal::{Input, Level, Output};
use sim_model_bench::memory::Ram;

#[derive(Clone, Debug, PartialEq)]
struct Pair {
    ram: Ram<4>,
    line: Output<Level>,
    seen: Input<Level>,
}

/// A line from the producer at `BASE`, none for 0.
struct Line<const BASE: u32>;
impl<C: Chip<State = Pair>, const BASE: u32> Connect<C> for Line<BASE> {
    type Value = Level;
    const FROM: Option<u32> = if BASE == 0 { None } else { Some(BASE) };
    const OUTPUT: fn(&Pair) -> &Output<Level> = |p| &p.line;
    const INPUT: fn(&mut Pair) -> &mut Input<Level> = |p| &mut p.seen;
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
        &[Connection::of::<Line<0x200>>(), Connection::of::<Line<0x100>>()];
}

struct HostLast;
impl Chip for HostLast {
    type State = Pair;
    const TARGETS: &'static [Target<Pair>] = &[ram(0x100), ram(0x200)];
    const CONNECTIONS: &'static [Connection<Self>] =
        &[Connection::of::<Line<0x100>>(), Connection::of::<Line<0>>()];
}

fn main() {
    let state = Pair { ram: Ram, line: Output::new(Level::Low), seen: Input::new(Level::Low) };
    let _ = Bus::<Producers>::new(state.clone());
    let _ = Bus::<HostLast>::new(state);
}
