// A core is made only by `Core::new`: no literal outside the engine (specs/architecture/exceptions.md, where every
// field of `Core` is private).
use sim::time::Cycles1;
use sim_engine::Core;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};

fn main() {
    let config = Armv8mConfig { priority_bits: PriorityBits::Four, dsp: true };
    let _core = Core {
        arch: Armv8m::new(config, |_| Cycles1::ONE).unwrap(),
    };
}
