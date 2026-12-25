// A translator of one chip type doesn't run a core on the bus of another, which its code's access would take for its own
// (specs/architecture/memory.md, "A chip as a type", invariant `space-is-the-bus`).
use sim::memory::{Chip, Shape, Bus, Target};
use sim_model_bench::memory::{Flash, Ram};
use sim::time::{Clock, CycleCount, Cycles1, Freq, Instant};
use sim::Budget;
use sim_engine::{Core, TrackedBus};
use sim_engine::Translator;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};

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
    );
    let mut bus = TrackedBus::new(Bus::<Data>::new(Ram));
    let mut translator = Translator::<Armv8m, Rom>::new().expect("the translator builds");
    let clock = Clock::new(Freq::from_hz(1).expect("1 Hz is a frequency"), Instant::from_ps(0));
    let budget = Budget { clock: sim::time::CoreClock::new(clock), first: sim::time::CycleAt::ZERO, cycles: CycleCount::ZERO };
    translator.run(&mut core, &mut bus, budget);
}
