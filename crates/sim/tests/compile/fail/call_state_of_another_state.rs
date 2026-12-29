// A block's code calls only functions of its architecture's own state: a call names the architecture, whose state the
// function takes (`BlockOut::call_state`).
use sim::BlockOut;
use sim_arch_armv8m::{Armv8m, Armv8mState};

#[repr(C)]
struct OtherState {
    pc: u32,
}

extern "C" fn own(_: &mut Armv8mState, _: u32) {}

extern "C" fn other(_: &mut OtherState, _: u32) {}

fn call(out: &mut BlockOut) {
    out.call_state::<Armv8m>(own, 0);
    out.call_state::<Armv8m>(other, 0);
}

fn main() {}
