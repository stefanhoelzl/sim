// A core is made only by `Core::new`, which gives it its code tracking: no literal outside the engine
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
    let _core = Core {
        isa: Armv8m::new(config, |_| Cycles1::ONE).unwrap(),
        state: Armv8mState::default(),
        clock: Clock::new(Freq::from_hz(1).unwrap()).unwrap(),
        budget: CycleBudget::new(CycleAt::ZERO),
        bus: Bus::<Rom>::new(Flash::new(vec![0; 4])),
    };
}
