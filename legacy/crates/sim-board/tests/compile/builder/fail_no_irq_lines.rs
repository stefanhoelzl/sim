//! Without the interrupt lines, `build()` doesn't exist.
use sim_board::CortexM33;
use sim_cortex_m::{PriorityBits, VectorTable};

fn main() {
    let _core = CortexM33::builder()
        .priority_bits(PriorityBits::of::<4>())
        .boot(VectorTable::of::<0x0800_0000>())
        .build();
}
