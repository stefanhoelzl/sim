// A call of a function of the state names its architecture (`BlockOut::call_state`): the function's state alone doesn't
// give it.
use sim::BlockOut;
use sim_arch_armv8m::Armv8mState;

extern "C" fn own(_: &mut Armv8mState, _: u32) {}

fn call(out: &mut BlockOut) {
    out.call_state(own, 0);
}

fn main() {}
