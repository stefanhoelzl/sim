// A chip says which FPU its core has: one that names none doesn't compile (specs/architecture/floating-point.md).
use sim::memory::{Chip, Shape, Target};
use sim::signal::{Digital, Input};
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::CortexMChip;

#[derive(Clone, Debug, PartialEq)]
struct Small {
    ram: Ram<8>,
    clock: Input<Digital>,
}

impl Chip for Small {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[Target {
        base: 0,
        shape: Shape::of::<Ram<8>>(),
        read: |s, view, access| sim::memory::read(&mut s.ram, view, access),
        write: |s, view, access, value| sim::memory::write(&mut s.ram, view, access, value),
    }];
}

impl CortexMChip for Small {
    const CLOCK: fn(&Self) -> &Input<Digital> = |s| &s.clock;
}

fn main() {}
