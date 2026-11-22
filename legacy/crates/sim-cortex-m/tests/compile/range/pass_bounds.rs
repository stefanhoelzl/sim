//! The bounds of each range build.
use sim_cortex_m::{IrqLines, PriorityBits, VectorTable};

fn main() {
    let _ = (IrqLines::of::<1>(), IrqLines::of::<480>());
    let _ = (PriorityBits::of::<3>(), PriorityBits::of::<8>());
    let _ = (VectorTable::of::<0>(), VectorTable::of::<0x0800_0000>());
}
