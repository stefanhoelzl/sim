//! Without the boot address, `build()` doesn't exist.
use sim_board::CortexM33;
use sim_cortex_m::{IrqLines, PriorityBits};

fn main() {
    let _core = CortexM33::builder()
        .irq_lines(IrqLines::of::<126>())
        .priority_bits(PriorityBits::of::<4>())
        .build();
}
