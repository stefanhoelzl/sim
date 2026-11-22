//! A `#[model]` model's value outputs and stream outputs (ports.md "Value outputs", "Stream outputs").
//!
//! Each `pub fn` is an output with its slot in the generated output store, evaluated through `ModelDef::output`; a
//! receiver takes its net change at the commit, a timeline from its next change. A `Stream<T>` field is a stream
//! output whose items a wire takes after the commit.
//!
//! As in [`super`], the tests drive the model's instance and read each output through the entry the expansion emits
//! (`Model::__output_<name>`, `Model::__stream_<name>`).
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

/// A source: a command input whose reaction changes its cells, and its outputs `irq`, `line[2]`, `wave` (a
/// timeline that rises at `edge`), and the stream `tx`.
#[sim_regs_macro::model]
pub mod source {
    use sim_periph::time::Change;
    use sim_periph::{Instant, PortNumber, Sampled, State, Step, Stream, Timeline};

    /// A line of the source.
    pub type Line = PortNumber<0, 1>;

    /// The source's description.
    pub struct Source {}

    struct Model {
        pub cmd: Sampled<u8>,
        pub tx: Stream<u8>,
        level: State<bool>,
        lines: State<[u8; 2]>,
        edge: State<u64>,
    }

    impl Model {
        /// The level.
        #[must_use]
        pub fn irq(&self) -> bool {
            *self.level
        }

        /// The count of line `n`.
        #[must_use]
        pub fn line(&self, n: Line) -> u8 {
            self.lines[n.number()]
        }

        /// Low, then high from `edge` on where it is set.
        #[must_use]
        pub fn wave(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(*self.edge), *self.edge != 0)
        }

        /// 1 raises the level, 2 lowers it, 3 raises and lowers it, 4 counts line 1, 5 pushes 7 and 8, 6 places
        /// the wave's rise at 5 ns.
        #[on(cmd)]
        fn command(&mut self, change: &Change<u8>) {
            match change.to() {
                1 => *self.level = true,
                2 => *self.level = false,
                3 => {
                    *self.level = true;
                    *self.level = false;
                }
                4 => self.lines[1] += 1,
                5 => {
                    self.tx.push(7);
                    self.tx.push(8);
                }
                _ => *self.edge = 5_000,
            }
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use sim_periph::model::ModelInput;

        /// `cmd`, input 0.
        pub const CMD: ModelInput<Model, u8> = Model::__input_cmd();
    }
}

use sim_periph::model::{Description, ModelDef, ModelOutput, OutputItem};
use sim_periph::{Env, Instance, Instant, StandInHost};
use source::Source;
use source::ports::CMD;
type Model = <Source as sim_periph::model::Description>::Model;

/// The flat output ports: `irq`, `line[0]`, `line[1]`, `wave`, then the stream `tx`.
const PORT_IRQ: usize = 0;
const PORT_LINE1: usize = 2;
const PORT_WAVE: usize = 3;
const PORT_TX: usize = 4;

/// The source's instance, started at 0, with its host.
struct Testbed {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Testbed {
    fn new() -> Self {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut testbed = Self {
            m: sim_periph::instance_of::<Model, StandInHost>(row, Source::default().create()),
            host: StandInHost::default(),
        };
        testbed.m.move_to(std::num::NonZeroU32::MIN, 1);
        testbed.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut testbed.host,
        });
        testbed
    }

    /// The command `cmd` arrives at `ps` and its reaction runs at its sampling, one picosecond later.
    fn command(&mut self, cmd: u8, ps: u64) {
        self.m
            .store_input(CMD, (cmd, Instant::from_ps(ps)), &mut self.host);
        self.run_to(ps + 1);
    }

    /// Runs every entry due up to `ps`.
    fn run_to(&mut self, ps: u64) {
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            self.m.fire_timer(&mut Env {
                now: at,
                host: &mut self.host,
            });
        }
    }

    /// The listed output ports.
    fn changes(&self) -> Vec<usize> {
        self.m.changes().iter().map(|s| s.port()).collect()
    }

    /// The commit phase and the end of the instant.
    fn commit(&mut self) {
        self.m.commit(&mut self.host);
        self.m.end_instant(&mut self.host);
    }

    fn value<V: OutputItem + Copy>(&self, port: ModelOutput<Model, V>) -> Option<V> {
        self.m.output_value(port).copied()
    }
}

#[test]
fn the_table_lists_each_value_output_and_each_stream() {
    let table = <Model as ModelDef>::PORTS;
    let outputs: Vec<(&str, usize)> = table.outputs.iter().map(|o| (o.name, o.count)).collect();
    assert_eq!(outputs, [("irq", 1), ("line", 2), ("wave", 1)]);
    let streams: Vec<&str> = table.streams.iter().map(|s| s.name).collect();
    assert_eq!(streams, ["tx"]);
}

#[test]
fn a_changed_output_is_delivered_at_the_commit_by_its_net_change() {
    let mut testbed = Testbed::new();
    assert_eq!(
        testbed.value(Model::__output_irq()),
        Some(false),
        "the build's evaluation"
    );
    testbed.command(1, 100);
    assert_eq!(testbed.changes(), [PORT_IRQ]);
    assert_eq!(
        testbed.value(Model::__output_irq()),
        Some(false),
        "delivered only at the commit"
    );
    testbed.commit();
    assert_eq!(testbed.value(Model::__output_irq()), Some(true));
    testbed.command(3, 200);
    assert_eq!(
        testbed.changes(),
        [PORT_IRQ],
        "raised and lowered: back to false"
    );
    testbed.command(1, 300);
    assert!(
        testbed.changes().is_empty(),
        "back to the delivered value: no change"
    );
}

#[test]
fn a_port_of_an_output_array_calls_its_pub_fn_with_its_index() {
    let mut testbed = Testbed::new();
    testbed.command(4, 100);
    assert_eq!(testbed.changes(), [PORT_LINE1]);
    testbed.commit();
    assert_eq!(testbed.value(Model::__output_line(1)), Some(1));
    assert_eq!(
        testbed.value(Model::__output_line(0)),
        Some(0),
        "the other line"
    );
}

#[test]
fn a_timeline_output_changes_at_its_next_change_without_a_call() {
    let mut testbed = Testbed::new();
    testbed.command(6, 100);
    assert!(testbed.changes().is_empty(), "the rise lies ahead");
    testbed.commit();
    assert_eq!(testbed.value(Model::__output_wave()), Some(false));
    testbed.run_to(5_000);
    assert_eq!(
        testbed.changes(),
        [PORT_WAVE],
        "the timeline's change at 5 ns"
    );
    testbed.commit();
    assert_eq!(testbed.value(Model::__output_wave()), Some(true));
}

#[test]
fn a_stream_output_lists_its_new_items_and_holds_them_for_its_receivers() {
    let mut testbed = Testbed::new();
    testbed.command(5, 100);
    assert_eq!(testbed.changes(), [PORT_TX]);
    let tx = testbed.m.stream_output(Model::__stream_tx());
    assert_eq!((tx.count(), tx.since(0)), (2, &[7, 8][..]));
}

#[test]
fn a_snapshot_between_a_push_and_its_commit_restores_the_stream() {
    let mut testbed = Testbed::new();
    testbed.command(5, 100);
    let mut other = Testbed::new();
    let saved = &mut *other
        .m
        .decode_state(&testbed.m.save_state())
        .expect("the bytes read back");
    assert!(
        other
            .m
            .restore_state(saved, Instant::from_ps(101), &mut other.host)
    );
    for run in [&mut testbed, &mut other] {
        assert_eq!(run.changes(), [PORT_TX], "the push waits for its commit");
        run.m.commit(&mut run.host);
        let tx = run.m.stream_output(Model::__stream_tx());
        assert_eq!((tx.count(), tx.since(0)), (2, &[7, 8][..]));
    }
}
