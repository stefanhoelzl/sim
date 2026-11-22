//! A pin pair in a harness (testing.md "Ports of the test core").
//!
//! The test core is a party on the wire of each unconnected pin pair a handle was taken of: `drive` sets its drive,
//! and `output` reads the wire's resolution.

use sim_iface::{DigitalLevel, Drive, Level, Resolved};
use sim_machine::Harness;
use sim_periph::access::Request;
use sim_periph::model::Reply;
use sim_periph::{Instant, SimDuration, Step};

use pad::Pad;

/// The registers of `Pad`: `OUT` (what `io` drives: 0 released, 1 strong low, 2 strong high), `LVL` (the level of
/// `io` as polled), `EDGES` (the edges `sense` reacted to).
macro_rules! pad_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            OUT @ 0x0 reset 0x0 { V @ 0:8 rw; }
            LVL @ 0x4 reset 0x0 { V @ 0:8 ro; }
            EDGES @ 0x8 reset 0x0 { N @ 0:8 ro; }
        } }
    };
}

/// A pad: a polled pin `io` that drives what `OUT` says, and a sampled pin `sense` that only listens.
#[sim_regs_macro::model(regs = pad_regs)]
pub mod pad {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Polled, Sampled, State};

    /// The pad's description.
    pub struct Pad {}

    struct Model {
        pub io: Pin<Polled<Level>>,
        pub sense: Pin<Sampled<Level>>,
        edges: State<u8>,
    }

    impl Model {
        /// Released, strong low, or strong high, as `OUT` says.
        #[must_use]
        pub fn io(&self) -> Drive {
            match *self.out.v {
                1 => Drive::Strong(Level::Low),
                2 => Drive::Strong(Level::High),
                _ => Drive::Released,
            }
        }

        /// Released.
        #[must_use]
        pub fn sense(&self) -> Drive {
            Drive::Released
        }

        #[read(LVL.V)]
        fn lvl(&self) -> u8 {
            u8::from(self.io.is_high())
        }

        #[read(EDGES.N)]
        fn edges(&self) -> u8 {
            *self.edges
        }

        #[on(sense)]
        fn edge(&mut self) {
            *self.edges += 1;
        }
    }
}

const OUT: u32 = 0x0;
const LVL: u32 = 0x4;
const EDGES: u32 = 0x8;

/// A clean level of a wire.
const fn clean(level: Level) -> Resolved {
    Resolved::new(DigitalLevel::Clean(level))
}

#[test]
fn a_driven_pin_reaches_the_model_s_polled_input() {
    let pad = Pad::default();
    let io = pad.io();
    let mut h = Harness::of(pad).expect("the harness builds");
    assert_eq!(
        h.access(Request::read(LVL)),
        Reply::ok(0),
        "a floating wire reads low"
    );
    h.drive(&io, Drive::Strong(Level::High));
    assert_eq!(
        h.access(Request::read(LVL)),
        Reply::ok(1),
        "the test core's high"
    );
    assert_eq!(h.output(&io), clean(Level::High));
    h.drive(&io, Drive::Weak(Level::Low));
    assert_eq!(
        h.access(Request::read(LVL)),
        Reply::ok(0),
        "a new drive replaces the one before"
    );
}

#[test]
fn the_test_core_and_the_model_driving_against_each_other_contend() {
    let pad = Pad::default();
    let io = pad.io();
    let mut h = Harness::of(pad).expect("the harness builds");
    h.access(Request::write(OUT, 1));
    h.drive(&io, Drive::Strong(Level::High));
    assert_eq!(
        h.output(&io).digital,
        DigitalLevel::Contention { last: Level::Low },
        "strong low against strong high"
    );
}

#[test]
fn output_reads_the_model_s_own_drive_on_the_wire() {
    let pad = Pad::default();
    let io = pad.io();
    let mut h = Harness::of(pad).expect("the harness builds");
    assert_eq!(
        h.output(&io).digital,
        DigitalLevel::Floating { last: Level::Low },
        "nobody drives"
    );
    h.access(Request::write(OUT, 2));
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.output(&io), clean(Level::High), "the model's strong high");
    assert_eq!(
        h.access(Request::read(LVL)),
        Reply::ok(1),
        "which it reads back"
    );
}

#[test]
fn a_driven_timeline_reaches_a_sampled_pin_at_its_changes() {
    let pad = Pad::default();
    let sense = pad.sense();
    let mut h = Harness::of(pad).expect("the harness builds");
    let wave =
        Step::now(Drive::Strong(Level::High)).then_at(Instant::from_ps(5_000), Drive::Released);
    h.drive(
        &sense,
        wave.then_at(Instant::from_ps(8_000), Drive::Strong(Level::Low)),
    );
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.access(Request::read(EDGES)), Reply::ok(1), "the rise now");
    h.advance_to(Instant::from_ps(6_000));
    assert_eq!(
        h.output(&sense).digital,
        DigitalLevel::Floating { last: Level::High },
        "released at 5 ns: no edge"
    );
    assert_eq!(h.access(Request::read(EDGES)), Reply::ok(1));
    h.advance_to(Instant::from_ps(9_000));
    assert_eq!(h.output(&sense), clean(Level::Low));
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(2),
        "the fall at 8 ns"
    );
}

#[test]
fn a_cloned_pin_handle_drives_and_reads_the_same_wire() {
    let pad = Pad::default();
    let io = pad.io();
    let copy = io.clone();
    let mut h = Harness::of(pad).expect("the harness builds");
    h.drive(copy, Drive::Strong(Level::High));
    assert_eq!(h.output(&io), clean(Level::High));
    h.same_instant(|s| s.drive(&io, Drive::Strong(Level::Low)));
    assert_eq!(
        h.output(io.clone()),
        clean(Level::Low),
        "the drive of the clone replaced"
    );
}

#[test]
fn a_second_handle_of_a_pin_names_the_same_party() {
    let pad = Pad::default();
    let (io, again) = (pad.io(), pad.io());
    let open: Vec<(usize, usize)> = io.part().open_pins().into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        open,
        [(0, 0)],
        "the first handle gave the pin's ends, the second none"
    );
    let mut h = Harness::of(pad).expect("the harness builds");
    h.drive(&again, Drive::Strong(Level::High));
    assert_eq!(h.output(&io), clean(Level::High));
    assert_eq!(h.access(Request::read(LVL)), Reply::ok(1));
}

#[test]
#[should_panic(expected = "an unconnected pin of a part of the harness")]
fn a_pin_a_wire_joins_has_no_party_and_its_wire_carries_the_other_s_drive() {
    let (a, b) = (Pad::default(), Pad::default());
    let joined = a.io();
    joined.clone().to(b.io());
    let mut h = Harness::default()
        .at(0, a)
        .at(0x100, b)
        .build()
        .expect("the harness builds");
    h.access(Request::write(OUT, 2));
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.access(Request::read(0x100 + LVL)),
        Reply::ok(1),
        "b reads a's strong high"
    );
    // A joined pin has no party of the test core: the drive panics.
    h.drive(&joined, Drive::Released);
}
