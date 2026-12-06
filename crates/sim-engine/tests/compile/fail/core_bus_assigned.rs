// A core's bus changes only through `Core::bus_mut`, which takes a fresh key of its code: no assignment to its field
// (specs/planned/memory-access/bus.md, "Interfaces").
use sim::memory::{Bus, Chip, Shape, Target};
use sim_model_bench::memory::Flash;
use sim::time::{Clock, CycleAt, Cycles1, Freq};
use sim::CycleBudget;
use sim_engine::Core;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

struct Rom;
impl Chip for Rom {
    type State = Flash<4>;
    const TARGETS: &'static [Target<Flash<4>>] =
        &[Target { base: 0, shape: Shape::of::<Flash<4>>(), read: sim::memory::read, write: sim::memory::write }];
}

fn main() {
    let config = Armv8mConfig { priority_bits: PriorityBits::Four, dsp: true };
    let mut core = Core::new(
        Armv8m::new(config, |_| Cycles1::ONE).unwrap(),
        Armv8mState::default(),
        Clock::new(Freq::from_hz(1).unwrap()).unwrap(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::<Rom>::new(Flash),
    );
    let mut ones = Bus::<Rom>::new(Flash);
    ones.view_mut(0).unwrap().fill(1);
    core.bus = ones;
}
