//! A DMA's request group `Each<I, Handshake<R>>` in a `#[model]` model (hidden, until the rebuild of the DMA
//! handshake): the request lines are a noted input that its `#[on_noted]` reaction takes, and the acknowledges are a
//! group of stream outputs, one port per line, after the streams declared before it. The DMA acknowledges a line
//! itself; the commit hands that line's stream only, and the end of the instant releases it. The tests drive the
//! model's instance ([`sim_periph::instance_of`]) and hand each wire's value to its port by hand.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

/// A DMA with a log stream `tx` and four request lines: a rising request is acknowledged on its line at once, and
/// logged on `tx`.
#[sim_regs_macro::model]
pub mod dma {
    use sim_periph::model::noted::{Note, NoteChange};
    use sim_periph::model::{Ack, Handshake, PortIndex};
    use sim_periph::{Clock, Each, Polled, PortNumber, Stream};

    /// A request line of the DMA.
    pub type Line = PortNumber<0, 3>;

    /// The DMA's description.
    pub struct Dma {}

    struct Model {
        pub tx: Stream<u8>,
        #[sampled(clock = *self.hclk)]
        pub req: Each<Line, Handshake<bool>>,
        pub hclk: Polled<Clock>,
    }

    impl Model {
        #[on_noted(req)]
        fn requested(&mut self, note: Note<bool>) {
            let line = Line::from_index(note.line);
            if let (NoteChange::Level(true), Some(line)) = (note.change, line) {
                self.req.ack(line, Ack { last: true });
                self.tx.push(u8::try_from(note.line).unwrap_or(u8::MAX));
            }
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use sim_periph::model::{Ack, ModelInput, ModelStreamOutput};

        /// Line `line` of `req`, input 0.
        #[must_use]
        pub const fn req(line: usize) -> ModelInput<Model, bool> {
            Model::__input_req(line)
        }

        /// The acknowledges of line `line`, port `line` of stream output 1.
        #[must_use]
        pub const fn acks(line: usize) -> ModelStreamOutput<Model, Ack> {
            Model::__stream_req(line)
        }

        /// `tx`, stream output 0.
        pub const TX: ModelStreamOutput<Model, u8> = Model::__stream_tx();
    }
}

use dma::Dma;
use dma::ports::{TX, acks, req};
type Model = <Dma as sim_periph::model::Description>::Model;
use sim_periph::model::{Description, ModelDef};
use sim_periph::{Env, Fire, Instance, Instant, StandInHost};

/// The DMA's instance, started at 0, with its host.
struct Rig {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Rig {
    fn new() -> Self {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut rig = Self {
            m: sim_periph::instance_of::<Model, StandInHost>(row, Dma::default().create()),
            host: StandInHost::default(),
        };
        rig.m.move_to(std::num::NonZeroU32::MIN, 1);
        rig.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut rig.host,
        });
        rig
    }

    /// The model's next entry at `ps`.
    fn entry(&mut self, ps: u64) -> Fire {
        self.m.fire_timer(&mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        })
    }

    /// The ports listed as changed.
    fn changes(&self) -> Vec<usize> {
        self.m.changes().iter().map(|s| s.port()).collect()
    }

    /// The count of the acknowledges of each line.
    fn acks(&self) -> Vec<u64> {
        (0..4)
            .map(|line| self.m.stream_output(acks(line)).count())
            .collect()
    }
}

#[test]
fn the_acknowledges_are_a_group_of_streams_one_port_per_line_after_the_streams_before_it() {
    let streams = <Model as ModelDef>::PORTS.streams;
    let ports: Vec<(&str, usize)> = streams.iter().map(|s| (s.name, s.ports)).collect();
    assert_eq!(ports, [("tx", 1), ("req", 4)]);
    let entry = acks(2);
    assert_eq!((entry.stream, entry.index), (1, 2));
    assert_eq!((TX.stream, TX.index), (0, 0));
}

#[test]
fn an_acknowledge_on_one_line_is_handed_and_released_on_that_port_only() {
    let mut rig = Rig::new();
    rig.m
        .store_input(req(2), (true, Instant::from_ps(10)), &mut rig.host);
    assert_eq!(rig.entry(20), Fire::Framework, "the noted reaction ran");
    assert_eq!(rig.acks(), [0, 0, 1, 0], "line 2 acknowledged");
    assert_eq!(
        rig.changes(),
        [0, 3],
        "`tx` at port 0 and line 2's acknowledges at port 1 + 2"
    );
    rig.m.commit(&mut rig.host);
    assert!(rig.changes().is_empty(), "the commit handed both");
    assert!(rig.m.has_end_work(), "both wait for their release");
    rig.m.end_instant(&mut rig.host);
    assert!(!rig.m.has_end_work(), "released");
    assert_eq!(rig.acks(), [0, 0, 1, 0], "the count stays");
    rig.m
        .store_input(req(1), (true, Instant::from_ps(30)), &mut rig.host);
    rig.entry(40);
    assert_eq!(rig.changes(), [0, 2], "line 1's port, 1 + 1");
}
