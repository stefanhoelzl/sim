// A tracked bus changes only through `TrackedBus::bus_mut`, which takes a fresh key of its code: no assignment to the bus
// inside it (specs/architecture/memory.md, "Code tracking").
use sim::memory::{Bus, Chip, Shape, Target};
use sim_model_bench::memory::Flash;
use sim_engine::TrackedBus;

struct Rom;
impl Chip for Rom {
    type State = Flash<4>;
    const TARGETS: &'static [Target<Flash<4>>] =
        &[Target { base: 0, shape: Shape::of::<Flash<4>>(), read: sim::memory::read, write: sim::memory::write }];
}

fn main() {
    let mut bus = TrackedBus::new(Bus::<Rom>::new(Flash));
    let mut ones = Bus::<Rom>::new(Flash);
    ones.view_mut(0).expect("the flash has a view").fill(1);
    bus.tracked.bus = ones;
}
