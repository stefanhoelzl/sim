//! An M33 has 1 to 480 interrupt lines: 0 doesn't compile.
use sim_cortex_m::IrqLines;

fn main() {
    let _ = IrqLines::of::<0>();
}
