//! A lone pin (machine-description.md "Pin nets"): a `#[model]` pin element in no net resolves its own drive,
//! its pull or its output, as a one-party net does, in the machine's commit phase.
//!
//! A lone pin here is a pin element the test takes no handle of (a handled one is the test core's party), read
//! through its model's registers or `Machine::model`.

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::{Composite, Harness, Machine, PinNet};
use sim_periph::access::Request;
use sim_periph::model::{Description, Reply};
use sim_periph::{DigitalLevel, Drive, Freq, Instant, Level, PortIndex, Resolved, SimDuration};
use sim_periph_generic::FixedClock;

use pinned::Pinned;
use row::{Line, Row};
use toggler::Toggler;

/// The registers of `Pinned`: `OUT` (what `io` drives: 0 released, 1 strong low, 2 strong high, 3 weak high, 4 weak
/// low), `RES` (the code of `io`'s resolution), `LVL` (the level of `io`), `SOUT` (what `sense` drives, the same
/// codes, a pull-up after reset), `SRES` (the code of `sense`'s resolution), `EDGES` (the changes of `sense` its
/// reaction saw), `RST` (a write of 1 resets the model).
macro_rules! pinned_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            OUT @ 0x0 reset 0x0 { V @ 0:8 rw; }
            RES @ 0x4 reset 0x0 { V @ 0:8 ro; }
            LVL @ 0x8 reset 0x0 { V @ 0:8 ro; }
            SOUT @ 0xC reset 0x3 { V @ 0:8 rw; }
            SRES @ 0x10 reset 0x0 { V @ 0:8 ro; }
            EDGES @ 0x14 reset 0x0 { N @ 0:8 ro; }
            RST @ 0x18 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// The code of a resolution: 0 clean, 1 contention, 2 undefined, 3 floating, plus 0x10 where the level read is high.
pub(crate) fn code(resolved: Resolved) -> u8 {
    let kind = match resolved.digital {
        DigitalLevel::Clean(_) => 0,
        DigitalLevel::Contention { .. } => 1,
        DigitalLevel::Undefined { .. } => 2,
        DigitalLevel::Floating { .. } => 3,
    };
    kind | if resolved.digital.is_high() { 0x10 } else { 0 }
}

/// The drive of code `code` (`OUT`'s and `SOUT`'s).
pub(crate) fn drive(code: u8) -> Drive {
    match code {
        1 => Drive::Strong(Level::Low),
        2 => Drive::Strong(Level::High),
        3 => Drive::Weak(Level::High),
        4 => Drive::Weak(Level::Low),
        _ => Drive::Released,
    }
}

/// A part with a polled pin `io` that drives what `OUT` says and a sampled pin `sense` that drives what `SOUT`
/// says.
#[sim_regs_macro::model(regs = pinned_regs)]
pub mod pinned {
    use sim_periph::{Drive, FieldWrite, Level, Pin, Polled, Sampled, State};

    use super::{code, drive};

    /// The part's description.
    pub struct Pinned {}

    struct Model {
        pub io: Pin<Polled<Level>>,
        pub sense: Pin<Sampled<Level>>,
        edges: State<u8>,
    }

    impl Model {
        /// What `OUT` says.
        #[must_use]
        pub fn io(&self) -> Drive {
            drive(*self.out.v)
        }

        /// What `SOUT` says.
        #[must_use]
        pub fn sense(&self) -> Drive {
            drive(*self.sout.v)
        }

        #[read(RES.V)]
        fn res(&self) -> u8 {
            code(self.io.resolved())
        }

        #[read(LVL.V)]
        fn lvl(&self) -> u8 {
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

        #[write(RST.V)]
        fn rst(&mut self, req: FieldWrite<PinnedRst, u8>) {
            if req.written() == 1 {
                self.reset();
            }
        }

        #[on(sense)]
        fn edge(&mut self) {
            *self.edges = self.edges.wrapping_add(1);
        }
    }
}

/// A part with a pin array alone, pulled up.
#[sim_regs_macro::model]
pub mod row {
    use sim_periph::{Drive, Each, Level, Pin, Polled, PortNumber};

    /// A pin of the row.
    pub type Line = PortNumber<0, 2>;

    /// The part's description.
    pub struct Row {}

    struct Model {
        pub pads: Each<Line, Pin<Polled<Level>>>,
    }

    impl Model {
        /// A pull-up.
        #[must_use]
        pub fn pads(&self, _: Line) -> Drive {
            Drive::Weak(Level::High)
        }
    }
}

/// A part with one sampled pin whose drive is a pull-up until 1 ns, a strong low until 2 ns, and released after;
/// it logs the instant of each reaction to the pin's level.
#[sim_regs_macro::model]
pub mod toggler {
    use sim_periph::time::{Stamp, Step, Timeline};
    use sim_periph::{Drive, Instant, Level, Pin, Resolved, Sampled, State};

    /// The part's description.
    pub struct Toggler {}

    struct Model {
        pub sense: Pin<Sampled<Level>>,
        reactions: State<Vec<Instant>>,
        at: Stamp,
    }

    impl Model {
        /// A pull-up, a strong low from 1 ns, released from 2 ns.
        #[must_use]
        pub fn sense(&self) -> impl Timeline<Value = Drive> {
            Step::now(Drive::Weak(Level::High))
                .then_at(Instant::from_ps(1_000), Drive::Strong(Level::Low))
                .then_at(Instant::from_ps(2_000), Drive::Released)
        }

        /// The instants of the reactions so far and the pin's resolution.
        pub(crate) fn seen(&self) -> (Vec<Instant>, Resolved) {
            (self.reactions.clone(), self.sense.resolved())
        }

        #[on(sense)]
        fn edge(&mut self) {
            self.at.record();
            self.reactions.push(self.at.expect("recorded"));
        }
    }
}

const OUT: u32 = 0x0;
const RES: u32 = 0x4;
const LVL: u32 = 0x8;
const SOUT: u32 = 0xC;
const SRES: u32 = 0x10;
const EDGES: u32 = 0x14;
const RST: u32 = 0x18;

const HIGH: u32 = 0x10;
const CLEAN: u32 = 0;
const FLOATING: u32 = 3;

/// One picosecond: a pin level is read at least one step after its change.
const STEP: SimDuration = SimDuration::from_ps(1);

/// `h` after a write of `value` to `offset` and one step.
fn set(h: &mut Harness, offset: u32, value: u32) {
    assert_eq!(
        h.access(Request::write(offset, value)),
        Reply::ok(0),
        "write {offset:#x}"
    );
    h.advance(STEP);
}

#[test]
fn a_lone_pin_reads_its_pull_or_its_output_clean_and_floats_released() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    for (out, res, lvl) in [
        (3, CLEAN | HIGH, 1),
        (4, CLEAN, 0),
        (2, CLEAN | HIGH, 1),
        (1, CLEAN, 0),
        (0, FLOATING, 0),
        (3, CLEAN | HIGH, 1),
        (0, FLOATING | HIGH, 1),
    ] {
        set(&mut h, OUT, out);
        assert_eq!(h.access(Request::read(RES)), Reply::ok(res), "OUT = {out}");
        assert_eq!(
            h.access(Request::read(LVL)),
            Reply::ok(lvl),
            "OUT = {out}: released, the last clean level"
        );
    }
}

#[test]
fn an_output_register_write_reaches_the_lone_pin_s_own_input_half() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    assert_eq!(h.access(Request::read(LVL)), Reply::ok(0));
    set(&mut h, OUT, 2);
    assert_eq!(
        h.access(Request::read(LVL)),
        Reply::ok(1),
        "the drive is consumed and settles"
    );
}

#[test]
fn a_lone_pin_s_reset_pull_is_in_its_first_read_at_instant_0() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    assert_eq!(h.now(), Instant::ZERO);
    assert_eq!(
        h.access(Request::read(SRES)),
        Reply::ok(CLEAN | HIGH),
        "the pull-up of SOUT"
    );
    h.advance(STEP);
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(0),
        "joined at the start: no reaction"
    );
    set(&mut h, SOUT, 1);
    h.advance(STEP);
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(1),
        "a change after the start reacts"
    );
}

#[test]
fn a_handled_unjoined_pin_is_the_test_core_s_party_once() {
    let pinned = Pinned::default();
    let sense = pinned.sense();
    let mut h = Harness::of(pinned).expect("one node per pin port: no fan-in");
    h.advance(STEP);
    set(&mut h, SOUT, 0);
    h.drive(&sense, Drive::Strong(Level::Low));
    h.advance(STEP);
    h.drive(&sense, Drive::Strong(Level::High));
    h.advance(STEP);
    assert_eq!(
        h.access(Request::read(EDGES)),
        Reply::ok(2),
        "one delivery per change"
    );
    assert_eq!(
        h.access(Request::read(SRES)),
        Reply::ok(CLEAN | HIGH),
        "the test core's drive"
    );
}

#[test]
fn a_model_reset_keeps_a_lone_pin_s_last_level_as_a_one_party_net_does() {
    let (lone, netted, observer) = (Pinned::default(), Pinned::default(), Pinned::default());
    netted.io().to(observer.sense());
    let mut h = Harness::default()
        .at(0, lone)
        .at(0x100, netted)
        .at(0x200, observer)
        .build()
        .expect("the harness builds");
    set(&mut h, 0x200 + SOUT, 0);
    for base in [0, 0x100] {
        set(&mut h, base + OUT, 3);
        set(&mut h, base + RST, 1);
        assert_eq!(
            h.access(Request::read(base + OUT)),
            Reply::ok(0),
            "the reset released the drive"
        );
        assert_eq!(
            h.access(Request::read(base + RES)),
            Reply::ok(FLOATING | HIGH),
            "{base:#x}: the last clean level of the pull-up stays"
        );
    }
}

#[test]
fn a_restored_lone_pin_settles_its_next_change() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    set(&mut h, OUT, 2);
    let snapshot = h.snapshot().expect("a snapshot");
    set(&mut h, OUT, 1);
    h.restore(&snapshot).expect("the restore in place");
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN | HIGH),
        "the restored level"
    );
    set(&mut h, OUT, 4);
    assert_eq!(
        h.access(Request::read(RES)),
        Reply::ok(CLEAN),
        "the next change settles"
    );
    let mut fresh = Harness::of(Pinned::default()).expect("the harness builds");
    fresh
        .restore(&snapshot)
        .expect("the restore into a fresh build");
    assert_eq!(fresh.access(Request::read(LVL)), Reply::ok(1));
    set(&mut fresh, OUT, 1);
    assert_eq!(
        fresh.access(Request::read(LVL)),
        Reply::ok(0),
        "the drive is computed after the restore"
    );
}

/// Toggles `io` of the part at `base` 1 000 times by `OUT` between a strong low and a strong high, each level read
/// one step after its change (the speed workload of a pin's drive change).
#[inline(never)]
fn toggle_1000(h: &mut Harness, base: u32) {
    for i in 0..1_000 {
        set(h, base + OUT, 1 + (i & 1));
        assert_eq!(
            h.access(Request::read(base + LVL)),
            Reply::ok(i & 1),
            "change {i}"
        );
    }
}

#[test]
fn a_lone_pin_follows_each_of_1000_drive_changes() {
    let mut h = Harness::of(Pinned::default()).expect("the harness builds");
    toggle_1000(&mut h, 0);
}

#[test]
fn a_pin_alone_in_a_net_follows_each_of_1000_drive_changes() {
    // The reference of the workload: `io` in a net with a released party, the observer's `sense`.
    let (netted, observer) = (Pinned::default(), Pinned::default());
    netted.io().to(observer.sense());
    let mut h = Harness::default()
        .at(0, netted)
        .at(0x100, observer)
        .build()
        .expect("the harness builds");
    set(&mut h, 0x100 + SOUT, 0);
    toggle_1000(&mut h, 0);
}

#[test]
fn the_generated_list_has_the_ends_of_every_pin_element() {
    assert_eq!(Toggler::pin_ends().len(), 1, "one pin");
    assert_eq!(Row::pin_ends().len(), Line::COUNT, "a pin array");
    assert_eq!(Pinned::pin_ends().len(), 2, "two pins");
    assert!(crate::gate::Gate::pin_ends().is_empty(), "no pin");
}

/// A clocked core and two togglers, `netted`'s pin alone in a net.
#[derive(Composite)]
struct Board {
    cpu: CortexM,
    hclk: FixedClock,
    lone: Toggler,
    netted: Toggler,
}

#[test]
fn a_lone_sampled_pin_samples_and_reacts_at_the_instants_of_the_pin_alone_in_a_net() {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(1_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let board = Board {
        cpu,
        hclk,
        lone: Toggler::default(),
        netted: Toggler::default(),
    };
    let net = PinNet::new("n");
    board.netted.sense().to(&net);
    let mut m = Machine::build(&board).expect("the machine builds");
    let seen = |m: &Machine, name: &str| m.model(m.find::<Toggler>(name).expect(name)).seen();
    assert_eq!(seen(&m, "lone"), seen(&m, "netted"), "the start");
    assert!(
        seen(&m, "lone").0.is_empty(),
        "the reset pull joins with no reaction"
    );
    let mut at = 0;
    for ps in [999, 1_000, 1_001, 1_002, 1_999, 2_000, 2_001, 3_000] {
        m.run_for(SimDuration::from_ps(ps - at)).expect("the run");
        at = ps;
        assert_eq!(seen(&m, "lone"), seen(&m, "netted"), "at {ps} ps");
    }
    let (reactions, resolved) = seen(&m, "lone");
    assert_eq!(reactions.len(), 1, "the fall at 1 ns only: {reactions:?}");
    assert_eq!(
        resolved.digital,
        DigitalLevel::Floating { last: Level::Low }
    );
}

/// The parts at `bases` read `res` from `SRES` and `edges` from `EDGES`.
#[track_caller]
fn sensed(h: &mut Harness, bases: [u32; 3], (res, edges): (u32, u32)) {
    for base in bases {
        assert_eq!(
            h.access(Request::read(base + SRES)),
            Reply::ok(res),
            "{base:#x}: SRES"
        );
        assert_eq!(
            h.access(Request::read(base + EDGES)),
            Reply::ok(edges),
            "{base:#x}: EDGES"
        );
    }
}

/// A register write at instant 0 changes a sampled pin before its first sampling, so the join of the start takes the
/// new level at that sampling with no reaction (ports.md "Joining": a change before the first sampling is the
/// join's), for a lone pin as for a pin in a net; the next change reacts.
#[test]
fn a_register_write_at_instant_0_changes_a_sampled_pin_with_no_reaction_lone_or_in_a_net() {
    let (lone, netted, partner) = (Pinned::default(), Pinned::default(), Pinned::default());
    netted.sense().to(partner.sense());
    let mut h = Harness::default()
        .at(0, lone)
        .at(0x100, netted)
        .at(0x200, partner)
        .build()
        .expect("the harness builds");
    let parts = [0, 0x100, 0x200];
    for base in [0, 0x100] {
        assert_eq!(
            h.access(Request::write(base + SOUT, 1)),
            Reply::ok(0),
            "strong low"
        );
    }
    assert_eq!(h.now(), Instant::ZERO, "the writes are at instant 0");
    h.advance(STEP);
    h.advance(STEP);
    sensed(&mut h, parts, (CLEAN, 0));
    for base in [0, 0x100] {
        set(&mut h, base + SOUT, 2);
    }
    h.advance(STEP);
    sensed(&mut h, parts, (CLEAN | HIGH, 1));
}
