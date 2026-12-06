// A core's bus changes only through `Core::bus_mut`, which takes a fresh key of its code: no assignment to its field
// (specs/planned/memory-access/bus.md, "Interfaces").
use sim::memory::{Bus, Chip, MemoryMapped, Target};
use sim_model_bench::memory::Flash;
use sim::time::{Clock, CycleAt, Cycles1, Freq};
use sim::CycleBudget;
use sim_engine::Core;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

struct Rom;
impl Chip for Rom {
    type State = Flash;
    const TARGETS: &'static [Target<Flash>] =
        &[Target { base: 0, size: 4, peek: None, read: Flash::read, write: Flash::write }];
}

fn main() {
    let config = Armv8mConfig { priority_bits: PriorityBits::Four, dsp: true };
    let mut core = Core::new(
        Armv8m::new(config, |_| Cycles1::ONE).unwrap(),
        Armv8mState::default(),
        Clock::new(Freq::from_hz(1).unwrap()).unwrap(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::<Rom>::new(Flash::new(vec![0; 4])),
    );
    core.bus = Bus::<Rom>::new(Flash::new(vec![1; 4]));
}
