//! An M33 has 3 to 8 priority bits: 2 doesn't compile.
use sim_cortex_m::PriorityBits;

fn main() {
    let _ = PriorityBits::of::<2>();
}
