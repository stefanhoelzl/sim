use sim_cortex_m::{CortexM, CortexMSpec};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

use super::*;
use crate::{Composite, Machine};

/// A lamp: a `#[model]` model without registers.
#[sim_regs_macro::model]
pub mod lamp {
    use sim_periph::State;

    /// The lamp's description.
    pub struct Lamp {}

    struct Model {
        on: State<bool>,
    }
}

/// A fan: a second `#[model]` model, so the slots show their types.
#[sim_regs_macro::model]
pub mod fan {
    use sim_periph::State;

    /// The fan's description.
    pub struct Fan {}

    struct Model {
        speed: State<u8>,
    }
}

use fan::Fan;
use lamp::Lamp;

/// Two fields of any kind in field order.
#[derive(Composite)]
struct Pair<A, B> {
    a: A,
    b: B,
}

/// A clocked core and the composite `parts`.
#[derive(Composite)]
struct Board<P> {
    cpu: CortexM,
    hclk: FixedClock,
    parts: P,
}

fn board<P>(parts: P) -> Board<P> {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    Board { cpu, hclk, parts }
}

/// The names of the registered parts of `desc`, or the flattening's error.
fn names<C: Register>(desc: &C) -> Result<Vec<String>, BuildError> {
    let mut at = Flatten::default();
    at.field("soc", desc);
    Ok(at.finish()?.into_iter().map(|(name, _)| name).collect())
}

#[test]
fn the_flattening_names_the_parts_by_their_paths_in_field_order() {
    let desc = Pair {
        a: Lamp::default(),
        b: Pair {
            a: Fan::default(),
            b: Lamp::default(),
        },
    };
    assert_eq!(names(&desc).unwrap(), ["soc.a", "soc.b.a", "soc.b.b"]);
}

#[test]
fn a_part_in_two_places_is_refused_at_its_second_path() {
    let lamp = Lamp::default();
    let mut at = Flatten::default();
    at.field("x", &lamp);
    assert!(lamp.part().claimed(), "the first visit claims it");
    at.field("y", &lamp);
    at.field("z", &lamp);
    assert_eq!(
        at.finish().err().unwrap(),
        BuildError::AlreadyBuilt("y".to_owned()),
        "the first problem"
    );
}

#[test]
fn a_description_builds_once() {
    let lamp = Lamp::default();
    assert_eq!(names(&lamp).unwrap(), ["soc"]);
    assert_eq!(
        names(&lamp).unwrap_err(),
        BuildError::AlreadyBuilt("soc".to_owned())
    );
}

#[test]
fn a_failed_flattening_still_counts_its_parts_as_built() {
    let (lamp, other) = (Lamp::default(), Fan::default());
    let mut at = Flatten::default();
    at.field("a", &lamp);
    at.field("b", &lamp);
    at.field("c", &other);
    assert!(at.finish().is_err());
    assert_eq!(
        names(&other).unwrap_err(),
        BuildError::AlreadyBuilt("soc".to_owned())
    );
}

#[test]
fn a_boxed_component_is_the_component_in_the_box() {
    let boxed: Box<dyn Component> = Box::new(Pair {
        a: Lamp::default(),
        b: Fan::default(),
    });
    assert_eq!(names(&boxed).unwrap(), ["soc.a", "soc.b"]);
}

#[test]
fn the_flattening_shows_its_path_and_error() {
    struct Show;
    impl Register for Show {
        fn register(&self, at: &mut Flatten) {
            assert_eq!(
                format!("{at:?}"),
                r#"Flatten { path: ["soc", "a"], error: None, .. }"#
            );
        }
    }
    let mut at = Flatten::default();
    at.field(
        "soc",
        &Pair {
            a: Show,
            b: Lamp::default(),
        },
    );
}

#[test]
fn a_composite_of_descriptions_builds_one_slot_per_model_in_field_order() {
    let desc = board(Pair {
        a: Lamp::default(),
        b: Pair {
            a: Fan::default(),
            b: Lamp::default(),
        },
    });
    let m = Machine::build(&desc).unwrap();
    let parts: Vec<(&str, &str)> = m.parts().map(|p| (p.name, p.model)).collect();
    let names: Vec<&str> = parts.iter().map(|p| p.0).collect();
    assert_eq!(names, ["cpu", "hclk", "parts.a", "parts.b.a", "parts.b.b"]);
    let models: Vec<&str> = parts[2..].iter().map(|p| p.1).collect();
    assert_eq!(
        models,
        [
            std::any::type_name::<Lamp>(),
            std::any::type_name::<Fan>(),
            std::any::type_name::<Lamp>()
        ],
        "each slot lists as its description"
    );
}

#[test]
fn a_described_part_is_built_once_and_has_one_parent() {
    let lamp = Lamp::default();
    assert_eq!(names(&lamp).unwrap(), ["soc"]);
    let error = |r: Result<Machine, BuildError>| r.err().unwrap();
    let shared = board(Twice(Lamp::default()));
    assert_eq!(
        error(Machine::build(&shared)),
        BuildError::AlreadyBuilt("parts.b".to_owned())
    );
    assert_eq!(
        error(Machine::build(&board(Twice(lamp)))),
        BuildError::AlreadyBuilt("parts.a".to_owned())
    );
}

/// The same description as two fields.
struct Twice<D>(D);

impl<D: Register> Register for Twice<D> {
    fn register(&self, at: &mut Flatten) {
        at.field("a", &self.0);
        at.field("b", &self.0);
    }
}

impl<D: Register> Component for Twice<D> {}

/// The register list of `Dial`: one register.
macro_rules! dial_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            POS @ 0x0 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// A dial: a `#[model]` model with registers.
#[sim_regs_macro::model(regs = dial_regs)]
pub mod dial {
    /// The dial's description.
    pub struct Dial {}

    struct Model {}
}

#[test]
fn a_described_part_with_registers_registers_its_images() {
    let m = Machine::build(&board(dial::Dial::default())).unwrap();
    let images = m.registered_images();
    let (name, pages) = images.last().unwrap();
    assert_eq!(*name, "parts");
    assert!(!pages.is_empty(), "the register block's image");
}
