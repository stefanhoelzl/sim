//! Without the priority bits, `build()` doesn't exist.
use sim_board::CortexM33;
use sim_cortex_m::{IrqLines, VectorTable};

fn main() {
    let _core = CortexM33::builder()
        .irq_lines(IrqLines::of::<126>())
        .boot(VectorTable::of::<0x0800_0000>())
        .build();
}
