// A chip with a window over an address that the core's architecture answers itself doesn't compile with that core, here
// the last word of the System Control Space, 0xE000_E000 to 0xE000_EFFF (specs/architecture/interrupts.md,
// "The core's own registers").
use sim::memory::{Chip, Shape, Target};
use sim_arch_armv8m::Armv8m;
use sim_engine::Translator;
use sim_model_bench::memory::Ram;

struct Over;
impl Chip for Over {
    type State = Ram<8>;
    const TARGETS: &'static [Target<Ram<8>>] =
        &[Target { base: 0xE000_EFFC, shape: Shape::of::<Ram<8>>(), read: sim::memory::read, write: sim::memory::write }];
}

fn main() {
    Translator::<Armv8m, Over>::new().expect("the translator builds");
}
