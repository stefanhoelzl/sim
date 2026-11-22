//! `light-catch-up` (instants.md "Invariants not enforced by types"), through the inspection seam
//! [`InstanceOf::logged_since`]: a light catch-up of a deferred writer writes nothing the framework acts on after a
//! handler, and a writer that pushes on a stream, records a stamp a trigger reads, changes its covered ranges, or
//! writes what a value output reads shows it there; the field of a writer that keeps its ranges after going exact
//! shows that.

use sim_types::track::Row;

use super::outputs::Outputs;
use super::{InstanceOf, Pending};
use crate::regs::Access;
use crate::slot::Instance;
use crate::track::EntryReaders;
use crate::{
    Bus, BusHost, Covered, EntrySink, Env, HandlerEffects, Instant, Mmio, RegisterHost, Size,
    SlotId, StandInHost,
};

/// The writer's source and destination.
pub(in crate::instance) const SRC: u32 = 0x100;
pub(in crate::instance) const DST: u32 = 0x200;

/// The bits of `MODE`: a catch-up also pushes, records `pace`, and covers one more range (`MISBEHAVE`); an exact
/// catch-up keeps the ranges (`KEEP`); a catch-up writes `skewed`, which `deferring` reads (`SNEAKY`).
const MISBEHAVE: u8 = 1;
const KEEP: u8 = 2;
const SNEAKY: u8 = 4;

/// `CTRL.V`: a write of 1 covers the writer's source and destination; `MODE.V`: the misbehaviors of a catch-up.
macro_rules! writer_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CTRL @ 0x0 reset 0x0 { V @ 0 rw; }
            MODE @ 0x4 reset 0x0 { V @ 0:3 rw; }
        } }
    };
}

/// A deferred writer: a write of `CTRL` covers a source and a destination; a catch-up copies the source word plus
/// one to the destination through its bus and logs `(time in ps, exact)`; an exact one uncovers its ranges unless
/// `KEEP`, and records `exact` 1 ps later, whose trigger logs `(time in ps, false)`. A write of `MODE` changes no
/// range. `deferring` is high while a range is granted or `skewed` is set. With `MISBEHAVE` a catch-up also pushes
/// on `pulse`, records `pace` 1 ps later, and covers one more range (what a light catch-up must not do).
#[sim_regs_macro::model(regs = writer_regs)]
pub(in crate::instance) mod writer {
    use super::{DST, KEEP, MISBEHAVE, SNEAKY, SRC};
    use crate::model::Effects;
    use crate::time::{Clock, Stamp, Step};
    use crate::{
        Bus, CatchUpRequest, Covered, Deferral, FieldWrite, Instant, Level, SimDuration, Size,
        State, Stream,
    };

    /// The writer's description.
    pub struct Writer {}

    struct Model {
        pub pulse: Stream<()>,
        deferral: Deferral,
        caught: State<Vec<(u64, bool)>>,
        mode: State<u8>,
        skewed: State<u32>,
        pace: Stamp,
        paces: State<u32>,
        exact: Stamp,
    }

    impl Model {
        /// High while `skewed` is set or a range is granted: it reads `skewed` first, so always.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn deferring(&self) -> Level {
            Level::from(*self.skewed > 0 || self.deferral.any_granted())
        }

        #[write(CTRL.V)]
        fn covers(&mut self, req: FieldWrite<WriterCtrl, bool>) {
            if req.written() {
                self.deferral.cover([
                    Covered::source(SRC..SRC + 4),
                    Covered::destination(DST..DST + 4),
                ]);
            }
        }

        #[write(MODE.V)]
        fn set_mode(&mut self, req: FieldWrite<WriterMode, u8>) {
            *self.mode = req.written();
        }

        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
            let at = Instant::from_ps(req.now().value(&self.root()));
            self.caught.push((at.as_ps(), req.exact));
            let access = |addr| crate::MasterAccess {
                addr: sim_types::Addr::new(addr),
                size: Size::Word,
                now: at,
                attrs: crate::access::NeutralAttrs::UNPRIVILEGED,
            };
            let word = bus.on(()).read(access(SRC)).unwrap_or(0);
            bus.on(()).write(access(DST), word + 1).unwrap_or(());
            if req.exact {
                if *self.mode & KEEP == 0 {
                    self.deferral.clear();
                }
                self.exact.record_after(SimDuration::from_ps(1));
            }
            if *self.mode & SNEAKY != 0 {
                *self.skewed += 1;
            }
            if *self.mode & MISBEHAVE != 0 {
                self.pulse.push(());
                self.pace.record_after(SimDuration::from_ps(1));
                self.deferral
                    .cover([Covered::destination(DST + 4..DST + 8)]);
            }
        }

        #[on(Step::events(&self.pace))]
        fn paced(&mut self) {
            *self.paces += 1;
        }

        #[on(Step::events(&self.exact))]
        fn exact_done(&mut self, fx: &mut Effects) {
            let at = fx.value(&self.root());
            self.caught.push((at, false));
        }

        /// The root clock: its count is the time in ps.
        #[continuous]
        fn root(&self) -> Clock {
            Clock::root()
        }
    }

    /// The catch-ups so far, as `(time in ps, exact)`.
    pub(in crate::instance) fn caught(model: &Model) -> Vec<(u64, bool)> {
        model.caught.to_vec()
    }

    /// The writer's deferral field.
    pub(in crate::instance) const fn deferral(model: &Model) -> &Deferral {
        &model.deferral
    }

    /// The writer's `skewed` cell.
    pub(super) fn skewed(model: &Model) -> u32 {
        *model.skewed
    }
}

/// The model of the writer.
pub(in crate::instance) type WriterModel = <writer::Writer as crate::model::Description>::Model;

/// A host that grants every range and logs the times of the handlers it was told of (touched) and how many it
/// booked.
#[derive(Default)]
struct Recording {
    host: StandInHost,
    touched: Vec<u64>,
    booked: usize,
}

impl EntrySink for Recording {
    fn flip(&mut self, _: &EntryReaders) {}
}

impl RegisterHost for Recording {
    fn order(&mut self) -> &mut u64 {
        &mut self.host.order
    }

    fn defer(&mut self, _: &[Covered], granted: &mut [bool]) {
        granted.fill(true);
    }

    fn touch(&mut self, _: SlotId, now: Instant) {
        self.touched.push(now.as_ps());
    }

    fn after(&mut self, _: SlotId, _: HandlerEffects) {
        self.booked += 1;
    }
}

impl BusHost for Recording {
    fn bus(&mut self) -> &mut dyn Bus {
        &mut self.host.bus
    }
}

/// The handler environment of `host` at `ps`.
fn env(host: &mut Recording, ps: u64) -> Env<'_, Recording> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

/// The commit phase, the quiet point, and the end of the instant of `m`, as the owner runs them after a handler.
fn quiet(m: &mut InstanceOf<WriterModel>) {
    let flips = &mut StandInHost::default();
    let _ = Instance::<StandInHost>::commit(m, flips);
    let _ = Instance::<StandInHost>::commit_clocks(m, &mut |_, _| {}, flips);
    Instance::<StandInHost>::end_instant(m, flips);
}

/// A word write of `value` at `offset` of `m` at `ps`, then the rest of its instant.
fn write(
    m: &mut InstanceOf<WriterModel>,
    host: &mut Recording,
    (offset, value): (u32, u32),
    ps: u64,
) {
    let table = <WriterModel as crate::model::ModelDef>::REGISTERS.expect("a register table");
    let at: Access = (table.locate)(offset, Size::Word)
        .ok()
        .flatten()
        .expect("a register of the writer");
    let access = Mmio::new(offset, Size::Word, Instant::from_ps(ps));
    m.write(at, access, value, &mut env(host, ps))
        .expect("the write");
    quiet(m);
}

/// A writer started at 0 with its ranges covered at 5 ps and its `MODE` written with `mode` at 6 ps.
fn writer(host: &mut Recording, mode: u8) -> InstanceOf<WriterModel> {
    use crate::model::Description;
    let row = Row::try_from(1).expect("a row");
    let mut m = InstanceOf::new(row, writer::Writer::default().create());
    m.start(&mut env(host, 0));
    quiet(&mut m);
    write(&mut m, host, (0x0, 1), 5);
    write(&mut m, host, (0x4, u32::from(mode)), 6);
    m
}

/// Nothing written since the last handler that the framework acts on.
fn nothing_pending() -> Pending {
    Pending {
        pushed: false,
        red: Vec::new(),
        triggers: Vec::new(),
        deferral: false,
    }
}

#[test]
fn a_light_catch_up_runs_the_writer_and_logs_nothing_the_framework_acts_on() {
    let mut host = Recording::default();
    let mut m = writer(&mut host, 0);
    let booked = (host.touched.clone(), host.booked);
    assert_eq!(m.logged_since(), nothing_pending());
    m.catch_up(false, &mut env(&mut host, 9));
    assert_eq!(writer::caught(m.model()), [(9, false)]);
    assert_eq!(
        m.logged_since(),
        nothing_pending(),
        "only private cells written"
    );
    assert_eq!(
        (host.touched.clone(), host.booked),
        booked,
        "no handler: nothing booked"
    );
    let accesses = host.host.bus.accesses();
    assert_eq!(accesses.len(), 2, "the catch-up's read and write");
    assert_eq!(accesses[1].3, Some(1), "written through the bus");
    assert!(
        Instance::<StandInHost>::changes(&m).is_empty()
            && Instance::<StandInHost>::next_timer(&mut m).is_none(),
        "nothing collected"
    );
}

/// A catch-up that pushes, records a stamp a trigger reads, and covers a range leaves those writes for the
/// framework: the push, the trigger of the recorded `pace`, the deferral's cell, and `deferring`, which reads it.
#[test]
fn a_light_catch_up_with_effects_leaves_them_in_the_write_log() {
    let mut host = Recording::default();
    let mut m = writer(&mut host, MISBEHAVE);
    assert_eq!(m.logged_since(), nothing_pending());
    m.catch_up(false, &mut env(&mut host, 9));
    let deferring = Outputs::<WriterModel>::flat(WriterModel::__output_deferring());
    assert_eq!(
        m.logged_since(),
        Pending {
            pushed: true,
            red: vec![deferring],
            triggers: vec![0],
            deferral: true,
        }
    );
}

/// A catch-up that writes what a value output reads turns that output's memo red.
#[test]
fn a_light_catch_up_that_writes_what_a_value_output_reads_turns_it_red() {
    let mut host = Recording::default();
    let mut m = writer(&mut host, SNEAKY);
    assert_eq!(m.logged_since(), nothing_pending(), "`mode` is private");
    m.catch_up(false, &mut env(&mut host, 9));
    let deferring = Outputs::<WriterModel>::flat(WriterModel::__output_deferring());
    assert_eq!(writer::skewed(m.model()), 1);
    assert_eq!(
        m.logged_since(),
        Pending {
            red: vec![deferring],
            ..nothing_pending()
        }
    );
}

/// A writer that goes exact covers nothing afterwards: one that keeps its ranges is seen in its field.
#[test]
fn an_exact_catch_up_that_keeps_its_ranges_still_covers_them() {
    let mut host = Recording::default();
    let mut m = writer(&mut host, KEEP);
    m.catch_up(true, &mut env(&mut host, 9));
    let deferral = writer::deferral(m.model());
    assert_eq!(
        deferral.covered().len(),
        2,
        "the source and the destination"
    );
    assert!(deferral.any_granted());
    let mut exact = writer(&mut host, 0);
    assert!(
        writer::deferral(exact.model()).any_granted(),
        "granted before"
    );
    exact.catch_up(true, &mut env(&mut host, 9));
    let deferral = writer::deferral(exact.model());
    assert!(
        deferral.covered().is_empty() && !deferral.any_granted(),
        "a writer that goes exact covers nothing afterwards"
    );
}
