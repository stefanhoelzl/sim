// An input's middleware after the input; an output's middleware, then its target, then its clock and the inputs
// that reach it; a nested bus behind an output with its input from the matrix: the full order builds.
#[path = "parts.rs"]
mod parts;
use parts::cpu;
use parts::pass::Pass;
use sim_cortex_m::CorePort;
use sim_machine::{Bus, BusMatrix, Memory, MemoryBlock};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

fn main() {
    let cpu = cpu();
    let (front, guard) = (Pass::default(), Pass::default());
    let hclk = FixedClock::builder().freq(Freq::hz(1_000_000).unwrap()).build();
    let (flash, sram) = (MemoryBlock::new(Memory::flash(0x1000)), MemoryBlock::new(Memory::ram(0x1000)));
    let (matrix, apb) = (BusMatrix::new(), Bus::new());
    let c_ahb = matrix.input(cpu.port(CorePort::CAhb)).with(front.middleware());
    let s_ahb = matrix.input(cpu.port(CorePort::SAhb));
    matrix.output(0x0800_0000..0x0800_1000).to(&flash).from([c_ahb]);
    let _ = matrix
        .output(0x2000_0000..0x2000_1000)
        .with(guard.middleware())
        .to(&sram)
        .clocked_by(hclk.clock())
        .from([s_ahb]);
    matrix.output(0x4000_0000..0x4001_0000).to(&apb);
    let _ = apb.input(&matrix).with(front.middleware());
}
