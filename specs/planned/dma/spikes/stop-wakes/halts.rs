//! `halts N`: N halts at a BKPT and resumes on the bench machine, nothing due: the cost of a stop, for callgrind.
use sim::memory::Bus;
use sim::time::{Clock, Freq, Instant};
use sim_engine::Translator;
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::{FLASH, SRAM, TestMachine};
use sim_model_cortex_m::{CortexM, CortexMConfig};
fn main() {
    let n: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    let mut bus = Bus::<BenchMachine>::new(BenchMachine::reset(Freq::from_hz(160_000_000).unwrap()));
    let flash = bus.view_mut(FLASH).unwrap();
    flash[..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
    flash[4..8].copy_from_slice(&(FLASH + 9).to_le_bytes());
    // BKPT; B back to it.
    flash[8..12].copy_from_slice(&[0x00, 0xBE, 0xFD, 0xE7]);
    let config = CortexMConfig { vtor: FLASH, halting_debug: true };
    let mut core = CortexM::new(config, bus, Translator::new().unwrap());
    for _ in 0..n {
        core.run_until(Instant::from_ps(u64::MAX / 2));
        core.resume(FLASH + 10).unwrap();
    }
    println!("{:?}", core.cycles());
    let _ = core::any::type_name::<Clock>();
}
