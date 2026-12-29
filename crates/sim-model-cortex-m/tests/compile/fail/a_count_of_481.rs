// A core with more interrupts than a Cortex-M33 can have, 480, doesn't compile (specs/architecture/interrupts.md,
// "The interrupts and their counts").
use sim::memory::{Bus, Chip, Connection, Shape, Target};
use sim::signal::{Input, Level, Output};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig, Interrupt, Line, Lines};

#[derive(Clone, Debug, PartialEq)]
struct Wired {
    ram: Ram<8>,
    clock: Input<Clock>,
    line: Output<Level>,
    lines: Lines,
}

struct Last;
impl Interrupt<Wired> for Last {
    const NUMBER: u16 = 0;
    const FROM: Option<u32> = None;
    const OUTPUT: fn(&Wired) -> &Output<Level> = |w| &w.line;
}

impl Chip for Wired {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[Target {
        base: 0,
        shape: Shape::of::<Ram<8>>(),
        read: |w, view, access| sim::memory::read(&mut w.ram, view, access),
        write: |w, view, access, value| sim::memory::write(&mut w.ram, view, access, value),
    }];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line<Last>>()];
}

impl CortexMChip for Wired {
    const CLOCK: fn(&Self) -> &Input<Clock> = |w| &w.clock;
    const FPU: Fpu = Fpu::NONE;
    const INTERRUPTS: u16 = 481;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|w| &mut w.lines);
}

fn main() {
    let clock = Clock::new(Freq::from_hz(1).expect("a frequency"), Instant::from_ps(0));
    let (ram, clock, line, lines) = (Ram, Input::new(clock), Output::new(Level::High), Lines::new());
    let bus = Bus::<Wired>::new(Wired { ram, clock, line, lines });
    let translator = Translator::new().expect("the translator builds");
    let mut core = CortexM::new(CortexMConfig { vtor: 0, halting_debug: false }, bus, translator);
    core.run_until(Instant::from_ps(0));
}
