// The connections are in the order of their producers' bases, the producers with no target first: two producers'
// targets out of order don't compile once a bus reads the chip, nor does a producer with no target after one with a
// target (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Connect, Connection, Producer, Shape, Target};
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
    const BASE: Option<u32> = if BASE == 0 { None } else { Some(BASE) };
    const OUTPUTS: fn(&mut Pair) -> &mut Self::Outputs = |p| &mut p.line;
}

/// A line from the producer at `BASE`, none for 0.
struct Line<const BASE: u32>;
impl<C: Chip<State = Pair>, const BASE: u32> Connect<C> for Line<BASE> {
    type Value = Digital;
    type From = Lines<BASE>;
    const LINE: usize = 0;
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
    let state = Pair { ram: Ram, line: Outputs::new([Digital::LOW]), seen: Input::new(Digital::LOW) };
    let _ = Bus::<Producers>::new(state.clone());
    let _ = Bus::<HostLast>::new(state);
}
