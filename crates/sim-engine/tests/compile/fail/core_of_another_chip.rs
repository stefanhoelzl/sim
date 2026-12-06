// A translator of one chip type doesn't run a core of another, whose chip its code's access would take for its own
// (specs/planned/memory-access/chip-type.md, invariant `space-is-the-core`, bus.md).
use sim::memory::{Chip, MemoryMapped, Bus, Target};
use sim_model_bench::memory::{Flash, Ram};
use sim::time::{Clock, CycleAt, Cycles1, Freq};
use sim::CycleBudget;
use sim_engine::Core;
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
    let mut core = Core::new(
        Armv8m::new(config, |_| Cycles1::ONE).unwrap(),
        Armv8mState::default(),
        Clock::new(Freq::from_hz(1).unwrap()).unwrap(),
        CycleBudget::new(CycleAt::ZERO),
        Bus::<Data>::new(Ram::new(vec![0; 4])),
    );
    let mut translator = Translator::<Armv8m, Rom>::new().unwrap();
    translator.run(&mut core);
}
