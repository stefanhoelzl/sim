// A core with more interrupts than a Cortex-M33 can have, 480, doesn't compile (specs/architecture/interrupts.md,
// "The interrupts and their counts").
use sim::memory::{Bus, Chip, Connection, ModelId, Producer, Shape, Target};
use sim::signal::{Digital, Input, Outputs};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig, Line, Lines};

#[derive(Clone, Debug, PartialEq)]
struct Wired {
    ram: Ram<8>,
    clock: Input<Digital>,
    line: Outputs<Digital, 1>,
    lines: Lines,
}

struct Host;
impl Producer<Wired> for Host {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Wired) -> &mut Self::Outputs = |w| &mut w.line;
}

impl Chip for Wired {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[Target {
        base: 0,
        shape: Shape::of::<Ram<8>>(),
        read: |w, view, access| sim::memory::read(&mut w.ram, view, access),
        write: |w, view, access, value| sim::memory::write(&mut w.ram, view, access, value),
    }];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Host, 0, Line<0>>()];
}

impl CortexMChip for Wired {
    const CLOCK: fn(&Self) -> &Input<Digital> = |w| &w.clock;
    const FPU: Fpu = Fpu::NONE;
    const INTERRUPTS: u16 = 481;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|w| &mut w.lines);
}

fn main() {
    let clock = Clock::new(Freq::from_hz(1).expect("a frequency"), Instant::from_ps(0));
    let (ram, clock, line, lines) = (Ram, Input::new(Digital::clock(clock)), Outputs::new([Digital::HIGH]), Lines::new());
    let bus = Bus::<Wired>::new(Wired { ram, clock, line, lines });
    let translator = Translator::new().expect("the translator builds");
    let mut core = CortexM::new(CortexMConfig { vtor: 0, halting_debug: false }, bus, translator);
    core.run_until(Instant::from_ps(0));
}
