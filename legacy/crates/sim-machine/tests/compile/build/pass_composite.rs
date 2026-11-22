//! A composite whose fields are a core, a clock, and a `#[model]` description builds; so does a generic composite
//! whose parameter is a description or a component.
use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{Component, Composite, Machine};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

#[sim_regs_macro::model]
pub mod lamp {
    use sim_periph::State;

    /// The lamp's description.
    pub struct Lamp {}

    struct Model {
        on: State<bool>,
    }
}

#[derive(Composite)]
struct Board<P> {
    cpu: CortexM,
    hclk: FixedClock,
    lamp: lamp::Lamp,
    more: P,
}

fn build<C: Component>(desc: &C) -> bool {
    Machine::build(desc).is_ok()
}

fn main() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder().freq(Freq::hz(1_000_000).unwrap()).build();
    hclk.clock().to(cpu.processor_clock());
    let board = Board { cpu, hclk, lamp: lamp::Lamp::default(), more: lamp::Lamp::default() };
    assert!(build(&board));
}
