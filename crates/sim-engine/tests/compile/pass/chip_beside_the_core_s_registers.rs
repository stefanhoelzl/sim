// A chip whose windows end where the core's own registers begin and begin where they end builds with an Armv8-M core
// (specs/architecture/interrupts.md, "The core's own registers"). Its build makes trybuild build the compile-fail cases
// too, where the error of a window over the registers comes at monomorphization, which `cargo check` doesn't reach.
use sim::memory::{Chip, Shape, Target};
use sim_arch_armv8m::Armv8m;
use sim_engine::Translator;
use sim_model_bench::memory::Ram;

struct Beside;
impl Chip for Beside {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = &[
        Target { base: 0xE000_DFFC, shape: Shape::of::<Ram<4>>(), read: sim::memory::read, write: sim::memory::write },
        Target { base: 0xE000_F000, shape: Shape::of::<Ram<4>>(), read: sim::memory::read, write: sim::memory::write },
    ];
}

fn main() {
    Translator::<Armv8m, Beside>::new().expect("the translator builds");
}
