// No other crate makes the architecture's state by a literal: its fields are its crate's, but behind the `testing`
// seam, which no build of the libraries holds (specs/planned/exceptions/run-interface.md, "Public API").
use sim_arch_armv8m::Armv8mState;

fn main() {
    let _state = Armv8mState { pc: 0 };
}
