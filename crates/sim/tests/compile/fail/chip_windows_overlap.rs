// A description is sorted by base, its windows apart: two windows that overlap don't compile once a bus reads the chip
// (specs/planned/memory-access/route.md, Decision 7).
use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

struct Overlapping;
impl Chip for Overlapping {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[
        Target {
            base: 0x2000_0000,
            shape: Shape::of::<Ram<8>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<8>, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Ram::<8>, view, access, value),
        },
        Target {
            base: 0x2000_0004,
            shape: Shape::of::<Ram<4>>(),
            read: |_, view, access| sim::memory::read(&mut Ram::<4>, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Ram::<4>, view, access, value),
        },
    ];
}

fn main() {
    let mut bus = Bus::<Overlapping>::new(());
    let word = Transfer::new(0, Width::W32).expect("an aligned word transfer at 0");
    let _ = bus.read(word, || Instant::from_ps(0));
}
