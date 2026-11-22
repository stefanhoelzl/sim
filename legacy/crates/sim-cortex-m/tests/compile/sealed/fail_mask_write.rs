//! PRIMASK, FAULTMASK and BASEPRI have one writer, which keeps the core's copy: a direct write doesn't compile.
use sim_cortex_m::CortexMRegisters;

fn main() {
    let mut regs = CortexMRegisters::default();
    regs.primask = 1;
    regs.faultmask = 1;
    regs.basepri = 0x40;
}
