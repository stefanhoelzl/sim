// A translator of one chip type doesn't run a core of another, whose chip its code's access would take for its own
// (specs/planned/memory-access/chip-type.md, invariant `space-is-the-chip`).
use sim::memory::{Chip, Flash, MemoryMapped, Ram, Soc, Target};
use sim::time::{Clock, CycleAt, Cycles1, Freq};
use sim::{Core, CycleBudget};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

struct Rom;
impl Chip for Rom {
    type State = Flash;
    const TARGETS: &'static [Target<Flash>] =
        &[Target { base: 0, size: 4, peek: None, read: Flash::read, write: Flash::write }];
}

struct Data;
impl Chip for Data {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] =
        &[Target { base: 0, size: 4, peek: None, read: Ram::read, write: Ram::write }];
}

fn main() {
    let config = Armv8mConfig { priority_bits: PriorityBits::Four, dsp: true };
    let mut core = Core {
        isa: Armv8m::new(config, |_| Cycles1::ONE).unwrap(),
        state: Armv8mState::default(),
        clock: Clock::new(Freq::from_hz(1).unwrap()).unwrap(),
        budget: CycleBudget::new(CycleAt::ZERO),
        soc: Soc::<Data>::new(Ram::new(vec![0; 4])),
    };
    let mut translator = Translator::<Armv8m, Rom>::new().unwrap();
    translator.run(&mut core);
}
