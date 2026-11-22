//! A `#[model]` model's connectors (ports.md "Connectors", "The DMA handshake").
//!
//! A `Requester<R>` takes its acknowledges as noted occurrences (until phase 5's handshake rebuild), woken at its
//! clock's next edge, and its request is the value output of its name; a `Handshake<R>` samples its request like
//! a sampled input.
//!
//! The instance tests drive one model's instance directly and hand each wire's value to its port, as in [`super`];
//! the tests of [`wired`] and [`grouped`] build machines, which deliver the wires.
#![expect(
    clippy::expect_used,
    reason = "test helpers outside #[test] fns; a failed expect is a test failure"
)]

/// A requester: a command raises its request, and each acknowledge lowers it and counts.
#[sim_regs_macro::model]
pub mod asker {
    use sim_periph::model::Requester;
    use sim_periph::{Clock, Polled, Sampled, State};

    /// The requester's description.
    pub struct Asker {}

    struct Model {
        pub cmd: Sampled<u8>,
        #[sampled(clock = *self.hclk)]
        pub dma: Requester<bool>,
        pub hclk: Polled<Clock>,
        held: State<bool>,
        acked: State<u8>,
    }

    impl Model {
        /// The request: held until an acknowledge.
        #[must_use]
        pub fn dma(&self) -> bool {
            *self.held
        }

        /// The acknowledges taken.
        #[must_use]
        pub fn acked(&self) -> u8 {
            *self.acked
        }

        #[on(cmd)]
        fn command(&mut self) {
            *self.held = true;
        }

        #[on_noted(dma)]
        fn ack(&mut self) {
            *self.held = false;
            *self.acked += 1;
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use sim_periph::model::{ModelInput, ModelStream};
        use sim_periph::{Ack, Anchored, Clock};

        /// `cmd`, input 0.
        pub const CMD: ModelInput<Model, u8> = Model::__input_cmd();

        /// The acknowledges of `dma`, input 1.
        pub const ACK: ModelStream<Model, Ack> = Model::__input_dma();

        /// `hclk`, input 2.
        pub const HCLK: ModelInput<Model, Anchored<Clock>> = Model::__input_hclk();
    }
}

/// A server: one handshake whose sampled request changes count; it acknowledges each rise.
#[sim_regs_macro::model]
pub mod server {
    use sim_periph::model::Handshake;
    use sim_periph::time::Change;
    use sim_periph::{Ack, State};

    /// The server's description.
    pub struct Server {}

    struct Model {
        #[sampled(edges = 2)]
        pub req: Handshake<bool>,
        seen: State<u8>,
    }

    impl Model {
        /// The rises of the request it sampled.
        #[must_use]
        pub fn seen(&self) -> u8 {
            *self.seen
        }

        #[on(req)]
        fn requested(&mut self, change: &Change<bool>) {
            *self.seen += u8::from(change.to());
            if change.to() {
                self.req.ack(Ack { last: true });
            }
        }
    }

    /// The delivery targets of the ports: the generated entries.
    pub mod ports {
        use super::Model;
        use sim_periph::model::ModelInput;

        /// `req`, input 0.
        pub const REQ: ModelInput<Model, bool> = Model::__input_req();
    }
}

use sim_periph::model::{Description, InputKind, ModelDef, ModelInput, OutputItem};
use sim_periph::time::check::anchor;
use sim_periph::{Ack, Clock, Env, Instance, Instant, StandInHost, Stream};

/// An instance of `M`, started at 0, with its host.
struct Testbed {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
}

impl Testbed {
    fn new<D: Description<Model: Send>>(description: &D) -> Self {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut testbed = Self {
            m: sim_periph::instance_of::<D::Model, StandInHost>(row, description.create()),
            host: StandInHost::default(),
        };
        testbed.m.move_to(std::num::NonZeroU32::MIN, 1);
        testbed.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut testbed.host,
        });
        testbed
    }

    /// The wire of `port` changes to `value` at `ps`.
    fn store<M: ModelDef, V: sim_periph::model::InputValue>(
        &mut self,
        port: ModelInput<M, V>,
        value: V,
        ps: u64,
    ) {
        self.m
            .store_input(port, (value, Instant::from_ps(ps)), &mut self.host);
    }

    /// Runs every entry due up to `ps`, then commits.
    fn run_to(&mut self, ps: u64) {
        while let Some((at, _)) = self.m.next_timer().filter(|(at, _)| at.as_ps() <= ps) {
            self.m.fire_timer(&mut Env {
                now: at,
                host: &mut self.host,
            });
        }
        self.m.commit(&mut self.host);
        self.m.end_instant(&mut self.host);
    }

    fn value<M: ModelDef, V: OutputItem + Copy>(
        &self,
        port: sim_periph::model::ModelOutput<M, V>,
    ) -> Option<V> {
        self.m.output_value(port).copied()
    }
}

#[test]
fn a_requester_lists_its_acknowledges_as_a_noted_input_with_its_wake() {
    type Model = <asker::Asker as sim_periph::model::Description>::Model;
    let kinds: Vec<(&str, bool)> = (<Model as ModelDef>::PORTS.inputs.iter())
        .map(|i| {
            (
                i.name,
                matches!(i.kind, InputKind::Noted { wake: Some(_), .. }),
            )
        })
        .collect();
    assert_eq!(kinds, [("cmd", false), ("dma", true), ("hclk", false)]);
    let outputs: Vec<&str> = (<Model as ModelDef>::PORTS.outputs.iter())
        .map(|o| o.name)
        .collect();
    assert_eq!(
        outputs,
        ["dma", "acked"],
        "the request is the pub fn of its name"
    );
}

#[test]
fn a_requester_takes_each_acknowledge_at_its_next_clock_edge() {
    type Model = <asker::Asker as sim_periph::model::Description>::Model;
    use asker::ports::{ACK, CMD, HCLK};
    let mut testbed = Testbed::new(&asker::Asker::default());
    testbed.store(HCLK, anchor(Clock::root().divide(1_000)), 0);
    testbed.store(CMD, 1, 100);
    testbed.run_to(101);
    assert_eq!(
        testbed.value(Model::__output_dma()),
        Some(true),
        "requested"
    );
    let mut acks = Stream::<Ack>::default();
    acks.push(Ack { last: false });
    let at = Instant::from_ps(1_200);
    let delivered = testbed.m.store_stream(ACK, (&acks, at), &mut testbed.host);
    assert!(delivered.timer, "the first acknowledge asks for the wake");
    testbed.run_to(1_999);
    assert_eq!(
        testbed.value(Model::__output_acked()),
        Some(0),
        "noted, not taken"
    );
    testbed.run_to(2_000);
    assert_eq!(
        testbed.value(Model::__output_acked()),
        Some(1),
        "taken at the edge"
    );
    assert_eq!(testbed.value(Model::__output_dma()), Some(false));
}

#[test]
fn a_handshake_samples_its_request_at_its_kth_edge() {
    type Model = <server::Server as sim_periph::model::Description>::Model;
    use server::ports::REQ;
    let mut testbed = Testbed::new(&server::Server::default());
    testbed.store(REQ, true, 100);
    testbed.run_to(100);
    assert_eq!(
        testbed.value(Model::__output_seen()),
        Some(0),
        "not sampled yet"
    );
    testbed.run_to(102);
    assert_eq!(
        testbed.value(Model::__output_seen()),
        Some(1),
        "the second edge after it"
    );
}

/// A DMA controller by request lines: a request group whose rises it serves with an acknowledge of the line.
#[sim_regs_macro::model]
pub mod dmac {
    use sim_periph::model::noted::{Note, NoteChange};
    use sim_periph::model::{Ack, Handshake};
    use sim_periph::{Clock, Each, Polled, PortIndex, PortNumber, State};

    /// A request line.
    pub type Line = PortNumber<0, 3>;

    /// The controller's description.
    pub struct Dmac {}

    struct Model {
        #[sampled(clock = *self.hclk)]
        pub req: Each<Line, Handshake<bool>>,
        pub hclk: Polled<Clock>,
        served: State<u8>,
    }

    impl Model {
        /// The rises it served, times 10, plus the last line it served.
        pub(crate) fn served(&self) -> u8 {
            *self.served
        }

        #[on_noted(req)]
        fn requested(&mut self, note: Note<bool>) {
            let line = Line::from_index(note.line);
            if let (NoteChange::Level(true), Some(line)) = (note.change, line) {
                self.req.ack(line, Ack { last: true });
                let line = u8::try_from(note.line).unwrap_or(u8::MAX);
                *self.served = (*self.served / 10 + 1) * 10 + line;
            }
        }
    }
}

/// A requester and a server wired through their generated connector handles in a machine.
mod wired {
    use sim_cortex_m::{CortexM, CortexMSpec};
    use sim_machine::{Composite, Machine};
    use sim_periph::{Freq, SimDuration};
    use sim_periph_generic::FixedClock;

    use super::asker::Asker;
    use super::server::Server;
    use crate::delivery::source::Source;

    /// A clocked core, a source of the command, a requester, and a server.
    #[derive(Composite)]
    struct Board {
        cpu: CortexM,
        hclk: FixedClock,
        src: Source,
        asker: Asker,
        server: Server,
    }

    /// The machine of the board, the requester's `dma` wired to the server's `req`.
    fn machine() -> Machine {
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let hclk = FixedClock::builder()
            .freq(Freq::hz(1_000_000).expect("a rate"))
            .build();
        hclk.clock().to(cpu.processor_clock());
        let board = Board {
            cpu,
            hclk,
            src: Source::default(),
            asker: Asker::default(),
            server: Server::default(),
        };
        board.hclk.clock().to(board.asker.hclk());
        board.src.wave().to(board.asker.cmd());
        board.asker.dma().to(board.server.req());
        Machine::build(&board).expect("the board builds")
    }

    #[test]
    fn one_to_wires_the_request_to_the_handshake_and_its_acknowledges_back() {
        let mut m = machine();
        let seen = |m: &Machine| {
            let asker = m.model(m.find::<Asker>("asker").expect("the requester"));
            let server = m.model(m.find::<Server>("server").expect("the server"));
            (asker.dma(), server.seen(), asker.acked())
        };
        assert_eq!(seen(&m), (false, 0, 0), "nothing requested at the build");
        m.run_for(SimDuration::from_ps(3_000_000)).expect("the run");
        assert_eq!(
            seen(&m),
            (false, 1, 1),
            "the command raised the request, the server took it and acknowledged, the acknowledge lowered it"
        );
        let snapshot = m.snapshot().expect("a snapshot");
        let mut fresh = machine();
        assert_eq!(seen(&fresh), (false, 0, 0), "a fresh machine");
        fresh.restore(&snapshot).expect("the restore");
        assert_eq!(
            seen(&fresh),
            (false, 1, 1),
            "the handshake's state restored"
        );
    }
}

/// A requester wired to one line of a request group through the group's generated connector handle.
mod grouped {
    use sim_cortex_m::{CortexM, CortexMSpec};
    use sim_machine::{Composite, Machine};
    use sim_periph::{Freq, SimDuration};
    use sim_periph_generic::FixedClock;

    use super::asker::Asker;
    use super::dmac::Dmac;
    use crate::delivery::source::Source;

    /// A clocked core, a source of the command, a requester, and a DMA controller.
    #[derive(Composite)]
    struct Board {
        cpu: CortexM,
        hclk: FixedClock,
        src: Source,
        asker: Asker,
        dmac: Dmac,
    }

    #[test]
    fn a_group_connector_handle_wires_a_requester_to_its_line_both_ways() {
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let hclk = FixedClock::builder()
            .freq(Freq::hz(1_000_000).expect("a rate"))
            .build();
        hclk.clock().to(cpu.processor_clock());
        let board = Board {
            cpu,
            hclk,
            src: Source::default(),
            asker: Asker::default(),
            dmac: Dmac::default(),
        };
        board.hclk.clock().to(board.asker.hclk());
        board.hclk.clock().to(board.dmac.hclk());
        board.src.wave().to(board.asker.cmd());
        board.asker.dma().to(board.dmac.req(2));
        let mut m = Machine::build(&board).expect("the board builds");
        m.run_for(SimDuration::from_ps(5_000_000)).expect("the run");
        let asker = m.model(m.find::<Asker>("asker").expect("the requester"));
        let dmac = m.model(m.find::<Dmac>("dmac").expect("the controller"));
        assert_eq!(
            (asker.dma(), asker.acked(), dmac.served()),
            (false, 1, 12),
            "line 2 took the request, its acknowledge lowered it"
        );
    }
}
