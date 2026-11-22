//! Views that warn (model.md "Effects").
//!
//! A `&self` read method may take `fx` to warn, only to warn. Its warnings are kept with its memoized result and
//! reported again on each read the memo serves, so a memoized read warns on every access and keeps its memo; the memo
//! goes stale when a cell it read changes, as any memo. A read that depends on the access (its size, `SUB`) runs
//! on every read and warns each time. GPIO's input read is a view of a pin that warns for a wire that isn't clean
//! (`Pin::resolved`).

use sim_periph::access::Request;
use std::cell::Cell;

use sim_machine::Harness;
use sim_periph::model::{Description, Effects, ModelDef, Reply};
use sim_periph::{Env, Instance, Instant, Mmio, ReadMemos, Size, StandInHost, Warning};

thread_local! {
    /// The calls of `VAL`'s and of `PLAIN`'s views.
    static CALLS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    /// The calls of `LANES.LO`'s view.
    static LO_CALLS: Cell<u32> = const { Cell::new(0) };
}

/// The calls of `VAL`'s view and of `PLAIN`'s so far.
fn calls() -> (u32, u32) {
    CALLS.with(Cell::get)
}

/// The registers of `Viewer`: `VAL.V` (`level`, warning `High` above 3), `LVL.V` (a write sets `level`), `PLAIN.V`
/// (`level`, no warning), `SUB` (a constant, warning `Narrow` for a read narrower than a word), `TWO.V`
/// (`level`, warning `A` and `B`), `LANES.LO` and `LANES.HI` (`level` and its double, in byte lanes 0 and 1, warning
/// `Lo` and `Hi`).
macro_rules! viewer_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            VAL @ 0x0 reset 0x0 { V @ 0:8 ro; }
            LVL @ 0x4 reset 0x0 { V @ 0:8 rw; }
            PLAIN @ 0x8 reset 0x0 { V @ 0:8 ro; }
            SUB @ 0xC reset 0x0 { V @ 0:32 ro; }
            TWO @ 0x10 reset 0x0 { V @ 0:8 ro; }
            LANES @ 0x14 reset 0x0 { LO @ 0:8 ro; HI @ 8:8 ro; }
        } }
    };
}

/// A model whose views warn; its window raises no warning of its own for a sub-word access.
#[sim_regs_macro::model(regs = viewer_regs)]
pub mod viewer {
    use sim_periph::model::Effects;
    use sim_periph::{FieldWrite, Size, State, Warning};

    use super::{CALLS, LO_CALLS};

    /// `VAL`'s warning.
    pub(crate) const HIGH: Warning = Warning::Model {
        model: "Viewer",
        name: "High",
    };
    /// `TWO`'s warnings.
    pub(crate) const A: Warning = Warning::Model {
        model: "Viewer",
        name: "A",
    };
    /// `TWO`'s second warning.
    pub(crate) const B: Warning = Warning::Model {
        model: "Viewer",
        name: "B",
    };
    /// `LANES.LO`'s warning.
    pub(crate) const LO: Warning = Warning::Model {
        model: "Viewer",
        name: "Lo",
    };
    /// `LANES.HI`'s warning.
    pub(crate) const HI: Warning = Warning::Model {
        model: "Viewer",
        name: "Hi",
    };
    /// `SUB`'s warning, for a read narrower than a word.
    pub(crate) const NARROW: Warning = Warning::Model {
        model: "Viewer",
        name: "Narrow",
    };

    /// The viewer's description.
    pub struct Viewer {}

    struct Model {
        level: State<u8>,
    }

    impl Model {
        #[read(VAL.V)]
        fn val(&self, fx: &mut Effects) -> u8 {
            CALLS.with(|c| c.set((c.get().0 + 1, c.get().1)));
            if *self.level > 3 {
                fx.warn(HIGH);
            }
            *self.level
        }

        #[write(LVL.V)]
        fn set_level(&mut self, req: FieldWrite<ViewerLvl, u8>) {
            *self.level = req.written();
        }

        #[read(PLAIN.V)]
        fn plain(&self) -> u8 {
            CALLS.with(|c| c.set((c.get().0, c.get().1 + 1)));
            *self.level
        }

        #[read(SUB)]
        fn sub(&self, fx: &mut Effects, req: ViewerSubRequest) -> u32 {
            if req.size() != Size::Word {
                fx.warn(NARROW);
            }
            0x1234_5678
        }

        #[read(TWO.V)]
        fn two(&self, fx: &mut Effects) -> u8 {
            fx.warn(A);
            fx.warn(B);
            *self.level
        }

        #[read(LANES.LO)]
        fn lo(&self, fx: &mut Effects) -> u8 {
            LO_CALLS.with(|c| c.set(c.get() + 1));
            fx.warn(LO);
            *self.level
        }

        #[read(LANES.HI)]
        fn hi(&self, fx: &mut Effects) -> u8 {
            fx.warn(HI);
            *self.level * 2
        }
    }
}

use viewer::{A, B, HI, HIGH, LO, NARROW, Viewer};

const VAL: u32 = 0x0;
const LVL: u32 = 0x4;
const PLAIN: u32 = 0x8;
const SUB: u32 = 0xC;
const TWO: u32 = 0x10;
const LANES: u32 = 0x14;

type Model = <Viewer as Description>::Model;

fn harness() -> Harness {
    Harness::of(Viewer::default()).expect("the harness builds")
}

#[test]
fn a_memoized_view_that_warned_warns_again_on_each_served_read_with_no_rerun() {
    let mut h = harness();
    h.access(Request::write(LVL, 5));
    let before = calls().0;
    for _ in 0..4 {
        assert_eq!(h.access(Request::read(VAL)), Reply::ok(5));
    }
    assert_eq!(h.warnings(), [HIGH; 4], "four reads, four warnings");
    assert_eq!(
        calls().0 - before,
        1,
        "one evaluation, three reads its memo served"
    );
}

#[test]
fn a_view_whose_cell_changed_runs_again_and_its_warning_stops() {
    let mut h = harness();
    h.access(Request::write(LVL, 5));
    h.access(Request::read(VAL));
    h.access(Request::write(LVL, 1));
    let before = calls().0;
    for _ in 0..3 {
        assert_eq!(h.access(Request::read(VAL)), Reply::ok(1));
    }
    assert_eq!(
        h.warnings(),
        [HIGH],
        "only the read before the change warned"
    );
    assert_eq!(calls().0 - before, 1, "one run again, then served");
}

#[test]
fn a_view_s_warnings_come_again_in_order() {
    let mut h = harness();
    h.access(Request::read(TWO));
    h.access(Request::read(TWO));
    h.access(Request::write(LVL, 2));
    h.access(Request::read(TWO));
    assert_eq!(h.warnings(), [A, B, A, B, A, B]);
}

#[test]
fn a_sub_word_read_warns_on_every_access() {
    let mut h = harness();
    for _ in 0..3 {
        assert_eq!(
            h.access(Request::read(SUB).with_size(Size::Byte, Size::Byte.lanes_at(SUB))),
            Reply::ok(0x78)
        );
    }
    assert_eq!(h.access(Request::read(SUB)), Reply::ok(0x1234_5678));
    assert_eq!(h.warnings(), [NARROW; 3], "a word read warns nothing");
}

/// A field view's warning is kept with its field's bits: a sub-word read reports only the warnings of the fields in
/// the byte lanes it reads, also when its memo serves it; a word read reports them all.
#[test]
fn a_sub_word_read_of_a_field_view_warns_only_for_the_fields_of_its_lanes() {
    let mut h = harness();
    h.access(Request::write(LVL, 3));
    let byte = |h: &mut Harness| {
        h.access(Request::read(LANES).with_size(Size::Byte, Size::Byte.lanes_at(LANES)))
    };
    let before = LO_CALLS.with(Cell::get);
    assert_eq!(byte(&mut h), Reply::ok(0x03));
    assert_eq!(h.warnings(), [LO], "a byte read of lane 0: `LO`'s only");
    assert_eq!(h.access(Request::read(LANES)), Reply::ok(0x0603));
    assert_eq!(h.warnings()[1..], [LO, HI], "a word read: both");
    assert_eq!(byte(&mut h), Reply::ok(0x03));
    assert_eq!(h.warnings()[3..], [LO], "served by the memo: `LO`'s again");
    assert_eq!(
        h.access(Request::read(LANES).with_size(Size::Half, Size::Half.lanes_at(LANES))),
        Reply::ok(0x0603)
    );
    assert_eq!(
        h.warnings()[4..],
        [LO, HI],
        "a half-word read of both lanes"
    );
    assert_eq!(
        LO_CALLS.with(Cell::get) - before,
        1,
        "one evaluation, the other reads served by its memo"
    );
}

#[test]
fn a_view_without_fx_warns_nothing_and_stays_memoized() {
    let mut h = harness();
    h.access(Request::write(LVL, 5));
    let before = calls().1;
    for _ in 0..4 {
        assert_eq!(h.access(Request::read(PLAIN)), Reply::ok(5));
    }
    assert_eq!(h.warnings(), []);
    assert_eq!(calls().1 - before, 1);
}

/// The viewer's instance, started at 0, with its host, and its reads through `InstanceOf::read` (no register
/// image: every read reaches the instance).
struct Testbed {
    m: Box<dyn Instance<StandInHost>>,
    host: StandInHost,
    warnings: Vec<Warning>,
}

impl Testbed {
    fn new() -> Self {
        let row = sim_types::track::Row::try_from(1).expect("a row");
        let mut testbed = Self {
            m: sim_periph::instance_of::<Model, StandInHost>(row, Viewer::default().create()),
            host: StandInHost::default(),
            warnings: Vec::with_capacity(64),
        };
        testbed.m.move_to(std::num::NonZeroU32::MIN, 1);
        testbed.m.start(&mut Env {
            now: Instant::ZERO,
            host: &mut testbed.host,
        });
        testbed
    }

    /// The word access of `offset` at `ps`: a read, or a write of `value`.
    fn access(&mut self, offset: u32, value: Option<u32>, ps: u64) -> Option<u32> {
        let table = <Model as ModelDef>::REGISTERS.expect("registers");
        let located = (table.locate)(offset, Size::Word).expect("a register");
        let access = located.expect("a register");
        let mmio = Mmio::new(offset, Size::Word, Instant::from_ps(ps));
        let env = &mut Env {
            now: Instant::from_ps(ps),
            host: &mut self.host,
        };
        match value {
            None => self.m.read(access, mmio, env).value.ok(),
            Some(v) => {
                let _ = self.m.write(access, mmio, v, env);
                None
            }
        }
    }

    /// The warnings since the last call, taken.
    fn take_warnings(&mut self) -> &[Warning] {
        self.warnings.clear();
        self.m.take_warnings(&mut self.warnings);
        &self.warnings
    }
}

#[test]
fn a_served_read_of_a_view_that_warns_through_the_instance_warns() {
    let mut testbed = Testbed::new();
    testbed.access(LVL, Some(7), 10);
    let before = calls().0;
    for ps in [20, 30, 40] {
        assert_eq!(testbed.access(VAL, None, ps), Some(7));
    }
    assert_eq!(testbed.take_warnings(), [HIGH; 3]);
    assert_eq!(
        calls().0 - before,
        1,
        "it takes no pure read: the memo serves it"
    );
}

/// A served read of a view, with or without warnings, allocates nothing in steady state (coding-guidelines.md
/// "Runtime hygiene").
#[test]
fn a_served_read_of_a_view_with_or_without_warnings_allocates_nothing() {
    let mut testbed = Testbed::new();
    testbed.access(LVL, Some(7), 10);
    for ps in [20, 30] {
        testbed.access(VAL, None, ps);
        testbed.access(TWO, None, ps);
        testbed.access(PLAIN, None, ps);
        let _ = testbed.take_warnings();
    }
    let mut warned = 0;
    let info = allocation_counter::measure(|| {
        for ps in [40, 50] {
            testbed.access(VAL, None, ps);
            testbed.access(TWO, None, ps);
            testbed.access(PLAIN, None, ps);
            warned += testbed.take_warnings().len();
        }
    });
    assert_eq!(info.count_total, 0);
    assert_eq!(warned, 6, "each round: `VAL`'s one and `TWO`'s two");
}

/// Outside an instance (no memos), each read of a view that warns calls it and warns, and it has no pure read.
#[test]
fn outside_an_instance_each_read_of_a_view_that_warns_calls_it() {
    let table = <Model as ModelDef>::REGISTERS.expect("registers");
    let mut m = Viewer::default().create();
    let at = |offset| {
        let located = (table.locate)(offset, Size::Word).expect("a register");
        let access = located.expect("a register");
        (access, Mmio::new(offset, Size::Word, Instant::ZERO))
    };
    let mut warnings = Vec::new();
    let (acc, mmio) = at(LVL);
    let _ = (table.write)(&mut m, acc, mmio, 4, &mut Effects::new(&mut warnings));
    let before = calls().0;
    let (acc, mmio) = at(VAL);
    for _ in 0..2 {
        let read = (table.read)(
            &mut m,
            acc,
            mmio,
            &mut ReadMemos::off(),
            &mut Effects::new(&mut warnings),
        );
        assert_eq!(read, Ok(4));
    }
    assert_eq!(warnings, [HIGH; 2]);
    assert_eq!(calls().0 - before, 2);
    assert!(
        (table.read_pure)(&m, acc, mmio, &mut ReadMemos::off()).is_none(),
        "no pure read"
    );
    let (acc, mmio) = at(PLAIN);
    assert_eq!(
        (table.read_pure)(&m, acc, mmio, &mut ReadMemos::off()),
        Some(Ok(4))
    );
}

/// The registers of `Port`: `IDR.ID[n]`, the level of pin `n`.
macro_rules! port_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            IDR @ 0x0 reset 0x0 { ID[4] @ 0 ro index Line; }
        } }
    };
}

/// GPIO's input read (pin-usage.md "GPIO input: a polled read"): `IDR.ID[n]` is a view of pin
/// `n`'s level that warns for a pin whose wire isn't clean (GPIO-046).
#[sim_regs_macro::model(regs = port_regs)]
pub mod port {
    use sim_periph::model::{Effects, PortNumber};
    use sim_periph::{DigitalLevel, Drive, Each, Level, Pin, Polled, Warning};

    /// The index of a pin.
    pub type Line = PortNumber<0, 3>;

    /// The warning of a read of a floating or contended pin.
    pub(crate) const NOT_CLEAN: Warning = Warning::Model {
        model: "Port",
        name: "NotClean",
    };

    /// The port's description.
    pub struct Port {}

    struct Model {
        pub pin: Each<Line, Pin<Polled<Level>>>,
    }

    impl Model {
        /// Released: the test core drives the pins.
        #[must_use]
        pub fn pin(&self, _: Line) -> Drive {
            Drive::Released
        }

        #[read(IDR.ID[n])]
        fn input(&self, fx: &mut Effects, n: Line) -> bool {
            if !matches!(self.pin[n].resolved().digital, DigitalLevel::Clean(_)) {
                fx.warn(NOT_CLEAN);
            }
            self.pin[n].is_high()
        }
    }
}

#[test]
fn gpio_s_input_read_warns_for_each_pin_that_isn_t_clean_on_every_read() {
    use sim_periph::{Drive, Level};

    let port = port::Port::default();
    let pins = [0, 1, 2, 3].map(|n| port.pin(n));
    let mut h = Harness::of(port).expect("the harness builds");
    h.drive(&pins[1], Drive::Strong(Level::High));
    h.drive(&pins[2], Drive::Weak(Level::Low));
    for _ in 0..2 {
        assert_eq!(h.access(Request::read(0x0)), Reply::ok(0b0010));
    }
    assert_eq!(
        h.warnings(),
        [port::NOT_CLEAN; 4],
        "pins 0 and 3 float, on each of the two reads"
    );
    h.drive(&pins[0], Drive::Weak(Level::Low));
    h.drive(&pins[3], Drive::Strong(Level::Low));
    assert_eq!(h.access(Request::read(0x0)), Reply::ok(0b0010));
    assert_eq!(
        h.warnings(),
        [port::NOT_CLEAN; 4],
        "every pin clean: no new warning"
    );
}
