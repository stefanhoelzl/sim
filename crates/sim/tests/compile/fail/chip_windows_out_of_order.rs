// A description is sorted by base, its windows apart: two windows out of order don't compile once a bus reads the chip
// (specs/planned/memory-access/route.md, Decision 7).
use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim_model_bench::memory::Ram;
use sim::time::Instant;

/// A RAM of 4 bytes at `base`.
const fn ram(base: u32) -> Target<Ram<4>> {
    Target {
        base,
        shape: Shape::of::<Ram<4>>(),
        read: |ram, view, access| sim::memory::read(ram, view, access),
        write: |ram, view, access, value| sim::memory::write(ram, view, access, value),
    }
}

struct OutOfOrder;
impl Chip for OutOfOrder {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = &[ram(0x2000_0000), ram(0x0800_0000)];
}

fn main() {
    let mut bus = Bus::<OutOfOrder>::new(Ram);
    let word = Transfer::new(0, Width::W32).expect("an aligned word transfer at 0");
    let _ = bus.read(word, || Instant::from_ps(0));
}
