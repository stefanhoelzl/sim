use sim_cortex_m::{CortexM, CortexMSpec};
use sim_periph::Freq;
use sim_periph::describe::InputHandle;
use sim_periph_generic::FixedClock;

use super::{Node, Paths, unattached};
use crate::{BuildError, Composite, Machine};

/// A bulb: the inputs `power` (one port) and `dim` (four), and the value output `level`.
#[sim_regs_macro::model]
pub mod bulb {
    use sim_periph::{Each, Polled, PortNumber, State};

    /// The ports of `dim`.
    pub(crate) type Dim = PortNumber<0, 3>;

    /// The bulb's description.
    pub struct Bulb {}

    struct Model {
        pub power: Polled<u8>,
        pub dim: Each<Dim, Polled<u8>>,
        lit: State<bool>,
    }

    impl Model {
        /// The bulb's level.
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn level(&self) -> u8 {
            u8::from(*self.lit)
        }
    }

    /// An end of the bulb that no generated handle carries.
    pub(crate) mod ends {
        use super::Model;
        use sim_periph::model::ModelInput;

        /// The end of `power`, built by hand at the position `input` of the port table.
        pub(crate) const fn power_at(input: u16) -> ModelInput<Model, u8> {
            ModelInput {
                input,
                ..Model::__input_power()
            }
        }
    }
}

use bulb::Bulb;

/// A clocked core and three bulbs.
#[derive(Composite)]
struct Room {
    cpu: CortexM,
    hclk: FixedClock,
    a: Bulb,
    b: Bulb,
    c: Bulb,
}

fn room() -> Room {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    let (a, b, c) = (Bulb::default(), Bulb::default(), Bulb::default());
    Room { cpu, hclk, a, b, c }
}

fn error(room: &Room) -> BuildError {
    Machine::build(room).err().unwrap()
}

#[test]
fn every_input_no_wire_drives_is_unconnected_and_a_group_counts_once() {
    let room = room();
    room.a.level().to(room.b.power());
    room.a.level().to(room.c.dim(3));
    room.b.level().to(room.c.dim(2));
    let m = Machine::build(&room).unwrap();
    let open: Vec<(&str, &str)> = m
        .unconnected()
        .iter()
        .map(|(n, p)| (n.as_str(), *p))
        .collect();
    let open = &open[open.iter().position(|o| o.0 == "a").unwrap()..];
    assert_eq!(
        open,
        [("a", "power"), ("a", "dim"), ("b", "dim"), ("c", "power")],
        "fan-out from a, a group with driven ports is connected"
    );
}

#[test]
fn a_port_number_outside_its_input_fails_the_build() {
    let room = room();
    room.a.level().to(room.b.dim(4));
    let e = error(&room);
    assert_eq!(
        e,
        BuildError::PortOutOfRange {
            part: "b".to_owned(),
            port: "dim",
            index: 4
        }
    );
    assert_eq!(e.to_string(), "b.dim has no port 4");
    let room = self::room();
    let part = sim_periph::model::Description::part(&room.b);
    let stray = InputHandle::<Bulb, u8>::of(part, bulb::ends::power_at(7));
    room.a.level().to(stray);
    assert!(
        matches!(
            error(&room),
            BuildError::PortOutOfRange {
                port: "",
                index: 0,
                ..
            }
        ),
        "a hand-built end at a port the table doesn't have has no number"
    );
}

#[test]
fn two_drivers_of_a_value_input_fail_the_build() {
    let room = room();
    room.a.level().to(room.c.dim(1));
    room.b.level().to(room.c.dim(1));
    let e = error(&room);
    assert_eq!(
        e,
        BuildError::MultipleDrivers {
            part: "c".to_owned(),
            port: "dim",
            index: 1
        }
    );
    assert_eq!(e.to_string(), "c.dim[1] has more than one driver");
}

#[test]
fn a_wire_to_a_part_outside_the_description_fails_the_build() {
    let room = room();
    let stray = Bulb::default();
    room.a.level().to(stray.power());
    assert_eq!(
        error(&room),
        BuildError::Unreachable {
            from: "a".to_owned(),
            part: std::any::type_name::<Bulb>()
        }
    );
    let room = self::room();
    room.a.level().to(Bulb::default().power());
    assert!(
        matches!(error(&room), BuildError::Unreachable { .. }),
        "a dropped receiver"
    );
}

/// A part with one master port `P0` and no inputs.
struct MasterNode {
    header: super::super::Header,
}

impl Node for MasterNode {
    fn header(&self) -> &super::super::Header {
        &self.header
    }

    fn master_ports(&self) -> Vec<&'static str> {
        vec!["P0"]
    }

    fn add(&self, name: &str, b: &mut super::super::Build) -> Result<(), BuildError> {
        let _ = (name, b);
        Ok(())
    }
}

/// A master port no interconnect attaches is unattached, so `Machine::unconnected()` lists it.
#[test]
fn a_master_port_no_interconnect_attaches_is_unattached() {
    let node = MasterNode {
        header: super::super::Header::new::<MasterNode>(),
    };
    assert_eq!(unattached(&node, &Paths::default()), ["P0"]);
}
