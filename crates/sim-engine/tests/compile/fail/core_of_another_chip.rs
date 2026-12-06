// A translator of one chip type doesn't run a core of another, whose chip its code's access would take for its own
// (specs/planned/memory-access/chip-type.md, invariant `space-is-the-core`, bus.md).
use sim::memory::{Chip, Shape, Bus, Target};
use sim_model_bench::memory::{Flash, Ram};
use sim::time::{Clock, CycleAt, Cycles1, Freq};
use sim::CycleBudget;
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

struct Rom;
impl Chip for Rom {
    type State = Flash<4>;
    const TARGETS: &'static [Target<Flash<4>>] =
        &[Target { base: 0, shape: Shape::of::<Flash<4>>(), read: sim::memory::read, write: sim::memory::write }];
}

struct Data;
impl Chip for Data {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] =
        &[Target { base: 0, shape: Shape::of::<Ram<4>>(), read: sim::memory::read, write: sim::memory::write }];
}

fn main() {
    let config = Armv8mConfig { priority_bits: PriorityBits::Four, dsp: true };
    let mut core = Core::new(
        Armv8m::new(config, |_| Cycles1::ONE).expect("the Armv8m configuration is valid"),
        Armv8mState::default(),
        Clock::new(Freq::from_hz(1).expect("1 Hz is a frequency")).expect("a clock of 1 Hz"),
        CycleBudget::new(CycleAt::ZERO),
        Bus::<Data>::new(Ram),
    );
    let mut translator = Translator::<Armv8m, Rom>::new().expect("the translator builds");
    translator.run(&mut core);
}
