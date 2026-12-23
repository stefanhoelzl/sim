// The architecture's state is opaque outside its crate: no other crate reads or writes a field of it
// but through the `testing` seam, which no build of the libraries holds
// (specs/planned/exceptions/run-interface.md, "Public API").
use sim::Translate;
use sim::time::Cycles1;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

fn main() {
    let config = Armv8mConfig { priority_bits: PriorityBits::Four, dsp: true };
    let mut arch = Armv8m::new(config, |_| Cycles1::ONE).unwrap();
    let state: &mut Armv8mState = arch.state_mut();
    state.pc = 0;
    let _r0 = state.r[0];
}
