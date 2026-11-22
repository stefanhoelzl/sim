//! An instance run the way the machine runs it: handler, deliver the instant's values (the commit phase), end the
//! instant, on `#[model]` test models in an [`InstanceOf`]. The first part holds the hosts.

use super::*;
use crate::host::Booking;
use crate::regs::Access;
use crate::{
    Anchored, Attrs, Bus, BusError, BusHost, Covered, Deferral, Env, HandlerEffects, Instant,
    Level, Mmio, RegisterHost, Response, RouteAccess, Size, StandInHost, Warning,
};
use serde::{Deserialize, Serialize};

const SLOT: SlotId = SlotId::new(3);

/// A host that counts how often handlers reach the order counter.
#[derive(Default)]
struct Counting {
    host: StandInHost,
    orders: usize,
}

impl crate::EntrySink for Counting {
    fn flip(&mut self, _: &crate::EntryReaders) {}
}

impl Counting {
    fn env(&mut self) -> Env<'_, Self> {
        Env {
            now: Instant::ZERO,
            host: self,
        }
    }
}

impl RegisterHost for Counting {
    fn order(&mut self) -> &mut u64 {
        self.orders += 1;
        self.host.order()
    }

    fn touch(&mut self, slot: SlotId, now: Instant) {
        self.host.touch(slot, now);
    }

    fn after(&mut self, slot: SlotId, effects: HandlerEffects) {
        self.host.after(slot, effects);
    }
}

/// What a handler books: `outputs`, and the earliest timer at `timer` ps.
fn effects(outputs: bool, timer: Option<u64>) -> HandlerEffects {
    HandlerEffects {
        outputs,
        // `off`, trigger 2 (after `blink` and `fade` in field order): its key.
        timer: timer.map(|ps| (Instant::from_ps(ps), key_of(2, false))),
    }
}

/// A stand-in host that grants every destination and refuses every source, and logs how many ranges it
/// decided each time, the times of the handlers it booked (touched, and after with their effects), and the
/// cache entries handed over to be flipped (one union).
#[derive(Default)]
struct Granting {
    host: StandInHost,
    decided: Vec<usize>,
    touched: Vec<u64>,
    booked: Vec<HandlerEffects>,
    flipped: crate::EntryReaders,
}

impl crate::EntrySink for Granting {
    fn flip(&mut self, entries: &crate::EntryReaders) {
        self.flipped.union_with(entries);
    }
}

impl RegisterHost for Granting {
    fn order(&mut self) -> &mut u64 {
        self.host.order()
    }

    fn defer(&mut self, covered: &[Covered], granted: &mut [bool]) {
        self.decided.push(covered.len());
        for (c, g) in covered.iter().zip(granted) {
            *g = c.writes();
        }
    }

    fn touch(&mut self, _: SlotId, now: Instant) {
        self.touched.push(now.as_ps());
    }

    fn after(&mut self, _: SlotId, effects: HandlerEffects) {
        self.booked.push(effects);
    }
}

impl BusHost for Granting {
    fn bus(&mut self) -> &mut dyn Bus {
        self.host.bus()
    }
}

impl Granting {
    fn env(&mut self, ps: u64) -> Env<'_, Self> {
        Env {
            now: Instant::from_ps(ps),
            host: self,
        }
    }
}

#[path = "state_serde_tests.rs"]
mod state_serde;

#[path = "memo_tests.rs"]
mod memo;

/// The key of trigger `index` of the model in [`SLOT`], which masters the bus if `master`.
fn key_of(index: usize, master: bool) -> u64 {
    crate::timer::key(
        SLOT,
        crate::timer::LineEntry::timeline(crate::timer::place(index)),
        master,
    )
}

// ---- the `#[model]` form ----------------------------------------------------------------------------------------

/// `CTRL.ON` (plain storage) lights the lamp; a write of `KICK.GO` flashes it; a write of `NOTE.BIT` raises a model
/// warning naming the written bit.
macro_rules! lamp_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CTRL @ 0x0 reset 0x0 { ON @ 0 rw; }
            KICK @ 0x4 reset 0x0 { GO @ 0 rw; }
            NOTE @ 0x8 reset 0x0 { BIT @ 0 rw; }
        } }
    };
}

/// The lamp of the `#[model]` form: a kick flashes (`flashes` counts) and records `off` (10 ps later), `blink` (2
/// kernel edges later), and `fade` (3 kernel edges later), whose triggers run in source order: `off` flashes again,
/// `blink` counts 1, `fade` 10. `lit` follows `CTRL.ON`; `power` is a polled input.
#[sim_regs_macro::model(regs = lamp_regs)]
mod lamp {
    use crate::model::Effects;
    use crate::time::{Stamp, Step};
    use crate::{Clock, FieldWrite, Level, Polled, Sampled, SimDuration, State};
    use sim_regs_macro::ModelWarning;

    /// The warnings of the lamp: a write of `NOTE` with bit 0 clear or set.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum LampWarning {
        /// Bit 0 clear.
        Note0,
        /// Bit 0 set.
        Note1,
    }

    /// The lamp's description.
    pub struct Lamp {}

    struct Model {
        pub kernel_clock: Polled<Clock>,
        pub power: Sampled<Level>,
        blink: Stamp,
        fade: Stamp,
        off: Stamp,
        blinks: State<u32>,
        flashes: State<u32>,
    }

    impl Model {
        /// High while `CTRL.ON` is set.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn lit(&self) -> Level {
            Level::from(*self.ctrl.on)
        }

        #[write(KICK.GO)]
        fn kicked(&mut self, req: FieldWrite<LampKick, bool>) {
            *self.kick.go = req.written();
            *self.flashes += 1;
            self.off.record_after(SimDuration::from_ps(10));
            self.blink.record_after_edges(&self.kernel_clock, 2);
            self.fade.record_after_edges(&self.kernel_clock, 3);
        }

        #[write(NOTE.BIT)]
        fn noted(&mut self, fx: &mut Effects, req: FieldWrite<LampNote, bool>) {
            fx.warn(if req.written() {
                LampWarning::Note1
            } else {
                LampWarning::Note0
            });
        }

        #[on(Step::events(&self.blink))]
        fn blinked(&mut self) {
            *self.blinks += 1;
        }

        #[on(Step::events(&self.fade))]
        fn faded(&mut self) {
            *self.blinks += 10;
        }

        #[on(Step::events(&self.off))]
        fn went_off(&mut self) {
            *self.flashes += 1;
        }
    }

    /// The counts of the blink and fade triggers (1 and 10).
    pub(super) fn blinks(model: &Model) -> u32 {
        *model.blinks
    }

    /// A blink, as the blink trigger counts it.
    pub(super) fn blink(model: &mut Model) {
        *model.blinks += 1;
    }

    /// The flashes: one per kick and one per `off`.
    pub(super) fn flashes(model: &Model) -> u32 {
        *model.flashes
    }

    /// The level of `power`.
    pub(super) fn power(model: &Model) -> Level {
        *model.power
    }
}

use lamp::LampWarning as ModelLampWarning;

/// The model of the `#[model]` lamp.
type LampModel = <lamp::Lamp as crate::model::Description>::Model;

/// The hosts of the recording owners: each lends itself to every handler.
impl crate::Host for Booking {
    type Register<'a> = Self;
    type Bus<'a> = Self;
}

impl crate::Host for Counting {
    type Register<'a> = Self;
    type Bus<'a> = Self;
}

impl BusHost for Counting {
    fn bus(&mut self) -> &mut dyn Bus {
        self.host.bus()
    }
}

/// The decoded register access of a word access at `offset` of the `#[model]` model `M`.
fn model_at<M: crate::model::ModelDef>(offset: u32) -> Access {
    (M::REGISTERS.expect("a register table").locate)(offset, Size::Word)
        .unwrap()
        .unwrap()
}

/// A word write of `value` at `offset` of the `#[model]` lamp in `slot`, at the time of `env`.
fn lamp_write<H: crate::Host>(
    slot: &mut dyn crate::Instance<H>,
    offset: u32,
    value: u32,
    env: &mut Env<'_, H::Bus<'_>>,
) -> Result<(), BusError> {
    let access = Mmio::new(offset, Size::Word, env.now);
    slot.write(model_at::<LampModel>(offset), access, value, env)
}

/// A word read at `offset` of the `#[model]` lamp in `slot`, at the time of `env`.
fn lamp_read<H: crate::Host>(
    slot: &mut dyn crate::Instance<H>,
    offset: u32,
    env: &mut Env<'_, H::Bus<'_>>,
) -> Served {
    let access = Mmio::new(offset, Size::Word, env.now);
    slot.read(model_at::<LampModel>(offset), access, env)
}

/// The model of the `#[model]` instance in `slot`.
fn model_in<M: crate::model::ModelDef, H: crate::Host>(slot: &dyn crate::Instance<H>) -> &M {
    (slot as &dyn std::any::Any)
        .downcast_ref::<InstanceOf<M>>()
        .expect("an instance of the model")
        .model()
}

/// The commit phase, the quiet point, and the end of the instant of `slot`, as the owner runs them after a handler.
fn quiet_slot<H: crate::Host>(slot: &mut dyn crate::Instance<H>) {
    let flips = &mut StandInHost::default();
    let _ = slot.commit(flips);
    let _ = slot.commit_clocks(&mut |_, _| {}, flips);
    slot.end_instant(flips);
}

/// The `#[model]` lamp in [`SLOT`], started at 0 with `env` and after its first instant.
fn model_lamp<H: crate::Host>(env: &mut Env<'_, H::Bus<'_>>) -> Box<dyn crate::Instance<H>> {
    use crate::model::Description;
    let mut slot = crate::instance_of::<LampModel, H>(SLOT.row(), lamp::Lamp::default().create());
    slot.start(env);
    quiet_slot(&mut *slot);
    slot
}

/// The handler environment of `host` at `ps`.
fn stand_in(host: &mut StandInHost, ps: u64) -> Env<'_, StandInHost> {
    Env {
        now: Instant::from_ps(ps),
        host,
    }
}

#[test]
fn a_model_s_span_and_clock_edge_stamps_fire_from_one_queue_in_time_order() {
    let mut host = StandInHost::default();
    let mut lamp = model_lamp::<StandInHost>(&mut stand_in(&mut host, 0));
    let root = Anchored::first(crate::time::Clock::root());
    let kernel = LampModel::__input_kernel_clock();
    lamp.join_input(kernel, root, &mut stand_in(&mut host, 0));
    lamp_write(&mut *lamp, 0x4, 1, &mut stand_in(&mut host, 0)).unwrap();
    quiet_slot(&mut *lamp);
    let fire = |lamp: &mut Box<dyn crate::Instance<StandInHost>>, host: &mut StandInHost, ps| {
        lamp.fire_timer(&mut stand_in(host, ps))
    };
    assert_eq!(fire(&mut lamp, &mut host, 0), Fire::Nothing, "not due yet");
    assert_eq!(
        lamp.next_timer(),
        Some((Instant::from_ps(2), key_of(0, false))),
        "blink: kernel cycle 2"
    );
    let fired: Vec<_> = (0..4).map(|_| fire(&mut lamp, &mut host, 10)).collect();
    assert_eq!(
        fired,
        [
            Fire::Trigger(0),
            Fire::Trigger(1),
            Fire::Trigger(2),
            Fire::Nothing
        ],
        "blink at 2 ps, fade at 3 ps, off at 10 ps"
    );
    let model = model_in::<LampModel, _>(&*lamp);
    assert_eq!(lamp::blinks(model), 11, "blink and fade");
    assert_eq!(lamp::flashes(model), 2, "the kick, and off flashed");
    assert_eq!(lamp.next_timer(), None, "expired");
}

/// The commit places a `#[model]` model's triggers by their keys ([`crate::timer::LineEntry::timeline`]): a kick
/// whose commit schedules `off` takes nothing from the owner's order counter.
#[test]
fn placing_a_model_s_triggers_never_reaches_the_order_counter() {
    let mut counting = Counting::default();
    let mut lamp = model_lamp::<Counting>(&mut counting.env());
    lamp_write(&mut *lamp, 0x4, 1, &mut counting.env()).unwrap();
    quiet_slot(&mut *lamp);
    assert!(lamp.next_timer().is_some(), "`off` scheduled");
    assert_eq!(counting.orders, 0);
}

/// The `#[model]` lamp started through a [`Booking`] host, its kernel clock stopped, then kicked at 2 ps after a
/// pure read at 1 ps (`off` due at 12 ps; `blink` and `fade` wait for kernel cycles that never come).
fn kicked_model_lamp(host: &mut Booking) -> Box<dyn crate::Instance<Booking>> {
    let mut lamp = model_lamp::<Booking>(&mut host.env(0));
    assert!(!lamp_read(&mut *lamp, 0x0, &mut host.env(1)).handled);
    lamp_write(&mut *lamp, 0x4, 1, &mut host.env(2)).unwrap();
    quiet_slot(&mut *lamp);
    lamp
}

/// A register access, a sampling of an input, and a trigger book themselves with their effects; a pure read only
/// touches. The sampling of `power` (root-sampled, `k = 1`) runs 1 ps after its delivery.
#[test]
fn a_model_s_register_accesses_and_samplings_book_themselves_and_a_pure_read_only_touches() {
    let mut host = Booking::default();
    let mut lamp = kicked_model_lamp(&mut host);
    let start = (SLOT, effects(true, None));
    let kick = (SLOT, effects(true, None));
    assert_eq!(
        host.booked,
        [start, kick],
        "start, the kick (`off` is scheduled at the commit); not the pure read"
    );
    let power = LampModel::__input_power();
    let stored = lamp.store_input(power, (Level::High, Instant::from_ps(3)), &mut host);
    assert!(stored.timer, "a sampling asked");
    assert_eq!(lamp.fire_timer(&mut host.env(4)), Fire::Framework);
    assert_eq!(host.booked[2], (SLOT, effects(false, Some(12))));
    assert_eq!(
        host.touched,
        [0, 1, 2, 4].map(|ps| (SLOT, ps)),
        "every entry, the pure read included; not the delivery of the commit"
    );
    assert_eq!(lamp::power(model_in::<LampModel, _>(&*lamp)), Level::High);
}

#[test]
fn a_model_s_routed_accesses_book_like_generic_ones() {
    let mut host = Booking::default();
    let mut lamp = kicked_model_lamp(&mut host);
    let route = |offset| RouteAccess {
        offset,
        at: model_at::<LampModel>(offset),
    };
    let access = |offset, ps| Mmio::new(offset, Size::Word, Instant::from_ps(ps));
    let read = lamp.routed_read(&route(0x0), access(0x0, 3), &mut host);
    let pure = Served {
        value: Ok(0),
        handled: false,
    };
    assert_eq!(read, pure, "CTRL is plain storage: a pure read");
    let write = lamp.routed_write(&route(0x4), access(0x4, 4), 1, &mut host);
    assert_eq!(
        write,
        Served {
            value: Ok(0),
            handled: true
        }
    );
    let kick = crate::HandlerEffects {
        outputs: true,
        timer: Some((Instant::from_ps(12), key_of(2, false))),
    };
    assert_eq!(
        host.booked[2..],
        [(SLOT, kick)],
        "the second kick (the first kick's `off` at 12 ps is still the head: the restart at 4 + 10 ps is \
         scheduled at the commit); not the pure read"
    );
    quiet_slot(&mut *lamp);
    assert_eq!(
        lamp.next_timer(),
        Some((Instant::from_ps(14), key_of(2, false))),
        "off restarted"
    );
    assert_eq!(host.touched[3..], [3, 4].map(|ps| (SLOT, ps)));
}

#[test]
fn a_model_s_timers_book_themselves_when_they_ran() {
    let mut host = Booking::default();
    let mut lamp = kicked_model_lamp(&mut host);
    assert_eq!(lamp.fire_timer(&mut host.env(4)), Fire::Nothing);
    assert_eq!(host.booked.len(), 2, "nothing due: nothing ran");
    assert!(lamp.fire_timer(&mut host.env(12)).ran());
    assert_eq!(
        host.booked[2..],
        [(SLOT, effects(true, None))],
        "off ran: its trigger is scheduled again at the commit"
    );
    assert_eq!(host.touched[3..], [4, 12].map(|ps| (SLOT, ps)));
}

#[test]
fn a_model_s_warnings_are_taken_in_order_and_are_end_work_until_taken() {
    let mut host = StandInHost::default();
    let mut lamp = model_lamp::<StandInHost>(&mut stand_in(&mut host, 0));
    assert!(!lamp.has_end_work(), "nothing since the last instant");
    assert_eq!(
        lamp_write(&mut *lamp, 0x8, 0, &mut stand_in(&mut host, 0)),
        Ok(())
    );
    lamp_write(&mut *lamp, 0x8, 1, &mut stand_in(&mut host, 0)).unwrap();
    assert!(lamp.has_end_work(), "warnings to stamp");
    quiet_slot(&mut *lamp);
    assert!(lamp.has_end_work(), "still, until the owner took them");
    let mut warnings = Vec::new();
    lamp.take_warnings(&mut warnings);
    assert_eq!(
        warnings,
        [ModelLampWarning::Note0, ModelLampWarning::Note1].map(Warning::from)
    );
    assert!(!lamp.has_end_work());
    lamp.take_warnings(&mut warnings);
    assert_eq!(warnings.len(), 2, "none since");
}

#[test]
fn a_model_s_reads_of_plain_storage_are_pure_and_list_nothing() {
    let mut host = StandInHost::default();
    let mut lamp = model_lamp::<StandInHost>(&mut stand_in(&mut host, 0));
    lamp_write(&mut *lamp, 0x0, 1, &mut stand_in(&mut host, 0)).unwrap();
    assert_eq!(lamp.changes().len(), 1, "lit changed: collected");
    quiet_slot(&mut *lamp);
    let read = lamp_read(&mut *lamp, 0x0, &mut stand_in(&mut host, 0));
    assert_eq!(
        read,
        Served {
            value: Ok(1),
            handled: false
        },
        "plain storage: a pure read"
    );
    assert_eq!(lamp.changes(), [], "no change");
    assert_eq!(lamp.peek(0x0, Size::Word, (Instant::ZERO, &[])), Some(1));
}

#[test]
fn a_model_s_handler_schedules_its_triggers_at_the_commit_and_has_no_check() {
    let mut host = StandInHost::default();
    let mut lamp = model_lamp::<StandInHost>(&mut stand_in(&mut host, 0));
    lamp_write(&mut *lamp, 0x4, 1, &mut stand_in(&mut host, 0)).unwrap();
    assert_eq!(
        (
            lamp::flashes(model_in::<LampModel, _>(&*lamp)),
            lamp.next_timer().is_some()
        ),
        (1, false),
        "the kick's effects: its triggers are scheduled at the commit (timelines.md \"Triggers on timelines\")"
    );
    quiet_slot(&mut *lamp);
    assert!(lamp.next_timer().is_some(), "scheduled");
    assert_eq!(
        lamp.access_check(None, Attrs::UNPRIVILEGED, true),
        Ok(()),
        "a model without a check"
    );
}

/// A `#[model]` model's handler hands the cache entries of the cells it wrote to its host, which flips them; a pure
/// read writes no cell and hands none (`EntrySink` of the host). A stand-in owner takes them and ignores them.
#[test]
fn a_model_s_handler_hands_the_readers_of_the_cells_it_wrote_to_its_host() {
    let mut host = Booking::default();
    let mut lamp = model_lamp::<Booking>(&mut host.env(0));
    let entry = crate::EntryIndex::Mastered(crate::MasteredIndex::of(5));
    for cell in 0..64 {
        lamp.register_entry(crate::CellId::new(cell), entry);
    }
    assert!(!lamp_read(&mut *lamp, 0x0, &mut host.env(1)).handled);
    assert!(host.flipped.is_empty(), "a pure read writes no cell");
    lamp_write(&mut *lamp, 0x4, 1, &mut host.env(2)).unwrap();
    assert!(host.flipped.contains(entry), "the kick wrote its register");

    let mut stand_in_host = StandInHost::default();
    let mut lamp = model_lamp::<StandInHost>(&mut stand_in(&mut stand_in_host, 0));
    for cell in 0..64 {
        lamp.register_entry(crate::CellId::new(cell), entry);
    }
    lamp_write(&mut *lamp, 0x0, 1, &mut stand_in(&mut stand_in_host, 0)).unwrap();
    assert_eq!(lamp.peek(0x0, Size::Word, (Instant::ZERO, &[])), Some(1));
}

#[test]
fn the_erased_restore_of_a_model_takes_a_state_of_the_instances_model_only() {
    let mut host = StandInHost::default();
    let mut lit = model_lamp::<StandInHost>(&mut stand_in(&mut host, 0));
    lamp_write(&mut *lit, 0x0, 1, &mut stand_in(&mut host, 0)).unwrap();
    let saved = lit.save_state();
    let mut lamp = model_lamp::<StandInHost>(&mut stand_in(&mut host, 0));
    let flips = &mut StandInHost::default();
    assert!(
        !lamp.restore_state(&mut Some(0_u32), Instant::ZERO, flips),
        "another type"
    );
    let mut state = lamp.decode_state(&saved).unwrap();
    assert!(lamp.restore_state(&mut *state, Instant::ZERO, flips));
    assert!(
        !lamp.restore_state(&mut *state, Instant::ZERO, flips),
        "taken"
    );
    assert_eq!(lamp.peek(0x0, Size::Word, (Instant::ZERO, &[])), Some(1));
}

use super::model::catch_up_tests::{DST, SRC, WriterModel, writer};

impl crate::Host for Granting {
    type Register<'a> = Self;
    type Bus<'a> = Self;
}

/// The deferred writer of the catch-up tests in [`SLOT`], started at 0 with `env` and after its first instant.
fn model_writer<H: crate::Host>(env: &mut Env<'_, H::Bus<'_>>) -> Box<dyn crate::Instance<H>> {
    use crate::model::Description;
    let mut slot =
        crate::instance_of::<WriterModel, H>(SLOT.row(), writer::Writer::default().create());
    slot.start(env);
    quiet_slot(&mut *slot);
    slot
}

/// A word write of `value` at `offset` of the deferred writer of the catch-up tests in `slot`, at the time of `env`.
fn writer_write<H: crate::Host>(
    slot: &mut dyn crate::Instance<H>,
    offset: u32,
    value: u32,
    env: &mut Env<'_, H::Bus<'_>>,
) -> Result<(), BusError> {
    let access = Mmio::new(offset, Size::Word, env.now);
    slot.write(model_at::<WriterModel>(offset), access, value, env)
}

/// The deferral field of the deferred writer of the catch-up tests in `slot`.
fn writer_deferral<H: crate::Host>(slot: &dyn crate::Instance<H>) -> &Deferral {
    writer::deferral(model_in::<WriterModel, _>(slot))
}

#[test]
fn a_model_writer_s_ranges_are_decided_after_the_handler_that_changed_them() {
    let mut host = Granting::default();
    let mut m = model_writer::<Granting>(&mut host.env(0));
    assert_eq!(host.decided, [0], "the new field");
    writer_write(&mut *m, 0x0, 1, &mut host.env(5)).unwrap();
    assert_eq!(host.decided, [0, 2], "after the write");
    assert!(writer_deferral(&*m).granted(DST, 4, true));
    assert!(!writer_deferral(&*m).granted(SRC, 4, false), "refused");
    assert_eq!(m.changes().len(), 1, "deferring went high with the grant");
    quiet_slot(&mut *m);
    writer_write(&mut *m, 0x4, 0, &mut host.env(6)).unwrap();
    assert_eq!(
        host.decided,
        [0, 2],
        "unchanged ranges are not decided again"
    );
    let mut counting = Counting::default();
    let mut refused = model_writer::<Counting>(&mut counting.env());
    writer_write(&mut *refused, 0x0, 1, &mut counting.env()).unwrap();
    assert!(
        !writer_deferral(&*refused).any_granted(),
        "a host without dynamic layers refuses every range"
    );
    let mut lent = StandInHost {
        deferral: true,
        ..StandInHost::default()
    };
    let mut granted = model_writer::<StandInHost>(&mut stand_in(&mut lent, 0));
    writer_write(&mut *granted, 0x0, 1, &mut stand_in(&mut lent, 0)).unwrap();
    assert!(
        writer_deferral(&*granted).granted(SRC, 4, false),
        "a stand-in host with deferral grants every range"
    );
}

/// The deferred writer of the catch-up tests with its ranges covered at 5 ps.
fn covering_model_writer(host: &mut Granting) -> Box<dyn crate::Instance<Granting>> {
    let mut m = model_writer::<Granting>(&mut host.env(0));
    writer_write(&mut *m, 0x0, 1, &mut host.env(5)).unwrap();
    quiet_slot(&mut *m);
    m
}

#[test]
fn a_model_writer_s_light_catch_up_runs_the_writer_and_books_nothing() {
    let mut host = Granting::default();
    let mut m = covering_model_writer(&mut host);
    let booked = (host.touched.clone(), host.booked.len());
    m.catch_up(false, &mut host.env(9));
    assert_eq!(
        writer::caught(model_in::<WriterModel, _>(&*m)),
        [(9, false)]
    );
    assert_eq!(
        (host.touched.clone(), host.booked.len()),
        booked,
        "no handler: nothing booked"
    );
    let accesses = host.host.bus.accesses();
    assert_eq!(accesses.len(), 2, "the catch-up's read and write");
    assert_eq!(accesses[1].3, Some(1), "written through the bus");
    assert!(
        m.changes().is_empty() && m.next_timer().is_none(),
        "nothing collected"
    );
    assert!(writer_deferral(&*m).any_granted(), "still covering");
}

/// A light catch-up collects nothing, but its operation hands the readers of the cells it wrote to its host before
/// it returns (tracked.rs), so a cache entry that read one goes at once.
#[test]
fn a_model_writer_s_light_catch_up_hands_the_flips_to_its_host() {
    let mut host = Granting::default();
    let mut m = covering_model_writer(&mut host);
    let entry = crate::EntryIndex::Mastered(crate::MasteredIndex::of(5));
    for cell in 0..64 {
        m.register_entry(crate::CellId::new(cell), entry);
    }
    host.flipped.clear();
    m.catch_up(false, &mut host.env(9));
    assert_eq!(
        writer::caught(model_in::<WriterModel, _>(&*m)),
        [(9, false)]
    );
    assert!(host.flipped.contains(entry), "handed in the catch-up");
}

#[test]
fn a_model_writer_s_exact_catch_up_is_a_handler_whose_effects_are_collected() {
    let mut host = Granting::default();
    let mut m = covering_model_writer(&mut host);
    m.catch_up(true, &mut host.env(9));
    assert_eq!(writer::caught(model_in::<WriterModel, _>(&*m)), [(9, true)]);
    assert!(
        writer_deferral(&*m).covered().is_empty(),
        "an exact writer covers nothing"
    );
    assert_eq!(host.decided, [0, 2, 0], "the uncovered ranges decided");
    assert_eq!(host.touched, [0, 5, 9], "start, the write, the catch-up");
    assert_eq!(
        host.booked.last(),
        Some(&crate::HandlerEffects {
            outputs: true,
            timer: None,
        }),
        "booked with its effects: the exact timer is scheduled at the commit (timelines.md \"Triggers on timelines\")"
    );
    assert_eq!(m.changes().len(), 1, "deferring went low");
    quiet_slot(&mut *m);
    assert_eq!(
        m.next_timer(),
        Some((Instant::from_ps(10), key_of(1, false))),
        "the trigger of the recorded `exact`; no reaction takes the bus, so the model is no bus master \
         (`ModelDef::BUS_MASTER`)"
    );
    assert!(m.fire_timer(&mut host.env(10)).ran());
    assert_eq!(
        writer::caught(model_in::<WriterModel, _>(&*m)),
        [(9, true), (10, false)],
        "the exact timer"
    );
}

/// The tracked `#[model]` lamp of row [`SLOT`] with one test memo of its `blinks` cell, computed.
fn blinks_memo() -> Tracked<model::Placed<LampModel>> {
    use crate::model::Description;
    let lamp = model::Placed(lamp::Lamp::default().create());
    let mut tracked = Tracked::new(SLOT.row(), lamp, 0);
    tracked.test_memos(1);
    tracked.evaluate(Instant::ZERO, 0, |m| lamp::blinks(&m.0));
    assert!(!tracked.is_red(Instant::ZERO, 0));
    tracked
}

/// Nested operations (a handler's bus access into another instance): a write in the inner instance's operation
/// marks the inner instance's readers red and none of the outer one's, although both instances number their cells
/// alike.
#[test]
fn a_write_in_a_nested_operation_marks_only_the_inner_model_s_readers_red() {
    let (mut outer, mut inner) = (blinks_memo(), blinks_memo());
    outer.with_operation(Instant::ZERO, |_, _| {
        inner.with_operation(Instant::ZERO, |m, _| lamp::blink(&mut m.0));
    });
    assert!(
        inner.is_red(Instant::ZERO, 0),
        "the inner instance's reader"
    );
    assert!(
        !outer.is_red(Instant::ZERO, 0),
        "no reader of the outer instance"
    );
}

/// A walk's frame open while another section runs inside it (a memo of a model) records none of that section's
/// reads: they go to the section's own operation.
#[test]
fn a_walk_frame_records_none_of_the_reads_of_a_model_s_memo_inside_it() {
    use crate::model::Description;
    let lamp = model::Placed(lamp::Lamp::default().create());
    let mut tracked = Tracked::new(SLOT.row(), lamp, 0);
    tracked.test_memos(1);
    let mut reads = Vec::new();
    crate::route_walk(&mut reads, || {
        tracked.evaluate(Instant::ZERO, 0, |m| lamp::blinks(&m.0));
    });
    assert_eq!(reads, [], "the memo's read is its own operation's");
    assert!(!tracked.is_red(Instant::ZERO, 0));
}
