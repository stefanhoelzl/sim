// A model's SIZE is a multiple of 4: a window of 6 bytes doesn't compile once a bus reads the chip
// (specs/planned/memory-access/views.md, Decision 12).
use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim_model_bench::memory::Absent;
use sim::time::Instant;

struct One;
impl Chip for One {
    type State = Absent<6>;
    const TARGETS: &'static [Target<Absent<6>>] = &[Target {
        base: 0,
        shape: Shape::of::<Absent<6>>(),
        read: sim::memory::read::<Absent<6>>,
        write: sim::memory::write::<Absent<6>>,
    }];
}

fn main() {
    let mut bus = Bus::<One>::new(Absent);
    let word = Transfer::new(0, Width::W32).expect("an aligned word transfer at 0");
    let _ = bus.read(word, || Instant::from_ps(0));
}
