//! `#[model]` pins in pin nets and on host pins (pin.md "Definition", machine-description.md "Pin nets").
//!
//! `pin.to(&net)` puts a pin into an explicit net, `pin.to(&host)` joins it with a host pin, and a pin joined to a
//! pin and to a net is one member of one net.

/// A pad: a polled pin `io` and a polled pin pair `lines`, all released, and a sampled pin `sense` that counts its
/// edges.
#[sim_regs_macro::model]
pub mod pad {
    use sim_iface::Drive;
    use sim_periph::{Each, Level, Pin, Polled, PortNumber, Sampled, State};

    /// A line of the pad.
    pub type Line = PortNumber<0, 1>;

    /// The pad's description.
    pub struct Pad {}

    struct Model {
        pub io: Pin<Polled<Level>>,
        pub sense: Pin<Sampled<Level>>,
        pub lines: Each<Line, Pin<Polled<Level>>>,
        edges: State<u8>,
    }

    impl Model {
        /// Released.
        #[must_use]
        pub fn io(&self) -> Drive {
            Drive::Released
        }

        /// Released.
        #[must_use]
        pub fn sense(&self) -> Drive {
            Drive::Released
        }

        /// Released.
        #[must_use]
        pub fn lines(&self, _: Line) -> Drive {
            Drive::Released
        }

        /// What the pad sees: `io` as polled, `sense` as sampled, and the edges of `sense`.
        pub(crate) fn seen(&self) -> (Level, Level, u8) {
            (*self.io, *self.sense, *self.edges)
        }

        #[on(sense)]
        fn edge(&mut self) {
            *self.edges += 1;
        }
    }
}

/// A part whose pin `out` drives a strong low.
#[sim_regs_macro::model]
pub mod low {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled};

    /// The part's description.
    pub struct Low {}

    struct Model {
        pub out: Pin<Polled<Level>>,
    }

    impl Model {
        /// A strong low.
        #[must_use]
        pub fn out(&self) -> Drive {
            Drive::Strong(Level::Low)
        }
    }
}

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_iface::{DigitalLevel, Drive, Resolved};
use sim_machine::{
    BuildError, Composite, Harness, HostPin, Machine, PinError, PinNet, PinRecorder,
};
use sim_periph::model::Description;
use sim_periph::{Freq, Instant, Level, SimDuration};
use sim_periph_generic::FixedClock;

use low::Low;
use pad::Pad;

/// A clocked core, two pads, a strong low, and a host pin `host`.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    a: Pad,
    b: Pad,
    low: Low,
    host: HostPin<Drive>,
}

impl Board {
    fn new() -> Self {
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let hclk = FixedClock::builder()
            .freq(Freq::hz(1_000_000).unwrap())
            .build();
        hclk.clock().to(cpu.processor_clock());
        Self {
            cpu,
            hclk,
            a: Pad::default(),
            b: Pad::default(),
            low: Low::default(),
            host: HostPin::new(),
        }
    }
}

/// A clean level of a wire.
const fn clean(level: Level) -> Resolved {
    Resolved::new(DigitalLevel::Clean(level))
}

/// What pad `name` sees: `io`, `sense`, and the edges of `sense`.
fn seen(m: &Machine, name: &str) -> (Level, Level, u8) {
    m.model(m.find::<Pad>(name).unwrap()).seen()
}

/// The net `pull` with a weak pull-up.
fn pull_up() -> PinNet<Drive> {
    let net = PinNet::new("pull");
    net.pull(Drive::Weak(Level::High));
    net
}

/// `m` run for `ps` picoseconds.
fn run(mut m: Machine, ps: u64) -> Machine {
    m.run_for(SimDuration::from_ps(ps)).unwrap();
    m
}

fn at(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

#[test]
fn a_pulled_net_gives_an_undriven_model_pin_its_pull() {
    let board = Board::new();
    let net = pull_up();
    board.a.io().to(&net);
    let m = run(Machine::build(&board).unwrap(), 10);
    assert_eq!(seen(&m, "a").0, Level::High, "the pull-up");
    assert_eq!(m.pin_level::<Drive>("pull"), Ok(clean(Level::High)));
}

#[test]
fn a_net_only_model_pins_join_builds_with_its_pull() {
    let board = Board::new();
    let net = pull_up();
    board.a.sense().to(&net);
    board.b.sense().to(&net);
    let m = run(Machine::build(&board).unwrap(), 10);
    assert_eq!(
        seen(&m, "a").1,
        Level::High,
        "a's sampled pin took the pull"
    );
    assert_eq!(seen(&m, "b").1, Level::High, "and b's");
    assert_eq!(seen(&m, "b").2, 0, "the pull is the first level: no edge");
    assert_eq!(m.pin_level::<Drive>("pull"), Ok(clean(Level::High)));
}

#[test]
fn a_host_pins_set_at_reaches_a_polled_model_pin() {
    let board = Board::new();
    board.a.io().to(&board.host);
    let mut m = Machine::build(&board).unwrap();
    assert_eq!(
        seen(&m, "a").0,
        Level::Low,
        "nobody drives: a floating wire reads low"
    );
    m.pin_set_at("host", at(1_000), Drive::Strong(Level::High))
        .unwrap();
    let m = run(m, 2_000);
    assert_eq!(seen(&m, "a").0, Level::High, "the host's high");
    assert_eq!(m.pin_level::<Drive>("host"), Ok(clean(Level::High)));
}

#[test]
fn a_snapshot_keeps_a_host_s_drive_on_a_model_pin() {
    let board = Board::new();
    board.a.io().to(&board.host);
    let mut m = Machine::build(&board).unwrap();
    m.pin_set_at("host", at(1_000), Drive::Strong(Level::High))
        .unwrap();
    let mut m = run(m, 2_000);
    let snapshot = m.snapshot().unwrap();
    m.pin_set_at("host", at(3_000), Drive::Strong(Level::Low))
        .unwrap();
    let mut m = run(m, 2_000);
    assert_eq!(seen(&m, "a").0, Level::Low, "the host's low");
    m.restore(&snapshot).unwrap();
    assert_eq!(seen(&m, "a").0, Level::High, "the host's high again");
    assert_eq!(m.pin_level::<Drive>("host"), Ok(clean(Level::High)));
    let m = run(m, 2_000);
    assert_eq!(seen(&m, "a").0, Level::High, "and no low pending");
}

#[test]
fn a_pin_joined_to_a_pin_and_to_a_net_forms_one_net() {
    let board = Board::new();
    let net = pull_up();
    board.low.out().to(board.a.io());
    board.a.io().to(&net);
    board.b.io().to(&net);
    let m = run(Machine::build(&board).unwrap(), 10);
    assert_eq!(
        m.pin_level::<Drive>("pull"),
        Ok(clean(Level::Low)),
        "the strong low wins over the pull"
    );
    assert_eq!(seen(&m, "a").0, Level::Low);
    assert_eq!(seen(&m, "b").0, Level::Low, "b is in the same net");
}

#[test]
fn a_pin_joined_to_a_pin_and_to_a_host_pin_forms_one_net() {
    let board = Board::new();
    board.a.io().to(board.b.io());
    board.a.io().to(&board.host);
    let mut m = Machine::build(&board).unwrap();
    m.pin_set_at("host", at(1_000), Drive::Strong(Level::High))
        .unwrap();
    let m = run(m, 2_000);
    assert_eq!(seen(&m, "a").0, Level::High);
    assert_eq!(seen(&m, "b").0, Level::High, "b reads the host's drive");
}

#[test]
fn a_pin_joined_only_to_a_net_is_not_listed_unconnected() {
    let board = Board::new();
    let net = pull_up();
    board.a.io().to(&net);
    board.a.lines(1).to(&net);
    let m = Machine::build(&board).unwrap();
    let open = m.unconnected();
    assert!(!open.contains(&("a".to_owned(), "io")), "{open:?}");
    assert!(
        !open.contains(&("a".to_owned(), "lines")),
        "a group with one joined pin: {open:?}"
    );
    assert!(open.contains(&("a".to_owned(), "sense")), "{open:?}");
    assert!(open.contains(&("b".to_owned(), "io")), "{open:?}");
}

#[test]
fn a_model_pin_joined_to_a_host_pin_outside_the_description_is_a_build_error() {
    let board = Board::new();
    let outside = HostPin::<Drive>::new();
    board.a.io().to(&outside);
    let err = Machine::build(&board).err();
    assert!(
        matches!(&err, Some(BuildError::Unreachable { from, part })
            if from == "a" && part.contains("HostPin")),
        "{err:?}"
    );
}

#[test]
fn a_joined_pin_number_outside_its_array_is_a_build_error() {
    let board = Board::new();
    board.a.lines(5).to(&pull_up());
    let err = Machine::build(&board).err();
    assert_eq!(
        err,
        Some(BuildError::PortOutOfRange {
            part: "a".to_owned(),
            port: "lines",
            index: 5
        })
    );
}

#[test]
fn a_pin_joined_to_a_net_has_no_party_of_the_test_core() {
    let pad = Pad::default();
    let io = pad.io();
    io.clone().to(&pull_up());
    let mut h = Harness::default()
        .join(pad)
        .build()
        .expect("the harness builds");
    h.advance(SimDuration::from_ps(10));
    let level = h.inspect(|m: &<Pad as Description>::Model| m.seen().0);
    assert_eq!(level, Level::High, "the net's pull");
    let drive = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        h.drive(&io, Drive::Released);
    }));
    assert!(drive.is_err(), "a joined pin has no party of the test core");
}

#[test]
fn a_tap_by_a_model_pin_s_path_sees_each_change_of_the_wire_s_resolution() {
    let board = Board::new();
    board.a.io().to(&board.host);
    let mut m = Machine::build(&board).unwrap();
    let tap = m.add_pin_tap("a.io", PinRecorder::<Drive>::new()).unwrap();
    m.pin_set_at("host", at(1_000), Drive::Strong(Level::High))
        .unwrap();
    m.pin_set_at("host", at(3_000), Drive::Released).unwrap();
    let m = run(m, 4_000);
    let recorder: &PinRecorder<Drive> = m.pin_tap(tap).unwrap();
    let released = Resolved::new(DigitalLevel::Floating { last: Level::High });
    assert_eq!(
        recorder.edges(),
        [(at(1_000), clean(Level::High)), (at(3_000), released)],
        "a release keeps the level, but changes the resolution"
    );
    assert_eq!(m.pin_level::<Drive>("a.io"), Ok(released));
}

#[test]
fn a_model_pin_s_path_is_its_part_s_path_its_field_and_its_index_in_a_group() {
    #[derive(Composite)]
    struct Outer {
        soc: Board,
    }
    let outer = Outer { soc: Board::new() };
    let net = pull_up();
    outer.soc.a.lines(1).to(&net);
    outer.soc.low.out().to(outer.soc.b.io());
    let m = run(Machine::build(&outer).unwrap(), 10);
    assert_eq!(
        m.pin_level::<Drive>("soc.a.lines[1]"),
        Ok(clean(Level::High))
    );
    for pin in ["soc.b.io", "soc.low.out"] {
        assert_eq!(m.pin_level::<Drive>(pin), Ok(clean(Level::Low)), "{pin}");
    }
    let unknown = PinError::Unknown("soc.a.lines".into());
    assert_eq!(m.pin_level::<Drive>("soc.a.lines"), Err(unknown));
}
