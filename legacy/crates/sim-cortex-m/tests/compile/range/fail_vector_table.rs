//! `VTOR` needs 128-byte alignment: a table at 0x40 doesn't compile.
use sim_cortex_m::VectorTable;

fn main() {
    let _ = VectorTable::of::<0x40>();
}
