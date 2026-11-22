//! A pin pair's resolution (`Pin::resolved`).
//!
//! The wire hands a pin pair's input half its whole `Resolved`, which the half keeps in a cell the framework writes at
//! the commit of each change of the resolution, for a sampled pin as for a polled one; the level's reaction sees only
//! a change of the level.

use sim_periph::access::Request;
use std::cell::Cell;

use sim_machine::Harness;
use sim_periph::model::Reply;
use sim_periph::{Drive, Instant, Level, SimDuration, Step};

use probe::Probe;

thread_local! {
    /// The calls of `RES`'s view and of `LVL`'s.
    static CALLS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
}

/// The calls of `RES`'s view and of `LVL`'s so far.
fn calls() -> (u32, u32) {
    CALLS.with(Cell::get)
}

/// The registers of `Probe`: `OUT` (what `io` drives: 0 released, 1 strong low, 2 strong high, 3 weak high), `RES`
/// (the code of `io`'s resolution), `LVL` (the level of `io`), `SRES` (the code of `sense`'s resolution), `EDGES`
/// (the changes of `sense` its reaction saw).
macro_rules! probe_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            OUT @ 0x0 reset 0x0 { V @ 0:8 rw; }
            RES @ 0x4 reset 0x0 { V @ 0:8 ro; }
            LVL @ 0x8 reset 0x0 { V @ 0:8 ro; }
            SRES @ 0xC reset 0x0 { V @ 0:8 ro; }
            EDGES @ 0x10 reset 0x0 { N @ 0:8 ro; }
        } }
    };
}

/// A probe: a polled pin `io` that drives what `OUT` says, and a sampled pin `sense` that only listens.
#[sim_regs_macro::model(regs = probe_regs)]
pub mod probe {
    use sim_periph::{Drive, Level, Pin, Polled, Sampled, State};

    use super::CALLS;
    use crate::lone_pin::{code, drive};

    /// The probe's description.
    pub struct Probe {}

    struct Model {
        pub io: Pin<Polled<Level>>,
        pub sense: Pin<Sampled<Level>>,
        edges: State<u8>,
    }

    impl Model {
        /// Released, strong low, strong high, or weak high, as `OUT` says.
        #[must_use]
        pub fn io(&self) -> Drive {
            drive(*self.out.v)
        }

        /// Released.
        #[must_use]
        pub fn sense(&self) -> Drive {
            Drive::Released
        }

        #[read(RES.V)]
        fn res(&self) -> u8 {
            CALLS.with(|c| c.set((c.get().0 + 1, c.get().1)));
            code(self.io.resolved())
        }

        #[read(LVL.V)]
        fn lvl(&self) -> u8 {
            CALLS.with(|c| c.set((c.get().0, c.get().1 + 1)));
            u8::from(self.io.is_high())
        }

        #[read(SRES.V)]
        fn sres(&self) -> u8 {
            code(self.sense.resolved())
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
const RES: u32 = 0x4;
const LVL: u32 = 0x8;
const SRES: u32 = 0xC;
const EDGES: u32 = 0x10;

const HIGH: u32 = 0x10;
const CLEAN: u32 = 0;
const CONTENTION: u32 = 1;
const UNDEFINED: u32 = 2;
const FLOATING: u32 = 3;

#[test]
fn a_pin_reads_its_wire_floating_contended_undefined_and_clean() {
    let probe = Probe::default();
    let io = probe.io();
    let mut h = Harness::of(probe).expect("the harness builds");
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(FLOATING),
        "nobody drives yet"
    );
    h.drive(&io, Drive::Strong(Level::High));
    assert_eq!(h.access(Request::read(RES)), Reply::ok(CLEAN | HIGH));
    h.access(Request::write(OUT, 1));
    h.advance(SimDuration::from_ps(1));
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CONTENTION | HIGH),
        "the model's strong low against the test core's strong high, the last clean level high"
    );
    h.access(Request::write(OUT, 3));
    h.drive(&io, Drive::Weak(Level::Low));
    h.advance(SimDuration::from_ps(1));
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(UNDEFINED | HIGH),
        "two pulls"
    );
    h.access(Request::write(OUT, 0));
    h.advance(SimDuration::from_ps(1));
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN),
        "the test core's pull alone"
    );
}

#[test]
fn a_sampled_pin_whose_wire_floats_at_its_level_runs_no_reaction_and_reads_the_new_resolution() {
    let probe = Probe::default();
    let sense = probe.sense();
    let mut h = Harness::of(probe).expect("the harness builds");
    let wave =
        Step::now(Drive::Strong(Level::High)).then_at(Instant::from_ps(5_000), Drive::Released);
    h.drive(&sense, wave);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(h.access(Request::read(EDGES)), Reply::ok(1), "the rise");
    h.advance_to(Instant::from_ps(4_999));
    assert_eq!(h.access(Request::read(SRES)), Reply::ok(CLEAN | HIGH));
    h.advance_to(Instant::from_ps(5_000));
    assert_eq!(
        h.access(Request::read(SRES)),
        Reply::ok(FLOATING | HIGH),
        "from the commit's instant on"
    );
    h.advance(SimDuration::from_ps(1_000));
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(1),
        "the level stayed high: no reaction"
    );
}

#[test]
fn a_view_that_read_the_resolution_goes_red_at_its_change_and_one_of_the_level_doesn_t() {
    let probe = Probe::default();
    let io = probe.io();
    let mut h = Harness::of(probe).expect("the harness builds");
    h.drive(&io, Drive::Strong(Level::High));
    h.access(Request::read(RES));
    h.access(Request::read(LVL));
    let before = calls();
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN | HIGH),
        "served"
    );
    assert_eq!(calls(), before);
    h.drive(&io, Drive::Released);
    assert_eq!(h.access(Request::read(RES)), Reply::ok(FLOATING | HIGH));
    assert_eq!(h.access(Request::read(LVL)), Reply::ok(1), "still high");
    assert_eq!(
        (calls().0 - before.0, calls().1 - before.1),
        (1, 0),
        "the view of the resolution runs again, the view of the level stays served"
    );
}

#[test]
fn a_snapshot_keeps_a_pin_s_resolution() {
    let probe = Probe::default();
    let io = probe.io();
    let mut h = Harness::of(probe).expect("the harness builds");
    h.drive(&io, Drive::Strong(Level::High));
    h.access(Request::write(OUT, 1));
    h.advance(SimDuration::from_ps(1));
    let snapshot = h.snapshot().expect("a snapshot");
    h.access(Request::write(OUT, 2));
    h.advance(SimDuration::from_ps(1));
    assert_eq!(h.access(Request::read(RES)), Reply::ok(CLEAN | HIGH));
    h.restore(&snapshot).expect("the restore");
    assert_eq!(h.access(Request::read(RES)), Reply::ok(CONTENTION | HIGH));
}
