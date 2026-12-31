// A target has at most one count: two entries of one target don't compile once a bus reads the chip
// (specs/architecture/signals.md, "Decisions").
use sim::memory::{Bus, Chip, Counted, Shape, Target};
use sim::signal::{Digital, Edges};
use sim::time::{Clock, Freq, Instant};
use sim_model_bench::memory::Ram;

struct Lone;
impl Chip for Lone {
    type State = Edges;
    const TARGETS: &'static [Target<Edges>] = &[Target {
        base: 0x100,
        shape: Shape::of::<Ram<4>>(),
        read: |_, view, access| sim::memory::read(&mut Ram::<4>, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Ram::<4>, view, access, value),
    }];
    const COUNTS: &'static [Counted<Edges>] = &[
        Counted { target: 0x100, edges: |e| e },
        Counted { target: 0x100, edges: |e| e },
    ];
}

fn main() {
    let clock = Clock::new(Freq::MAX, Instant::from_ps(0));
    let _ = Bus::<Lone>::new(Edges::new(Digital::clock(clock), Instant::from_ps(0)));
}
