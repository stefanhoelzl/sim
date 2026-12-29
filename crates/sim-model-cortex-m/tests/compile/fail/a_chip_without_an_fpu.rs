// A chip says which FPU its core has: one that names none doesn't compile (specs/planned/floating-point/fp-state.md).
use sim::memory::{Chip, Shape, Target};
use sim::signal::Input;
use sim::time::Clock;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::CortexMChip;

#[derive(Clone, Debug, PartialEq)]
struct Small {
    ram: Ram<8>,
    clock: Input<Clock>,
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
    const CLOCK: fn(&Self) -> &Input<Clock> = |s| &s.clock;
}

fn main() {}
