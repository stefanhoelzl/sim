// Only a core's instance makes a `Halted` token, and only while the core is halted: code outside sim-periph
// cannot make one to reach the guest registers of a running core.
fn main() {
    let mut registers = 0_u32;
    let _ = sim_periph::Halted(&mut registers);
}
