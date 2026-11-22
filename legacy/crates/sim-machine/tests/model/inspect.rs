//! The inspection seam of machine tests (hidden, kept until phase 6) for a `#[model]` part, from outside its model
//! module: `Machine::find` by the part's path and its description's type, and `Machine::model` reads the part's
//! `Model`.

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{Composite, Handle, Machine};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

/// A lamp whose state a test reads through the machine.
#[sim_regs_macro::model]
pub mod lamp {
    use sim_periph::State;

    /// The lamp's description.
    pub struct Lamp {}

    struct Model {
        #[default(3)]
        level: State<u8>,
    }

    impl Model {
        /// The lamp's level, for the test.
        pub(crate) fn level(&self) -> u8 {
            *self.level
        }
    }
}

/// A board with a core, its clock, and two lamps.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    lamp: lamp::Lamp,
    spare: lamp::Lamp,
}

fn machine() -> Machine {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Board {
        cpu,
        hclk,
        lamp: lamp::Lamp::default(),
        spare: lamp::Lamp::default(),
    };
    Machine::build(&board).expect("the board builds")
}

#[test]
fn a_handle_found_by_its_description_reads_the_parts_model() {
    let m = machine();
    let lamp: Handle<lamp::Lamp> = m.find("lamp").expect("the lamp");
    let spare: Handle<lamp::Lamp> = m.find("spare").expect("the spare lamp");
    assert_ne!(lamp.slot(), spare.slot());
    let model: &<lamp::Lamp as sim_periph::model::Description>::Model = m.model(lamp);
    assert_eq!(model.level(), 3);
}

#[test]
fn a_part_of_another_type_or_path_is_not_found() {
    let m = machine();
    assert!(m.find::<lamp::Lamp>("hclk").is_none());
    assert!(m.find::<FixedClock>("lamp").is_none());
    assert!(m.find::<lamp::Lamp>("nothing").is_none());
}
