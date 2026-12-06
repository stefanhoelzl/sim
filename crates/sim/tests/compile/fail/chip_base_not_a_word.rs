// A window's base is a multiple of 4: one at 2 doesn't compile once a bus reads the chip
// (specs/planned/memory-access/views.md, Decision 12).
use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

struct One;
impl Chip for One {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = &[Target {
        base: 2,
        shape: Shape::of::<Ram<4>>(),
        read: sim::memory::read::<Ram<4>>,
        write: sim::memory::write::<Ram<4>>,
    }];
}

fn main() {
    let mut bus = Bus::<One>::new(Ram);
    let word = Transfer::new(0, Width::W32).expect("an aligned word transfer at 0");
    let _ = bus.read(word, || Instant::from_ps(0));
}
