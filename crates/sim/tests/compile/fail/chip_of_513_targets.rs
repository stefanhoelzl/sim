// A description has at most 512 targets, empty windows included: 513 don't compile once a bus reads the chip
// (specs/planned/memory-access/route.md, Decision 4).
use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

const EMPTY: Target<Ram<0>> = Target {
    base: 0,
    shape: Shape::of::<Ram<0>>(),
    read: |ram, view, access| sim::memory::read(ram, view, access),
    write: |ram, view, access, value| sim::memory::write(ram, view, access, value),
};

struct Crowded;
impl Chip for Crowded {
    type State = Ram<0>;
    const TARGETS: &'static [Target<Ram<0>>] = &[EMPTY; 513];
}

fn main() {
    let mut bus = Bus::<Crowded>::new(Ram);
    let word = Transfer::new(0, Width::W32).expect("an aligned word transfer at 0");
    let _ = bus.read(word, || Instant::from_ps(0));
}
