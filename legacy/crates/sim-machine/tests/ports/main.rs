//! A `#[model]` model's inputs through its generated port table (ports.md "Inputs", "Reactions", "Watch guards and
//! filters"): a sampled input at its `k`-th edge, on a running clock input and on an unconnected one, a filter that
//! names `change`, a guard over a register field that unwatches a port group, the index and the effects a reaction
//! takes, and a polled input that a memoized read follows.
//!
//! The instance tests here drive one model's instance directly ([`sim_periph::instance_of`]), as the machine's slot
//! table does, and hand each wire's value to the port the handle names ([`sim_periph::model::ModelInput`]); the
//! probe's registers show what it received. The machine's delivery of the wires the generated handles record
//! ([`handles`]) has its tests in [`delivery`], [`filters`], and the modules that build machines.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

/// The register list of `Probe`: `CR` (`EN`, the guard of `lines`), `SR` (`RISES`, `LAST`, `TRG`), and `VIN`.
macro_rules! probe_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { EN @ 0 rw; }
            SR @ 0x4 reset 0x0 { RISES @ 0:8 ro; LAST @ 8:8 ro; TRG @ 16 ro; }
            VIN @ 0x8 reset 0x0 { V @ 0:16 ro; }
        } }
    };
}

/// A probe: a trigger sampled on its clock input at the second edge, four lines sampled on the root clock at the
/// third, and a polled level.
#[sim_regs_macro::model(regs = probe_regs)]
pub mod probe {
    use sim_periph::model::Effects;
    use sim_periph::time::{Change, LevelChange};
    use sim_periph::{Clock, Each, Level, Polled, PortNumber, Sampled, State, Warning};

    /// A line of the probe.
    pub type Line = PortNumber<1, 4>;

    /// The probe's description.
    pub struct Probe {}

    struct Model {
        pub hclk: Polled<Clock>,
        #[sampled(clock = *self.hclk, edges = 2)]
        pub trg: Sampled<Level>,
        pub vin: Polled<u16>,
        #[sampled(edges = 3)]
        pub lines: Each<Line, Sampled<bool>>,
        #[sampled(edges = 2)]
        pub edge: Sampled<Level>,
        rises: State<u8>,
        last: State<u8>,
    }

    impl Model {
        #[read(SR.RISES)]
        fn rises(&self) -> u8 {
            *self.rises
        }

        #[read(SR.LAST)]
        fn last(&self) -> u8 {
            *self.last
        }

        #[read(SR.TRG)]
        fn high(&self) -> bool {
            *self.trg == Level::High || *self.edge == Level::High
        }

        #[read(VIN.V)]
        fn level(&self) -> u16 {
            *self.vin
        }

        #[on(edge, when = change.is_rising())]
        fn rise(&mut self) {
            *self.rises += 1;
        }

        #[on(lines[n], when = *self.cr.en)]
        fn line(&mut self, fx: &mut Effects, n: Line, change: &Change<bool>) {
            *self.last = u8::try_from(n.number()).unwrap_or(0) * 10 + u8::from(change.to());
            fx.warn(Warning::Model {
                model: "Probe",
                name: "Line",
            });
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::{Line, Model};
        use sim_periph::model::ModelInput;
        use sim_periph::{Anchored, Clock, Level, PortIndex};

        /// `hclk`, input 0: the sampling clock of `trg`.
        pub const HCLK: ModelInput<Model, Anchored<Clock>> = Model::__input_hclk();

        /// `trg`, input 1.
        pub const TRG: ModelInput<Model, Level> = Model::__input_trg();

        /// `vin`, input 2.
        pub const VIN: ModelInput<Model, u16> = Model::__input_vin();

        /// `edge`, input 4.
        pub const EDGE: ModelInput<Model, Level> = Model::__input_edge();

        /// Line `number` of `lines`, input 3.
        ///
        /// # Panics
        /// If `number` is no line of the probe.
        #[must_use]
        pub fn line(number: usize) -> ModelInput<Model, bool> {
            let line = Line::try_from(number).expect("a line of the probe");
            Model::__input_lines(line.index())
        }
    }
}

pub mod bench;
pub mod clocks;
pub mod connectors;
pub mod core_effects;
pub mod cycles;
pub mod delivery;
pub mod filters;
pub mod handles;
pub mod model_core;
pub mod noted;
pub mod outputs;
pub mod pin_pairs;
pub mod pins;
pub mod placement;
pub mod survives;

use probe::Probe;
use probe::ports::{EDGE, HCLK, TRG, VIN, line};
type Model = <Probe as sim_periph::model::Description>::Model;
use sim_periph::model::{Description, InputValue, ModelDef, ModelInput};
use sim_periph::{Clock, Env, Instance, Instant, Level, Mmio, Size, StandInHost, Warning};

/// The probe's instance, started at 0, with its host.
struct Testbed {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Testbed {
    fn new() -> Self {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut testbed = Self {
            m: sim_periph::instance_of::<Model, StandInHost>(row, Probe::default().create()),
            host: StandInHost::default(),
        };
        testbed.m.move_to(std::num::NonZeroU32::MIN, 1);
        testbed.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut testbed.host,
        });
        testbed
    }

    /// The wire of `port` changes to `value` at `ps`: whether the delivery asked for a sampling.
    fn store<V: InputValue>(&mut self, port: ModelInput<Model, V>, value: V, ps: u64) -> bool {
        let at = Instant::from_ps(ps);
        self.m.store_input(port, (value, at), &mut self.host).timer
    }

    /// Runs every entry due up to `ps`, each at its own instant; the instants they ran at.
    fn run_to(&mut self, ps: u64) -> Vec<u64> {
        let mut ran = Vec::new();
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            self.m.fire_timer(&mut Env {
                now: at,
                host: &mut self.host,
            });
            ran.push(at.as_ps());
        }
        ran
    }

    /// The register at `offset` at `ps`.
    fn read(&mut self, offset: u32, ps: u64) -> u32 {
        let (access, mmio) = at(offset, ps);
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        self.m.read(access, mmio, env).value.expect("a register")
    }

    /// Writes `value` to the register at `offset` at `ps`.
    fn write(&mut self, offset: u32, value: u32, ps: u64) {
        let (access, mmio) = at(offset, ps);
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        self.m
            .write(access, mmio, value, env)
            .expect("the write answers");
    }
}

/// The routed access of `offset` at `ps`.
fn at(offset: u32, ps: u64) -> (sim_periph::regs::Access, Mmio) {
    let table = <Model as ModelDef>::REGISTERS.expect("registers");
    let located = (table.locate)(offset, Size::Word).expect("a register");
    let access = located.expect("a register");
    (access, Mmio::new(offset, Size::Word, Instant::from_ps(ps)))
}

/// `SR`: the rises, the last line with its level, and the trigger's level.
fn status(testbed: &mut Testbed, ps: u64) -> (u32, u32, u32) {
    let sr = testbed.read(0x4, ps);
    (sr & 0xFF, (sr >> 8) & 0xFF, (sr >> 16) & 1)
}

#[test]
fn the_table_lists_the_inputs_in_declaration_order() {
    let table = <Model as ModelDef>::PORTS;
    assert_eq!(
        format!("{table:?}"),
        r#"["hclk", "trg", "vin", "lines", "edge"]"#
    );
    let counts: Vec<usize> = table.inputs.iter().map(|i| i.count).collect();
    assert_eq!(counts, [1, 1, 1, 4, 1]);
}

#[test]
fn a_sampled_input_is_delivered_at_its_kth_edge_and_a_filter_passes_only_a_rise() {
    let mut testbed = Testbed::new();
    assert!(testbed.store(EDGE, Level::High, 100), "a sampling");
    assert_eq!(
        testbed.run_to(1_000),
        [102],
        "the second edge of the root clock"
    );
    assert_eq!(
        status(&mut testbed, 102),
        (1, 0, 1),
        "a rise passes the filter"
    );
    assert!(testbed.store(EDGE, Level::Low, 200));
    assert_eq!(testbed.run_to(1_000), [202]);
    assert_eq!(
        status(&mut testbed, 202),
        (1, 0, 0),
        "a fall is delivered, its reaction filtered out"
    );
}

#[test]
fn a_sampled_input_waits_while_its_clock_input_is_unconnected() {
    let mut testbed = Testbed::new();
    assert!(
        !testbed.store(TRG, Level::High, 100),
        "a stopped clock schedules nothing"
    );
    assert_eq!(testbed.run_to(10_000_000), [] as [u64; 0]);
    assert_eq!(status(&mut testbed, 10_000_000), (0, 0, 0));
}

#[test]
fn a_guard_over_a_register_field_unwatches_the_group_until_it_turns_true() {
    let mut testbed = Testbed::new();
    assert!(
        !testbed.store(line(3), true, 100),
        "unwatched: nothing sampled"
    );
    testbed.write(0x0, 1, 200);
    testbed.run_to(300);
    assert_eq!(status(&mut testbed, 300).1, 0, "the join reacts to nothing");
    assert!(testbed.store(line(2), true, 1_000));
    assert_eq!(
        testbed.run_to(1_003),
        [1_003],
        "the third edge on the root clock"
    );
    assert_eq!(
        status(&mut testbed, 1_003).1,
        21,
        "line 2's index and change"
    );
    let mut warnings = Vec::new();
    testbed.m.take_warnings(&mut warnings);
    assert_eq!(
        warnings,
        [Warning::Model {
            model: "Probe",
            name: "Line"
        }],
        "the reaction's effects"
    );
}

#[test]
fn a_polled_input_is_read_in_its_instant_with_no_sampling() {
    let mut testbed = Testbed::new();
    assert_eq!(testbed.read(0x8, 10), 0, "unconnected: the default");
    assert!(!testbed.store(VIN, 0x1234, 20), "no sampling");
    assert_eq!(
        testbed.read(0x8, 20),
        0x1234,
        "the memoized read follows the cell"
    );
}

#[test]
fn a_sampled_input_on_a_running_clock_input_is_delivered_at_the_kth_edge_after_its_change() {
    let mut testbed = Testbed::new();
    let hclk = sim_periph::time::check::anchor(Clock::root().divide(1_000));
    testbed.store(HCLK, hclk, 0);
    assert!(testbed.store(TRG, Level::High, 1_300), "a sampling");
    assert_eq!(
        testbed.run_to(2_999),
        [] as [u64; 0],
        "not at the first edge"
    );
    assert_eq!(status(&mut testbed, 2_999).2, 0);
    assert_eq!(
        testbed.run_to(10_000),
        [3_000],
        "the second edge after 1.3 ns"
    );
    assert_eq!(status(&mut testbed, 3_000).2, 1, "the rise delivered");
    assert!(testbed.store(TRG, Level::Low, 5_500));
    assert_eq!(testbed.run_to(10_000), [7_000]);
    assert_eq!(status(&mut testbed, 7_000).2, 0, "the fall delivered");
}
