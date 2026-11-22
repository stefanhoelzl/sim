// An output with its target takes no further middleware (the middleware sits in front of the target, so it comes
// before `.to`).
#[path = "parts.rs"]
mod parts;
use parts::cpu;
use parts::pass::Pass;
use sim_cortex_m::CorePort;
use sim_machine::{BusMatrix, Memory, MemoryBlock};

fn main() {
    let (cpu, guard) = (cpu(), Pass::default());
    let sram = MemoryBlock::new(Memory::ram(0x1000));
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::SAhb));
    let _ = matrix.output(0x2000_0000..0x2000_1000).to(&sram).with(guard.middleware());
}
