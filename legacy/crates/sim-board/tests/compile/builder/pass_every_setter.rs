//! With the three setters, in any order, `build()` exists.
use sim_board::CortexM33;
use sim_cortex_m::{IrqLines, PriorityBits, VectorTable};

fn main() {
    let _core: CortexM33 = CortexM33::builder()
        .boot(VectorTable::of::<0>())
        .priority_bits(PriorityBits::of::<3>())
        .irq_lines(IrqLines::of::<32>())
        .build();
}
