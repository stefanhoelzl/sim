//! Red-green memoization of an instance: its value outputs and its read methods are memos, computed again only
//! after a cell they read was written (an equal result is no change), or on every read where the result depends
//! on the access or the read action writes or pushes; a read action that warns keeps its warnings with its memo
//! and reports them at every read. The rules run on the `#[model]` meter in an [`InstanceOf`], with the guard of
//! `cells-in-place` (peripheral-model.md "Invariants not enforced by types"): a restore marks every cell written.
#![expect(
    clippy::disallowed_types,
    reason = "test probe: counts how often the framework computes a memo (a test model)"
)]

use std::cell::Cell;

use super::*;
use crate::{GreenView, ReadMemos};

/// How often the framework computed each memo of a meter (interior mutability: counting changes no cell).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Calls {
    first: Cell<u32>,
    second: Cell<u32>,
    rising: Cell<u32>,
    show: Cell<u32>,
    pop: Cell<u32>,
    time: Cell<u32>,
    attrs: Cell<u32>,
    master: Cell<u32>,
    size: Cell<u32>,
    lanes: Cell<u32>,
    field_lanes: Cell<u32>,
    field_size: Cell<u32>,
    channel: [Cell<u32>; 2],
}

fn count(calls: &Cell<u32>) {
    calls.set(calls.get() + 1);
}

// ---- the meter --------------------------------------------------------------------------------------------------

/// The meter's registers, each served by a method of it: `GATE.ON` plain storage; `LATCH.V` a read-clear bit.
macro_rules! meter_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            VALUE @ 0x0 reset 0x0 { V @ 0:32 rw; }
            GATE @ 0x4 reset 0x0 { ON @ 0 rw; }
            POP @ 0x8 reset 0x0 { V @ 0:32 rw; }
            MODE @ 0xC reset 0x0 { V @ 0:2 rw; }
            TIME @ 0x10 reset 0x0 { V @ 0:32 rw; }
            ATTRS @ 0x14 reset 0x0 { V @ 0:32 rw; }
            SIZE @ 0x18 reset 0x0 { V @ 0:32 rw; }
            MASTER @ 0x1C reset 0x0 { V @ 0:32 rw; }
            RESET @ 0x20 reset 0x0 { V @ 0:2 rw; }
            RISE @ 0x24 reset 0x0 { V @ 0:32 rw; }
            LATCH @ 0x28 reset 0x0 { V @ 0 rw + rc; }
            LANES @ 0x2C reset 0x0 { V @ 0:32 rw; }
            FSIZE @ 0x30 reset 0x0 { BYTES @ 0:32 rw; }
            CH[2] @ 0x34 reset 0x0 { V @ 0:32 rw; }
            FLANES @ 0x3C reset 0x0 { WORD @ 0 rw; }
        } }
    };
}

/// `first` is `value`'s bit 0 while `GATE.ON` is set (it reads `value` only then), `second` is `value`'s bit 0, and
/// `rising` rises at the instant `RISE` last stored (never while it is 0). `VALUE` reads `value` through a `&self`
/// method; `POP` reads it through a `&mut self` method that, by `mode`, writes nothing (0), writes `popped` (from its
/// second pop on, an equal value; 1), warns (2), or pushes on `pulse` (3). `TIME` reads the time as the root clock's
/// count, a timeline; `ATTRS`, `MASTER`, `SIZE`, and `LANES` read that part of the request. `CH[n]` stores its own
/// cell and shows it through a `&self` read method of the array. A write of 1 to `RESET` resets the meter, a write of
/// 2 resets it but keeps `value`. Unprivileged software reaches no register but `MODE`, unless `GATE.ON` is set.
#[sim_regs_macro::model(regs = meter_regs, check = Model::check)]
mod meter {
    use super::{Calls, count};
    use crate::model::Effects;
    use crate::regs::{AccessDir, RegId};
    use crate::time::{Clock, Step, Timeline, TimelineExt};
    use crate::{Attrs, BusError, FieldRead, FieldWrite, Instant, Level, State, Stream};
    use sim_regs_macro::{ModelWarning, ResetKind};

    /// The warnings of the meter: the parity of a popped value (mode 2).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum MeterWarning {
        /// An even value.
        Even,
        /// An odd value.
        Odd,
    }

    /// The meter's reset kinds: a write of 1 to `RESET` resets everything, a write of 2 keeps `value`.
    #[derive(ResetKind)]
    #[expect(
        unreachable_pub,
        reason = "the kind of the generated `pub` reset of `Model` (model.md \"Reset\"), here of a model private to \
                  its test"
    )]
    pub enum Reset {
        /// Everything.
        Full,
        /// All but `value`.
        Keep,
    }

    /// The meter's description.
    pub struct Meter {}

    struct Model {
        pub pulse: Stream<()>,
        #[survives(Keep)]
        value: State<u32>,
        mode: State<u32>,
        popped: State<u32>,
        rise: State<u64>,
        ch0: State<u32>,
        ch1: State<u32>,
        calls: State<Calls>,
    }

    impl Model {
        /// The window's access rule.
        fn check(&self, reg: Option<RegId>, attrs: Attrs, _dir: AccessDir) -> Result<(), BusError> {
            let open = reg.is_some_and(|r| r.offset == 0xC);
            if attrs.is_privileged() || open || *self.gate.on {
                Ok(())
            } else {
                Err(BusError::Denied)
            }
        }

        /// `value`'s bit 0 while `GATE.ON` is set.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn first(&self) -> Level {
            count(&self.calls.first);
            Level::from(*self.gate.on && *self.value & 1 == 1)
        }

        /// `value`'s bit 0.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn second(&self) -> Level {
            count(&self.calls.second);
            Level::from(*self.value & 1 == 1)
        }

        /// Low, then high from the instant `RISE` stored on.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn rising(&self) -> impl Timeline<Value = Level> {
            count(&self.calls.rising);
            let low = Step::now(Level::Low);
            match *self.rise {
                0 => low.left(),
                at => low.then_at(Instant::from_ps(at), Level::High).right(),
            }
        }

        /// The root clock: its count is the time in ps.
        #[continuous]
        fn root(&self) -> Clock {
            Clock::root()
        }

        #[write(VALUE.V)]
        fn set_value(&mut self, req: FieldWrite<MeterValue, u32>) {
            *self.value = req.written();
        }

        #[read(VALUE)]
        fn show(&self) -> u32 {
            count(&self.calls.show);
            *self.value
        }

        #[write(MODE.V)]
        fn set_mode(&mut self, req: FieldWrite<MeterMode, u8>) {
            *self.mode = u32::from(req.written());
        }

        #[read(POP)]
        fn pop(&mut self, fx: &mut Effects) -> u32 {
            count(&self.calls.pop);
            match *self.mode {
                1 => *self.popped = self.popped.max(4),
                2 => fx.warn(if *self.value & 1 == 1 {
                    MeterWarning::Odd
                } else {
                    MeterWarning::Even
                }),
                3 => self.pulse.push(()),
                _ => {}
            }
            *self.value
        }

        #[read(TIME)]
        fn time(&self) -> impl Timeline<Value = u32> {
            count(&self.calls.time);
            self.root()
                .map(|ps: u64| u32::try_from(ps).unwrap_or(u32::MAX))
        }

        #[read(ATTRS)]
        fn attrs(&self, req: MeterAttrsRequest) -> u32 {
            count(&self.calls.attrs);
            u32::from(req.attrs().is_privileged())
        }

        #[read(MASTER)]
        fn master(&self, req: MeterMasterRequest) -> u32 {
            count(&self.calls.master);
            u32::try_from(req.master().index()).unwrap_or(u32::MAX)
        }

        #[read(SIZE)]
        fn size(&self, req: MeterSizeRequest) -> u32 {
            count(&self.calls.size);
            req.size().bytes()
        }

        #[read(LANES)]
        fn lanes(&self, req: MeterLanesRequest) -> u32 {
            count(&self.calls.lanes);
            req.lanes()
        }

        #[read(FLANES.WORD)]
        fn field_lanes(&self, req: FieldRead<MeterFlanes>) -> bool {
            count(&self.calls.field_lanes);
            req.lanes() == u32::MAX
        }

        #[read(FSIZE.BYTES)]
        fn field_size(&self, req: FieldRead<MeterFsize>) -> u32 {
            count(&self.calls.field_size);
            req.size().bytes()
        }

        #[read(CH[n])]
        fn channel(&self, n: usize) -> u32 {
            count(&self.calls.channel[n]);
            if n == 0 { *self.ch0 } else { *self.ch1 }
        }

        #[write(CH[n].V)]
        fn set_channel(&mut self, req: FieldWrite<MeterCh, u32>, n: usize) {
            let v = req.written();
            if n == 0 {
                *self.ch0 = v;
            } else {
                *self.ch1 = v;
            }
        }

        #[write(RESET.V)]
        fn reset_written(&mut self, req: FieldWrite<MeterReset, u8>) {
            self.reset(if req.written() == 1 {
                Reset::Full
            } else {
                Reset::Keep
            });
        }

        #[write(RISE.V)]
        fn set_rise(&mut self, req: FieldWrite<MeterRise, u32>) {
            *self.rise = u64::from(req.written());
        }
    }

    /// How often the framework computed each memo.
    pub(super) fn calls(model: &Model) -> &Calls {
        &model.calls
    }

    /// The items pushed on `pulse`.
    pub(super) fn pulses(model: &Model) -> u64 {
        model.pulse.count()
    }
}

use meter::MeterWarning;

/// The model of the meter.
type MeterModel = <meter::Meter as crate::model::Description>::Model;

/// A word write of `value` at `offset` of the `#[model]` model `M` in `slot`, at the time of `env`.
fn word_write<M: crate::model::ModelDef, H: crate::Host>(
    slot: &mut dyn crate::Instance<H>,
    offset: u32,
    value: u32,
    env: &mut Env<'_, H::Bus<'_>>,
) -> Result<(), BusError> {
    let access = Mmio::new(offset, Size::Word, env.now);
    slot.write(model_at::<M>(offset), access, value, env)
}

/// A word read at `offset` of the `#[model]` model `M` in `slot`, at the time of `env`.
fn word_read<M: crate::model::ModelDef, H: crate::Host>(
    slot: &mut dyn crate::Instance<H>,
    offset: u32,
    env: &mut Env<'_, H::Bus<'_>>,
) -> Served {
    let access = Mmio::new(offset, Size::Word, env.now);
    slot.read(model_at::<M>(offset), access, env)
}

/// The storage index of the meter's register at `offset`.
fn index(offset: u32) -> usize {
    model_at::<MeterModel>(offset).index()
}

/// The flat port of a single value output of the meter.
fn port<V>(output: ModelOutput<MeterModel, V>) -> usize {
    usize::from(output.output)
}

/// How often the framework computed `calls` of the meter in `slot`.
fn calls_in<H: crate::Host>(
    slot: &dyn crate::Instance<H>,
    calls: impl Fn(&Calls) -> &Cell<u32>,
) -> u32 {
    calls(meter::calls(model_in::<MeterModel, _>(slot))).get()
}

/// A meter in [`SLOT`] with its owner's stand-in host, the time of its next handler, and a sink of its flips.
struct Rig {
    slot: Box<dyn crate::Instance<StandInHost>>,
    host: StandInHost,
    flips: StandInHost,
    now: u64,
}

impl Rig {
    /// A meter as created, every output consumed, not started.
    fn unstarted() -> Self {
        use crate::model::Description;
        let model = meter::Meter::default().create();
        Self {
            slot: crate::instance_of::<MeterModel, StandInHost>(SLOT.row(), model),
            host: StandInHost::default(),
            flips: StandInHost::default(),
            now: 0,
        }
    }

    /// The meter after its first instant at 0, every output consumed.
    fn new() -> Self {
        Self::unstarted().started()
    }

    /// The meter started and after its first instant.
    fn started(mut self) -> Self {
        self.slot.start(&mut stand_in(&mut self.host, self.now));
        self.quiet();
        self
    }

    fn write(&mut self, offset: u32, value: u32) -> Result<(), BusError> {
        let env = &mut stand_in(&mut self.host, self.now);
        word_write::<MeterModel, _>(&mut *self.slot, offset, value, env)
    }

    fn read(&mut self, offset: u32) -> Served {
        word_read::<MeterModel, _>(
            &mut *self.slot,
            offset,
            &mut stand_in(&mut self.host, self.now),
        )
    }

    fn fire(&mut self) -> Fire {
        self.slot
            .fire_timer(&mut stand_in(&mut self.host, self.now))
    }

    /// The commit phase, the quiet point, and the end of the instant, as the owner runs them after a handler.
    fn quiet(&mut self) {
        let _ = self.slot.commit(&mut self.flips);
        let _ = self.slot.commit_clocks(&mut |_, _| {}, &mut self.flips);
        self.slot.end_instant(&mut self.flips);
    }

    fn calls(&self, calls: impl Fn(&Calls) -> &Cell<u32>) -> u32 {
        calls_in(&*self.slot, calls)
    }

    /// The ports of the meter's changes listed in the instant.
    fn changed(&self) -> Vec<usize> {
        self.slot.changes().iter().map(|s| s.port()).collect()
    }

    /// The delivered value of `output`.
    fn delivered<V: crate::model::OutputItem>(
        &self,
        output: ModelOutput<MeterModel, V>,
    ) -> Option<&V> {
        (&*self.slot as &dyn std::any::Any)
            .downcast_ref::<InstanceOf<MeterModel>>()
            .expect("an instance of the meter")
            .output(output)
    }
}

/// `cells-in-place` (peripheral-model.md "Invariants not enforced by types"): a restore writes each cell in place
/// and marks every cell written, so every memo goes red: each consumed output and the read method of `VALUE` are
/// computed again, though the restored state equals the state before.
#[test]
fn a_restore_marks_every_cell_written_and_every_memo_red() {
    let mut m = Rig::new();
    m.write(0x0, 1).unwrap();
    assert_eq!(m.read(0x0).value, Ok(1));
    m.quiet();
    let before = [m.calls(|c| &c.first), m.calls(|c| &c.second)];
    let shown = m.calls(|c| &c.show);
    assert_eq!(m.read(0x0).value, Ok(1));
    assert_eq!(m.calls(|c| &c.show), shown, "green before the restore");
    let bytes = m.slot.save_state();
    let saved = &mut *m.slot.decode_state(&bytes).expect("the bytes read back");
    let _ = m
        .slot
        .restore_state(saved, Instant::from_ps(m.now), &mut m.flips);
    let after = [m.calls(|c| &c.first), m.calls(|c| &c.second)];
    assert_eq!(after, before.map(|calls| calls + 1), "every output red");
    assert_eq!(m.read(0x0).value, Ok(1));
    assert_eq!(
        m.calls(|c| &c.show),
        shown + 1,
        "the read method's memo red"
    );
}

#[test]
fn an_output_that_read_no_written_cell_is_not_evaluated_again() {
    let mut m = Rig::new();
    assert_eq!((m.calls(|c| &c.first), m.calls(|c| &c.second)), (1, 1));
    m.write(0xC, 1).unwrap();
    assert_eq!(
        (m.calls(|c| &c.first), m.calls(|c| &c.second)),
        (1, 1),
        "`mode` is read by neither `first` nor `second`"
    );
    m.write(0x0, 1).unwrap();
    assert_eq!(
        (m.calls(|c| &c.first), m.calls(|c| &c.second)),
        (1, 2),
        "`first` read only `GATE.ON`"
    );
    assert_eq!(m.changed(), [port(MeterModel::__output_second())]);
}

/// A memo turns direct after a streak of red epochs: each refresh of the instance (one per handler) is a refresh
/// epoch. `second` is red in 4 epochs in a row (a write of `value` before each), so it turns direct: a later
/// refresh calls it again though it read no written cell. A write of `mode` first is a gap: `second` is green in it.
#[test]
fn an_output_red_in_four_refreshes_in_a_row_turns_direct() {
    let mut m = Rig::new();
    m.write(0xC, 2).unwrap();
    for v in 2..6 {
        m.write(0x0, v).unwrap();
    }
    assert_eq!(m.calls(|c| &c.second), 5, "the start and 4 writes");
    m.write(0xC, 0).unwrap();
    assert_eq!(m.calls(|c| &c.second), 6, "direct: called again");
}

/// The counter-case: a gap epoch (a refresh in which `second` is green) between its red epochs starts the streak
/// again, so it stays memoized.
#[test]
fn a_gap_epoch_keeps_an_output_memoized() {
    let mut m = Rig::new();
    m.write(0xC, 2).unwrap();
    for v in 2..5 {
        m.write(0x0, v).unwrap();
    }
    m.write(0xC, 0).unwrap();
    assert_eq!(
        m.calls(|c| &c.second),
        4,
        "the start and 3 writes; green in the gap"
    );
    m.write(0x0, 5).unwrap();
    m.write(0xC, 2).unwrap();
    assert_eq!(
        m.calls(|c| &c.second),
        5,
        "one red epoch after the gap: still memoized"
    );
}

#[test]
fn an_equal_recompute_is_no_change_and_ends_no_block() {
    use crate::model::Description;
    let mut host = Booking::default();
    let model = meter::Meter::default().create();
    let mut m = crate::instance_of::<MeterModel, Booking>(SLOT.row(), model);
    m.start(&mut host.env(0));
    // The quiet point commits the anchor of `root` (timelines.md "Anchors and continuation"): it is not red at the
    // write.
    quiet_slot(&mut *m);
    word_write::<MeterModel, _>(&mut *m, 0x0, 2, &mut host.env(5)).unwrap();
    assert_eq!(calls_in(&*m, |c| &c.second), 2, "evaluated again");
    assert!(m.changes().is_empty(), "bit 0 is still 0: no change");
    let (_, effects) = host.booked.last().copied().unwrap();
    assert!(!effects.outputs, "no output ends the block");
}

#[test]
fn an_unconsumed_output_is_never_computed() {
    let mut m = Rig::unstarted();
    let second = port(MeterModel::__output_second());
    m.slot.consume(&mut |port| port == second);
    let mut m = m.started();
    m.write(0x4, 1).unwrap();
    m.write(0x0, 1).unwrap();
    assert_eq!((m.calls(|c| &c.first), m.calls(|c| &c.second)), (0, 2));
}

/// `second` registers as a reader of `value` at the start, `first` only after `GATE.ON` is set: their changes still
/// come out in port order.
#[test]
fn two_red_outputs_registered_in_reverse_order_come_out_in_port_order() {
    let mut m = Rig::new();
    m.write(0x4, 1).unwrap();
    m.quiet();
    m.write(0x0, 1).unwrap();
    assert_eq!(
        m.changed(),
        [
            port(MeterModel::__output_first()),
            port(MeterModel::__output_second())
        ]
    );
}

/// A recompute of a timeline output places its next change; a green one, and an equal recompute, keep the point.
#[test]
fn a_timeline_output_s_next_change_is_placed_by_a_recompute_and_kept_by_an_equal_one() {
    let mut m = Rig::new();
    assert_eq!((m.calls(|c| &c.rising), m.slot.next_timer()), (1, None));
    m.write(0x24, 10).unwrap();
    let placed = m.slot.next_timer().map(|(t, _)| t);
    assert_eq!(placed, Some(Instant::from_ps(10)));
    m.quiet();
    m.write(0x0, 1).unwrap();
    m.quiet();
    assert_eq!(m.calls(|c| &c.rising), 2, "green while `value` changes");
    m.write(0x24, 10).unwrap();
    assert_eq!(m.calls(|c| &c.rising), 3, "the write of an equal value");
    assert_eq!(
        m.slot.next_timer().map(|(t, _)| t),
        placed,
        "the same point stays"
    );
    m.quiet();
    m.now = 10;
    assert_eq!(m.fire(), Fire::Framework);
    let rising = MeterModel::__output_rising();
    assert_eq!(m.changed(), [port(rising)]);
    assert_eq!(
        m.calls(|c| &c.rising),
        4,
        "evaluated once: its memo expired at the change, and the evaluation places the next one"
    );
    m.quiet();
    assert_eq!(m.delivered(rising), Some(&Level::High));
}

#[test]
fn a_green_shared_read_method_is_not_called_on_a_generic_or_a_routed_access() {
    let mut m = Rig::new();
    let route = RouteAccess {
        offset: 0x0,
        at: model_at::<MeterModel>(0x0),
    };
    let routed = |m: &mut Rig| {
        let access = Mmio::new(0x0, Size::Word, Instant::from_ps(m.now));
        m.slot.routed_read(&route, access, &mut m.host)
    };
    assert_eq!(m.read(0x0).value, Ok(0));
    assert_eq!(m.read(0x0).value, Ok(0));
    assert_eq!(routed(&mut m).value, Ok(0));
    assert_eq!(m.calls(|c| &c.show), 1);
    m.write(0x0, 7).unwrap();
    assert_eq!(routed(&mut m).value, Ok(7));
    assert_eq!(m.read(0x0).value, Ok(7));
    assert_eq!(m.calls(|c| &c.show), 2);
}

/// Writes `value` with 1 to `epochs` and reads it `reads` times after each write: how often `show` ran.
fn show_calls(epochs: u32, reads: u32) -> u32 {
    let mut m = Rig::new();
    for v in 1..=epochs {
        m.write(0x0, v).unwrap();
        for _ in 0..reads {
            assert_eq!(m.read(0x0).value, Ok(v));
        }
    }
    m.calls(|c| &c.show)
}

/// A read method's memo has no red streak: red at every read (one read per change) or read green once or more
/// between its changes, in however many refresh epochs in a row, it stays memoized: one call per change.
#[test]
fn a_read_method_memo_red_at_every_read_stays_memoized() {
    let epochs = 3 * u32::from(crate::track::RED_STREAK);
    for reads in [1, 2, 4] {
        assert_eq!(
            show_calls(epochs, reads),
            epochs,
            "{reads} reads per change"
        );
    }
}

/// The register table of the meter, read without memos (outside an instance).
fn table() -> crate::MappedMemory<MeterModel> {
    <MeterModel as crate::model::ModelDef>::REGISTERS.expect("a register table")
}

#[test]
fn a_shared_read_method_read_without_memos_is_called_on_every_read() {
    use crate::model::Description;
    let mut model = meter::Meter::default().create();
    let mmio = Mmio::new(0x0, Size::Word, Instant::ZERO);
    let at = model_at::<MeterModel>(0x0);
    assert_eq!(
        (table().read_pure)(&model, at, mmio, &mut ReadMemos::off()),
        Some(Ok(0))
    );
    let mut warnings = Vec::new();
    let fx = &mut crate::model::Effects::new(&mut warnings);
    assert_eq!(
        (table().read)(&mut model, at, mmio, &mut ReadMemos::off(), fx),
        Ok(0)
    );
    assert_eq!(meter::calls(&model).show.get(), 2);
}

#[test]
fn a_mut_read_method_that_wrote_nothing_is_not_called_again_until_a_cell_it_read_changes() {
    let mut m = Rig::new();
    let first = m.read(0x8);
    assert_eq!((first.value, first.handled), (Ok(0), true));
    let again = m.read(0x8);
    assert_eq!(
        (again.value, again.handled),
        (Ok(0), false),
        "pure: its memo"
    );
    assert_eq!(m.calls(|c| &c.pop), 1);
    m.write(0x0, 3).unwrap();
    assert_eq!(m.read(0x8).value, Ok(3));
    assert_eq!(m.calls(|c| &c.pop), 2);
}

/// `light-catch-up`'s sibling rule for reads: a write of an equal value and a push each count as a write,
/// so the read method runs on every read and none of its effects is lost.
#[test]
fn mut_read_methods_that_write_an_equal_value_or_push_are_called_on_every_read() {
    for mode in [1, 3] {
        let mut m = Rig::new();
        m.write(0xC, mode).unwrap();
        assert!(m.read(0x8).handled, "mode {mode}");
        m.write(0x0, 1).unwrap();
        assert!(m.read(0x8).handled, "mode {mode}");
        assert!(m.read(0x8).handled, "mode {mode}");
        assert_eq!(m.calls(|c| &c.pop), 3, "mode {mode}");
        let pushed = meter::pulses(model_in::<MeterModel, _>(&*m.slot));
        assert_eq!(pushed, if mode == 3 { 3 } else { 0 }, "every push");
    }
}

/// The warnings the meter raised since they were last taken.
fn taken(m: &mut Rig) -> Vec<Warning> {
    let mut warnings = Vec::new();
    m.slot.take_warnings(&mut warnings);
    warnings
}

/// A `&mut` read method that only warns (`fx.warn`) wrote nothing, so it stays memoized, and it warns at every
/// read: a green read reports the warnings of its memo's evaluation again, in order, and takes the slow path, as it
/// has effects.
#[test]
fn a_mut_read_method_that_warns_warns_at_every_read() {
    let mut m = Rig::new();
    m.write(0xC, 2).unwrap();
    assert!(m.read(0x8).handled);
    assert!(m.read(0x8).handled, "green, but not pure: it warns");
    m.write(0x0, 1).unwrap();
    assert!(m.read(0x8).handled);
    assert!(m.read(0x8).handled);
    assert_eq!(
        m.calls(|c| &c.pop),
        2,
        "memoized: called at its red reads only"
    );
    let [even, odd] = [MeterWarning::Even, MeterWarning::Odd].map(Warning::from);
    assert_eq!(
        taken(&mut m),
        [even, even, odd, odd],
        "every read, in order"
    );
}

/// A `&mut` read method that warned and then wrote nothing and warned nothing at its next evaluation keeps no warning:
/// its green reads are pure again and warn nothing.
#[test]
fn a_mut_read_method_that_stopped_warning_is_pure_while_green() {
    let mut m = Rig::new();
    m.write(0xC, 2).unwrap();
    assert!(m.read(0x8).handled);
    m.write(0xC, 0).unwrap();
    assert!(m.read(0x8).handled, "red: its mode changed");
    let again = m.read(0x8);
    assert_eq!(
        (again.value, again.handled),
        (Ok(0), false),
        "pure: its memo"
    );
    assert_eq!(m.calls(|c| &c.pop), 2);
    assert_eq!(taken(&mut m), [Warning::from(MeterWarning::Even)]);
}

/// A `&mut` read method that writes at every read turns direct at its `RED_STREAK`-th read and is still called at every
/// read, whether direct or recording again on its way back.
#[test]
fn a_mut_read_method_direct_for_its_writes_is_called_on_every_read() {
    let mut m = Rig::new();
    m.write(0xC, 1).unwrap();
    let reads = 4 * u32::from(crate::track::RED_STREAK);
    for _ in 0..reads {
        assert!(m.read(0x8).handled);
    }
    assert_eq!(m.calls(|c| &c.pop), reads);
}

/// How often the method of the meter's register at `offset` runs over two reads of a fresh meter, with what they
/// answer.
fn meter_calls_over_two_reads(
    offset: u32,
    calls: impl Fn(&Calls) -> &Cell<u32>,
) -> (u32, [Response; 2]) {
    let mut m = Rig::new();
    let values = [(); 2].map(|()| m.read(offset).value);
    (m.calls(calls), values)
}

/// A read method that returns a timeline (the root clock's count) is a memo with the expiry of the timeline's
/// value, its next change: two reads in one instant compute it once.
#[test]
fn a_read_method_that_reads_the_time_is_green_until_its_next_change() {
    assert_eq!(meter_calls_over_two_reads(0x10, |c| &c.time).0, 1);
}

#[test]
fn the_attributes_make_a_read_method_unmemoizable() {
    assert_eq!(meter_calls_over_two_reads(0x14, |c| &c.attrs).0, 2);
}

#[test]
fn the_master_port_makes_a_read_method_unmemoizable() {
    assert_eq!(meter_calls_over_two_reads(0x1C, |c| &c.master).0, 2);
}

#[test]
fn the_size_makes_a_read_method_unmemoizable() {
    assert_eq!(meter_calls_over_two_reads(0x18, |c| &c.size).0, 2);
}

#[test]
fn the_lanes_make_a_read_method_unmemoizable() {
    assert_eq!(
        meter_calls_over_two_reads(0x2C, |c| &c.lanes),
        (2, [Ok(u32::MAX), Ok(u32::MAX)])
    );
}

/// A field read method's request is recorded as the register's is: its lanes and its size each make the method
/// unmemoizable.
#[test]
fn field_request_lanes_make_a_memo_unmemoizable() {
    assert_eq!(
        meter_calls_over_two_reads(0x3C, |c| &c.field_lanes),
        (2, [Ok(1), Ok(1)])
    );
    assert_eq!(
        meter_calls_over_two_reads(0x30, |c| &c.field_size),
        (2, [Ok(4), Ok(4)])
    );
}

/// The read method of a register array is memoized per element: each element answers its own value, and a write
/// of one element turns only its memo red.
#[test]
fn an_array_read_method_is_memoized_per_element() {
    let mut m = Rig::new();
    m.write(0x34, 5).unwrap();
    m.write(0x38, 6).unwrap();
    let values = [0x34, 0x38, 0x34, 0x38].map(|offset| m.read(offset).value);
    assert_eq!(values, [Ok(5), Ok(6), Ok(5), Ok(6)]);
    let per_element = |m: &Rig| [0, 1].map(|n| m.calls(|c| &c.channel[n]));
    assert_eq!(per_element(&m), [1, 1]);
    m.write(0x34, 7).unwrap();
    let values = [0x34, 0x38].map(|offset| m.read(offset).value);
    assert_eq!(values, [Ok(7), Ok(6)]);
    assert_eq!(per_element(&m), [2, 1], "element 1 still green");
}

/// A reset writes the reset values through the tracked path (model.md "Reset"), so every memo that reads a reset
/// cell goes red and the consumed outputs show the reset values; a reset of the kind `value` survives keeps it.
#[test]
fn a_reset_turns_the_memos_that_read_a_reset_cell_red() {
    for (reset, kept) in [(1, Level::Low), (2, Level::High)] {
        let mut m = Rig::new();
        m.write(0x0, 1).unwrap();
        assert_eq!(m.read(0x0).value, Ok(1));
        m.quiet();
        m.write(0x20, reset).unwrap();
        assert_eq!(
            m.calls(|c| &c.second),
            1,
            "the reset counts: evaluated once"
        );
        m.quiet();
        assert_eq!(m.delivered(MeterModel::__output_second()), Some(&kept));
        let expected = u32::from(kept == Level::High);
        assert_eq!(m.read(0x0).value, Ok(expected));
        assert_eq!(m.calls(|c| &c.show), 1, "the read method ran again");
    }
}

/// A restore of state that differs from the live one: the output and the read method answer the restored values,
/// and every consumed output is evaluated once.
#[test]
fn a_restore_answers_the_restored_values_from_its_memos() {
    let fresh = Rig::unstarted().slot.save_state();
    let mut m = Rig::new();
    m.write(0x0, 1).unwrap();
    assert_eq!(m.read(0x0).value, Ok(1));
    m.quiet();
    let mut state = m.slot.decode_state(&fresh).unwrap();
    assert!(
        m.slot
            .restore_state(&mut *state, Instant::from_ps(5), &mut m.flips)
    );
    m.now = 5;
    assert_eq!(
        m.delivered(MeterModel::__output_second()),
        Some(&Level::Low)
    );
    assert!(m.slot.changes().is_empty(), "delivered as restored");
    let evaluated = (
        m.calls(|c| &c.first),
        m.calls(|c| &c.second),
        m.calls(|c| &c.rising),
    );
    assert_eq!(evaluated, (1, 1, 1));
    assert_eq!(m.read(0x0).value, Ok(0));
    assert_eq!(m.calls(|c| &c.show), 1);
}

#[test]
fn an_instance_without_a_change_a_push_or_a_warning_has_no_end_work() {
    let mut m = Rig::new();
    assert!(!m.slot.has_end_work());
    m.write(0xC, 3).unwrap();
    assert!(
        !m.slot.has_end_work(),
        "a write that changes no consumed output"
    );
}

#[test]
fn a_changed_consumed_output_is_end_work() {
    let mut m = Rig::new();
    m.write(0x0, 1).unwrap();
    assert!(m.slot.has_end_work());
    m.quiet();
    assert!(!m.slot.has_end_work(), "ended");
}

#[test]
fn a_pushed_stream_item_is_end_work() {
    let mut m = Rig::new();
    m.write(0xC, 3).unwrap();
    let _ = m.read(0x8);
    assert!(m.slot.has_end_work());
    m.quiet();
    assert!(!m.slot.has_end_work(), "ended");
}

#[test]
fn a_pending_warning_is_end_work_until_it_is_taken() {
    let mut m = Rig::new();
    m.write(0xC, 2).unwrap();
    let _ = m.read(0x8);
    m.quiet();
    assert!(
        m.slot.has_end_work(),
        "the instant ended, the warning waits"
    );
    m.slot.take_warnings(&mut Vec::new());
    assert!(!m.slot.has_end_work());
}

/// The recomputation of memoized results is a hot path (coding-guidelines.md "Runtime hygiene"): once warmed, a
/// handler that turns outputs and read methods red and the reads that compute them again allocate nothing.
#[test]
fn a_warmed_recompute_of_outputs_and_read_methods_allocates_nothing() {
    let mut m = Rig::new();
    let round = |m: &mut Rig, value: u32| {
        m.write(0x0, value).unwrap();
        assert_eq!(m.read(0x0).value, Ok(value));
        assert_eq!(m.read(0x8).value, Ok(value));
        m.quiet();
    };
    for value in [1, 0, 1, 0] {
        round(&mut m, value);
    }
    let shown = m.calls(|c| &c.show);
    let info = allocation_counter::measure(|| {
        round(&mut m, 1);
        round(&mut m, 0);
    });
    assert_eq!(info.count_total, 0);
    assert_eq!(
        m.calls(|c| &c.show),
        shown + 2,
        "recomputed in the measured rounds"
    );
}

/// The take of an operation is a hot path (coding-guidelines.md "Runtime hygiene"): once warmed, a write that
/// the watch passes, its take, the drain into the kept take, and the refresh of the red consumed output allocate
/// nothing.
#[test]
fn a_warmed_operation_that_takes_its_row_and_refreshes_a_red_output_allocates_nothing() {
    let mut m = Rig::new();
    let round = |m: &mut Rig, value: u32| {
        m.write(0x0, value).unwrap();
        let port = m.slot.changes().first().map(|s| s.port());
        m.quiet();
        port
    };
    for value in [1, 0, 1, 0] {
        assert_eq!(
            round(&mut m, value),
            Some(port(MeterModel::__output_second())),
            "`second` changed"
        );
    }
    let computed = m.calls(|c| &c.second);
    let info = allocation_counter::measure(|| {
        let _ = round(&mut m, 1);
        let _ = round(&mut m, 0);
    });
    assert_eq!(info.count_total, 0);
    assert_eq!(m.calls(|c| &c.second), computed + 2);
}

/// Every case of a read of one model through its memos: the access check refuses before any memo, storage read
/// actions make a read impure, a register without a read method reads storage, and a read of the model through its
/// register table without memos (outside an instance) calls its `&mut self` method on every read.
#[test]
fn every_case_of_a_read_through_the_memos() {
    use crate::model::Description;
    let mut m = Rig::new();
    let user = Mmio::new(0x0, Size::Word, Instant::ZERO).with(Attrs::UNPRIVILEGED);
    let env = &mut stand_in(&mut m.host, 0);
    let refused = m.slot.read(model_at::<MeterModel>(0x0), user, env);
    assert_eq!(
        (refused.value, refused.handled),
        (Err(BusError::Denied), false)
    );
    m.write(0x28, 1).unwrap();
    let latch = m.read(0x28);
    assert_eq!(
        (latch.value, latch.handled),
        (Ok(1), true),
        "read-clear: impure"
    );
    assert_eq!(m.read(0x28).value, Ok(0));
    m.write(0xC, 2).unwrap();
    let mode = m.read(0xC);
    assert_eq!(
        (mode.value, mode.handled),
        (Ok(0), false),
        "storage (the write method keeps its own cell), pure"
    );
    let mut model = meter::Meter::default().create();
    let mmio = Mmio::new(0x8, Size::Word, Instant::ZERO);
    let mut warnings = Vec::new();
    let fx = &mut crate::model::Effects::new(&mut warnings);
    for _ in 0..2 {
        let read = (table().read)(
            &mut model,
            model_at::<MeterModel>(0x8),
            mmio,
            &mut ReadMemos::off(),
            fx,
        );
        assert_eq!(read, Ok(0));
    }
    assert_eq!(
        meter::calls(&model).pop.get(),
        2,
        "no memo outside an instance"
    );
}

/// A meter in [`SLOT`] whose `VALUE` read method answered `greens` reads green after its recording, at time 1 ps,
/// through a [`Booking`] host.
fn meter_with_greens(host: &mut Booking, greens: u32) -> Box<dyn crate::Instance<Booking>> {
    use crate::model::Description;
    let model = meter::Meter::default().create();
    let mut m = crate::instance_of::<MeterModel, Booking>(SLOT.row(), model);
    m.start(&mut host.env(0));
    quiet_slot(&mut *m);
    word_write::<MeterModel, _>(&mut *m, 0x0, 5, &mut host.env(1)).unwrap();
    for _ in 0..=greens {
        let read = word_read::<MeterModel, _>(&mut *m, 0x0, &mut host.env(1));
        assert_eq!(read.value, Ok(5));
    }
    quiet_slot(&mut *m);
    host.flipped.clear();
    m
}

/// The view of a `&self` read method: none before its memo answered `VIEW_GREENS` reads green since its
/// recording; then its value without an expiry, the entry listed as a reader of the cells the memo read, so a write
/// of one flips it.
#[test]
fn a_settled_green_memo_gives_its_view_and_a_write_of_a_cell_it_read_flips_the_entry() {
    let entry = crate::EntryIndex::Image(3);
    let greens = crate::track::VIEW_GREENS;
    let mut host = Booking::default();
    let mut m = meter_with_greens(&mut host, greens - 1);
    let now = Instant::from_ps(1);
    assert_eq!(
        m.view_green(index(0x0), entry, now),
        GreenView::NotYet,
        "not settled"
    );
    let mut m = meter_with_greens(&mut host, greens);
    assert_eq!(
        m.view_green(index(0x0), entry, now),
        GreenView::View {
            value: 5,
            expiry: None
        }
    );
    assert!(host.flipped.is_empty());
    word_write::<MeterModel, _>(&mut *m, 0x0, 6, &mut host.env(2)).unwrap();
    assert!(host.flipped.contains(entry), "a cell the memo read changed");
    assert_eq!(
        m.view_green(index(0x0), entry, Instant::from_ps(2)),
        GreenView::NotYet,
        "red"
    );
}

/// A read method that reads the time gives a view with its memo's expiry, its next change, and none from then on;
/// one that reads the access's attributes is direct; a register index past the read methods gives none.
#[test]
fn a_timed_memo_gives_its_expiry_a_direct_one_says_so_and_no_read_method_gives_none() {
    let entry = crate::EntryIndex::Image(4);
    let mut host = Booking::default();
    let mut m = meter_with_greens(&mut host, 0);
    let values = [0x10, 0x14].map(|offset| {
        let mut read = || {
            let env = &mut host.env(1);
            word_read::<MeterModel, _>(&mut *m, offset, env)
                .value
                .unwrap()
        };
        (0..crate::track::VIEW_GREENS).for_each(|_| {
            read();
        });
        read()
    });
    let now = Instant::from_ps(1);
    assert_eq!(
        m.view_green(index(0x10), entry, now),
        GreenView::View {
            value: values[0],
            expiry: Some(Instant::from_ps(2))
        }
    );
    assert_eq!(
        m.view_green(index(0x10), entry, Instant::from_ps(2)),
        GreenView::NotYet,
        "red at its expiry"
    );
    assert_eq!(m.view_green(index(0x14), entry, now), GreenView::Direct);
    assert_eq!(
        m.view_green(1_000, entry, now),
        GreenView::NotYet,
        "no read method"
    );
}

/// `DATA` plain storage (reset 0x5), `SHOW` a read method of `DATA`'s field, `LATCH.V` a read-clear bit.
macro_rules! shower_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x5 { V @ 0:32 rw; }
            SHOW @ 0x4 reset 0x0 { V @ 0:32 rw; }
            LATCH @ 0xC reset 0x0 { V @ 0 rw + rc; }
        } }
    };
}

/// A model whose `SHOW` shows the word of its plain register `DATA`.
#[sim_regs_macro::model(regs = shower_regs)]
mod shower {
    /// The shower's description.
    pub struct Shower {}

    struct Model {}

    impl Model {
        #[read(SHOW)]
        fn show(&self) -> u32 {
            *self.data.v
        }
    }
}

/// The model of the shower.
type ShowerModel = <shower::Shower as crate::model::Description>::Model;

/// A pure read whose memo turns green on a word whose stores the register image serves inline hands the word's
/// store entry over with the read, so the kind clears before generated code runs again; a read that is not pure
/// (a read-clear bit) is collected, not answered from the memos.
#[test]
fn a_pure_read_whose_memo_turns_green_on_an_inline_stored_word_hands_its_entry_over() {
    use crate::model::Description;
    let mut host = Booking::default();
    let model = shower::Shower::default().create();
    let mut m = crate::instance_of::<ShowerModel, Booking>(SLOT.row(), model);
    m.start(&mut host.env(0));
    quiet_slot(&mut *m);
    let data = model_at::<ShowerModel>(0x0).index();
    assert!(m.store_ok(data, 9), "no one reads `DATA`");
    host.flipped.clear();
    let shown = word_read::<ShowerModel, _>(&mut *m, 0x4, &mut host.env(1));
    assert_eq!((shown.value, shown.handled), (Ok(0x5), false), "pure");
    assert!(
        host.flipped.contains(crate::EntryIndex::Image(9)),
        "handed over with the read"
    );
    assert!(!m.store_ok(data, 9), "the green memo reads `DATA`");
    word_write::<ShowerModel, _>(&mut *m, 0xC, 1, &mut host.env(2)).unwrap();
    let latch = word_read::<ShowerModel, _>(&mut *m, 0xC, &mut host.env(3));
    assert_eq!(
        (latch.value, latch.handled),
        (Ok(1), true),
        "read-clear: not pure"
    );
}
