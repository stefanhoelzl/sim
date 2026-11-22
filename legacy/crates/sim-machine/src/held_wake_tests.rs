//! A held stall wakes when a cell its attempt read changes (promises.md "Accesses": a stall repeats when what the
//! attempt read changes), through the cache-entry flip under `EntryIndex::Hold` (`EntryIndex::HoldOver` past the
//! 63 bits): the CPU's hold (`plan_hold`) and the test core's (`wake_tests`), with a known end or without; and at
//! the expiry of a timeline value the attempt read, which joins the stall's completion.

use std::cell::Cell;

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::access::{MasterPort, Request};
use sim_periph::model::{Description, ModelDef, Reply};
use sim_periph::{Freq, Instant, SimDuration, Size};
use sim_periph_generic::FixedClock;

use crate::description::{Flatten, Register, TestCorePart, TestPort};
use crate::harness::TestAccess;
use crate::held::{Hold, Holder, ListingId};
use crate::{BusMatrix, Component, Composite, Harness, Machine, Memory, MemoryBlock};
use driver::Driver;
use gate::Gate;
use many::Many;
use opener::Opener;
use waiter::Waiter;

const FLASH: u32 = 0x0800_0000;
const WAITER: u32 = 0x4000_0000;
const DRIVER: u32 = 0x4000_1000;

const fn ns(v: u64) -> Instant {
    Instant::from_ps(v * 1_000)
}

thread_local! {
    /// The calls of the waiter's `RA` read method.
    static RA_CALLS: Cell<u32> = const { Cell::new(0) };
}

macro_rules! waiter_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            WAIT @ 0x0 reset 0x0 { V @ 0:32 rw; }
            OPEN @ 0x4 reset 0x0 { V @ 0:32 rw; }
            OTHER @ 0x8 reset 0x0 { V @ 0:32 rw; }
            WAITIN @ 0xC reset 0x0 { V @ 0:32 rw; }
            MARK @ 0x10 reset 0x0 { V @ 0:32 rw; }
            RD @ 0x14 reset 0x0 { V @ 0:32 ro; }
            TIMED @ 0x18 reset 0x0 { V @ 0:32 rw; }
            BUSY @ 0x1C reset 0x0 { V @ 0:32 rw; }
            END @ 0x20 reset 0x0 { V @ 0:32 rw; }
            LOCAL @ 0x24 reset 0x0 { V @ 0:32 rw; }
            RA @ 0x28 reset 0x0 { V @ 0:32 ro; }
            CHECK @ 0x2C reset 0x0 { V @ 0:32 rw; }
            EXPIRE @ 0x30 reset 0x0 { V @ 0:32 rw; }
            EARLY @ 0x34 reset 0x0 { V @ 0:32 rw; }
            LATE @ 0x38 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// `WAIT` stalls while `gate` is 0, on a timeline without a next change; `OPEN` sets `gate`, `OTHER` a cell no
/// attempt reads; `WAITIN` stalls while the polled input `level` (the [`Driver`]'s output) is low; `MARK` records
/// the instant of each write; `RD`, a read action, stalls while `gate` is 0; `TIMED` reads `gate` and stalls until
/// 500 ns; `BUSY` stalls until the end `END` set (ns); `LOCAL` stalls until 500 ns after a read of a cell without a
/// place; `RA`, a `&self` read method that reads the access's attributes, stalls while `gate` is 0; `CHECK` stalls
/// while `gate` is 0, as a reply it reads says; `EXPIRE` stalls on a timeline without a next change while a window
/// open until `END` is open, `EARLY` until 1500 ns while it is, and `LATE` answers after two edges of `bus`, the CPU's
/// clock, while it is.
#[sim_regs_macro::model(regs = waiter_regs)]
pub mod waiter {
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Latency, Now, Seek, Step};
    use sim_periph::{BusError, Clock, Instant, Level, Polled, State};

    /// The description.
    pub struct Waiter {}

    struct Model {
        pub level: Polled<Level>,
        pub bus: Polled<Clock>,
        gate: State<u32>,
        other: State<u32>,
        attempts: State<u32>,
        done: State<u32>,
        marks: State<Vec<u64>>,
        /// The end of `BUSY`'s busy time (ns).
        end: State<u64>,
    }

    impl Model {
        /// Busy until `at`.
        fn busy_until(at: Instant) -> impl Seek<Value = bool> {
            Step::now(true).then_at(at, false)
        }

        #[write(WAIT)]
        fn wait(&mut self) -> Reply<(), BusError> {
            *self.attempts += 1;
            if *self.gate == 0 {
                return Reply::stall_until(&Step::now(true), false);
            }
            *self.done += 1;
            Reply::ok(())
        }

        #[write(WAITIN)]
        fn wait_in(&mut self) -> Reply<(), BusError> {
            *self.attempts += 1;
            if *self.level == Level::Low {
                return Reply::stall_until(&Step::now(true), false);
            }
            *self.done += 1;
            Reply::ok(())
        }

        /// Stalls until 500 ns while `gate` is 0: a hold with a known end, which ends without a change of what it read.
        #[write(TIMED)]
        fn timed(&mut self, fx: &mut Effects) -> Reply<(), BusError> {
            *self.attempts += 1;
            let busy = Self::busy_until(Instant::from_ps(500_000));
            if *self.gate == 0 && fx.value(&busy) {
                return Reply::stall_until(&busy, false);
            }
            Reply::ok(())
        }

        /// Stalls until the end `END` set: a hold with a known end, which a write of `END` moves.
        #[write(BUSY)]
        fn busy(&mut self, fx: &mut Effects) -> Reply<(), BusError> {
            *self.attempts += 1;
            let busy = Self::busy_until(Instant::from_ps(*self.end * 1_000));
            if fx.value(&busy) {
                return Reply::stall_until(&busy, false);
            }
            *self.done += 1;
            Reply::ok(())
        }

        #[write(END)]
        fn set_end(&mut self, req: WaiterEndWrite) {
            *self.end = u64::from(req.written().bits());
        }

        /// Stalls until 500 ns, an end read from a cell without a place.
        #[write(LOCAL)]
        fn local(&mut self, fx: &mut Effects) -> Reply<(), BusError> {
            let loose = State::new(500_000_u64);
            let busy = Self::busy_until(Instant::from_ps(*loose));
            if fx.value(&busy) {
                return Reply::stall_until(&busy, false);
            }
            Reply::ok(())
        }

        #[write(OPEN)]
        fn open(&mut self, req: WaiterOpenWrite) {
            *self.gate = req.written().bits();
        }

        #[write(OTHER)]
        fn other(&mut self, req: WaiterOtherWrite) {
            *self.other = req.written().bits();
        }

        /// A read action (memoized, so its first evaluation runs in a memo's frame inside the attempt): stalls while
        /// `gate` is 0.
        #[read(RD)]
        fn rd(&mut self) -> Reply<u32, BusError> {
            *self.attempts += 1;
            if *self.gate == 0 {
                return Reply::stall_until(&Step::now(true), false);
            }
            *self.done += 1;
            Reply::ok(*self.gate)
        }

        /// A read method whose memo reads the access's attributes, so it is unmemoizable: stalls while `gate` is 0.
        #[read(RA)]
        fn ra(&self, req: WaiterRaRequest) -> Reply<u32, BusError> {
            crate::machine::held_wake_tests::RA_CALLS.with(|calls| calls.set(calls.get() + 1));
            let _ = req.attrs();
            if *self.gate == 0 {
                return Reply::stall_until(&Step::now(true), false);
            }
            Reply::ok(*self.gate)
        }

        /// Stalls while `gate` is 0, as the value of a reply says: a read of the reply's value, a cell of the
        /// machine's own that lists no reader.
        #[write(CHECK)]
        fn check(&mut self) -> Reply<(), BusError> {
            let open: Reply<(), BusError> = if *self.gate == 0 {
                Reply::err(BusError::Denied)
            } else {
                Reply::ok(())
            };
            if open.into_result().is_err() {
                return Reply::stall_until(&Step::now(true), false);
            }
            *self.done += 1;
            Reply::ok(())
        }

        /// Stalls on a timeline without a next change while the window open until `END` is open: no cell it read
        /// changes, only the window's value.
        #[write(EXPIRE)]
        fn expire(&mut self, fx: &mut Effects) -> Reply<(), BusError> {
            *self.attempts += 1;
            if fx.value(&Self::busy_until(Instant::from_ps(*self.end * 1_000))) {
                return Reply::stall_until(&Step::now(true), false);
            }
            *self.done += 1;
            Reply::ok(())
        }

        /// Answers after two edges of `bus` while the window open until `END` is open: a latency, whose answer is
        /// final, however soon what its attempt read may change.
        #[write(LATE)]
        fn late(&mut self, fx: &mut Effects) -> Reply<(), BusError> {
            *self.attempts += 1;
            *self.done += 1;
            if fx.value(&Self::busy_until(Instant::from_ps(*self.end * 1_000))) {
                return Reply::ok(()).after(Latency::edges(&*self.bus, 2));
            }
            Reply::ok(())
        }

        /// Stalls until 1500 ns while the window open until `END` is open: a known end, and the window's expiry.
        #[write(EARLY)]
        fn early(&mut self, fx: &mut Effects) -> Reply<(), BusError> {
            *self.attempts += 1;
            if fx.value(&Self::busy_until(Instant::from_ps(*self.end * 1_000))) {
                return Reply::stall_until(&Self::busy_until(Instant::from_ps(1_500_000)), false);
            }
            *self.done += 1;
            Reply::ok(())
        }

        #[write(MARK)]
        fn mark(&mut self) {
            self.marks.push(Now::default().instant().as_ps());
        }

        /// The attempts, the accesses that passed, and the instants (ps) of the writes of `MARK`.
        pub(crate) fn seen(&self) -> (u32, u32, Vec<u64>) {
            (*self.attempts, *self.done, (*self.marks).clone())
        }
    }
}

macro_rules! driver_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            SET @ 0x0 reset 0x0 { V @ 0:32 rw; }
            AT @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Drives `out`: high from a write of 1 to `SET`, or from the instant `AT` names (ns, 0: never).
#[sim_regs_macro::model(regs = driver_regs)]
pub mod driver {
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Instant, Level, State};

    /// The description.
    pub struct Driver {}

    struct Model {
        high: State<bool>,
        at: State<u64>,
    }

    impl Model {
        fn due(&self) -> impl Timeline<Value = bool> {
            let at = *self.at;
            let never = at == 0;
            Step::now(false).then_at(
                Instant::from_ps(if never { u64::MAX } else { at * 1_000 }),
                !never,
            )
        }

        #[on(self.due())]
        fn rise(&mut self) {
            *self.high = true;
        }

        #[write(SET)]
        fn set(&mut self, req: DriverSetWrite) {
            *self.high = req.written().bits() != 0;
        }

        #[write(AT)]
        fn at(&mut self, req: DriverAtWrite) {
            *self.at = u64::from(req.written().bits());
        }

        /// The driven level.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn out(&self) -> Level {
            if *self.high { Level::High } else { Level::Low }
        }
    }
}

#[derive(Composite)]
struct Rig {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    waiter: Waiter,
    driver: Driver,
}

// Thumb encodings (r0 holds `WAITER`, r2 holds 1).
const MOVS_R2_1: u16 = 0x2201;
const STR_R2_WAIT: u16 = 0x6002;
const STR_R2_WAITIN: u16 = 0x60C2;
const STR_R2_MARK: u16 = 0x6102;
const LDR_R1_RD: u16 = 0x6941;
const STR_R2_TIMED: u16 = 0x6182;
const STR_R2_BUSY: u16 = 0x61C2;
const LDR_R1_RA: u16 = 0x6A81;
const STR_R2_CHECK: u16 = 0x62C2;
const STR_R2_EXPIRE: u16 = 0x6302;
const STR_R2_EARLY: u16 = 0x6342;
const STR_R2_LATE: u16 = 0x6382;

/// The image of `ops` after the vector table and `mov.w r0, #WAITER`, ending in `b .`.
fn image(ops: &[u16]) -> Vec<u8> {
    let mut bytes = vec![
        0x00, 0x10, 0x00, 0x20, 0x09, 0x00, 0x00, 0x08, 0x4f, 0xf0, 0x80, 0x40,
    ];
    for op in ops.iter().chain(&[0xe7fe]) {
        bytes.extend(op.to_le_bytes());
    }
    bytes
}

/// A CPU at 100 MHz running `ops`, a [`Waiter`], and a [`Driver`] whose output the waiter polls.
fn rig(ops: &[u16]) -> Machine {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(100_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let (waiter, driver) = (Waiter::default(), Driver::default());
    hclk.clock().to(cpu.processor_clock());
    driver.out().to(waiter.level());
    hclk.clock().to(waiter.bus());
    matrix.output(FLASH..FLASH + 0x1000).to(&flash);
    matrix.output(WAITER..WAITER + 0x400).to(&waiter);
    matrix.output(DRIVER..DRIVER + 0x400).to(&driver);
    let rig = Rig {
        hclk,
        cpu,
        matrix,
        flash,
        waiter,
        driver,
    };
    let mut m = Machine::build(&rig).unwrap();
    assert!(m.write_memory(FLASH, &image(ops)));
    m
}

fn debug_write(m: &mut Machine, addr: u32, v: u32) {
    // A debugger's write as a probe makes it: in the probes' turn, whose instant then ends (its deliveries made).
    m.with_cx(|sys, cx| {
        let r = sys.debug(cx, (addr, Size::Word), Some(v));
        let now = sys.now();
        sys.catch_up_writers(cx, now);
        r
    })
    .unwrap();
}

fn seen(m: &Machine) -> (u32, u32, Vec<u64>) {
    m.model(m.find::<Waiter>("waiter").unwrap()).seen()
}

fn run(m: &mut Machine, ns: u64) {
    m.run_for(SimDuration::from_ps(ns * 1000)).unwrap();
}

/// The entries the slots list as readers now (the bound of the listings).
fn listed(m: &Machine) -> usize {
    m.sys
        .sh
        .slots
        .iter()
        .flatten()
        .map(|s| s.listed_entries())
        .sum()
}

/// Whether a stall without a known end holds the CPU.
fn waits(m: &Machine) -> bool {
    m.sys
        .held
        .cpu
        .is_some_and(|h| h.repeats() && h.ends().is_none())
}

const WAIT_THEN_MARK: &[u16] = &[MOVS_R2_1, STR_R2_WAIT, STR_R2_MARK];

/// A stall woken by its own cell: a debugger write of `OPEN` between runs changes `gate`, which the attempt read,
/// so the access repeats at the next run's start and passes; the store after it follows.
#[test]
fn a_stall_is_woken_by_a_write_between_runs() {
    let mut m = rig(WAIT_THEN_MARK);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (1, 0, vec![]), "held");
    assert!(waits(&m));
    debug_write(&mut m, WAITER + 0x4, 1);
    run(&mut m, 1_000);
    assert_eq!(
        seen(&m),
        (2, 1, vec![ns(1_020).as_ps()]),
        "the repeat at 1 us passed"
    );
    assert_eq!(m.sys.held.cpu, None);
    assert_eq!(listed(&m), 0, "the listing ended with the hold");
}

/// No wake from an unrelated cell: a write of `OTHER`, in the target's own slot, changes a cell the attempt didn't
/// read, so the hold stays (a wake on "the slot touched" would repeat it).
#[test]
fn an_unrelated_write_doesnt_repeat_a_stall() {
    let mut m = rig(WAIT_THEN_MARK);
    run(&mut m, 1_000);
    debug_write(&mut m, WAITER + 0x8, 7);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (1, 0, vec![]), "still held, no repeat");
    assert!(waits(&m));
}

/// A stall woken by another model's output: `WAITIN` read the polled input `level`, the [`Driver`]'s output; a
/// write of the driver's `SET` raises it, its delivery changes the input's cell, and the access repeats.
#[test]
fn a_stall_is_woken_by_another_models_output() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_WAITIN, STR_R2_MARK]);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (1, 0, vec![]), "held");
    debug_write(&mut m, DRIVER, 1);
    run(&mut m, 1_000);
    // The repeat at 1 us, the store after it two cycles later (as SP4-TIME's `KEY`: repeat at 1000 ns, store at
    // 1020 ns).
    assert_eq!(
        seen(&m),
        (2, 1, vec![ns(1_020).as_ps()]),
        "woken by the output"
    );
}

/// A held CPU stays held over slices until a read cell changes: the driver's output rises at 500 ns (its own
/// timer), the input's cell changes there, and the repeat runs at the CPU's first cycle at or after it; in slices
/// of 1, 7, 30 and 100 ns as in one run.
#[test]
fn a_stall_without_a_change_holds_until_its_reads_change() {
    let one = |slice: u64| {
        let mut m = rig(&[MOVS_R2_1, STR_R2_WAITIN, STR_R2_MARK]);
        debug_write(&mut m, DRIVER + 0x4, 500);
        let mut left = 2_000;
        while left > 0 {
            let s = slice.min(left);
            run(&mut m, s);
            left -= s;
        }
        seen(&m)
    };
    let whole = one(2_000);
    assert_eq!(whole, (2, 1, vec![ns(520).as_ps()]), "the repeat at 500 ns");
    for slice in [1, 7, 30, 100] {
        assert_eq!(one(slice), whole, "slices of {slice} ns");
    }
}

/// A stale listing wakes no later hold: the first hold (`TIMED`, which read `gate`) ends at its known instant,
/// 500 ns, with nothing it read changed, so no flip forgets its listing; a second hold (`WAITIN`, on `level`) starts;
/// a write of `OPEN`, which only the first hold read, leaves the second in place. Only the second's listing is left.
#[test]
fn a_stale_listing_wakes_no_later_hold() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_TIMED, STR_R2_WAITIN, STR_R2_MARK]);
    run(&mut m, 1_000);
    assert_eq!(seen(&m).0, 3, "TIMED, its repeat at 500 ns, then WAITIN");
    assert!(waits(&m));
    assert_eq!(listed(&m), 1, "one listing: the held WAITIN's");
    let id = m.sys.held.listing_id(Holder::Cpu);
    debug_write(&mut m, WAITER + 0x4, 1);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (3, 0, vec![]), "no repeat of WAITIN");
    assert_eq!(m.sys.held.listing_id(Holder::Cpu), id);
}

/// A held stall survives a split run and a snapshot: held over a slice boundary, and restored from a snapshot into a
/// fresh machine, it wakes on the same write as in one run.
#[test]
fn a_held_stall_survives_a_split_run_and_a_snapshot() {
    let mut whole = rig(WAIT_THEN_MARK);
    run(&mut whole, 1_000);
    let snapshot = whole.snapshot().unwrap();
    debug_write(&mut whole, WAITER + 0x4, 1);
    run(&mut whole, 1_000);
    let end = (seen(&whole), whole.sys.cpu);
    assert_eq!(end.0.1, 1, "woken in one run");

    let mut split = rig(WAIT_THEN_MARK);
    for _ in 0..10 {
        run(&mut split, 100);
    }
    debug_write(&mut split, WAITER + 0x4, 1);
    for _ in 0..10 {
        run(&mut split, 100);
    }
    assert_eq!((seen(&split), split.sys.cpu), end, "split");

    let mut fresh = rig(WAIT_THEN_MARK);
    fresh.restore(&snapshot).unwrap();
    assert!(waits(&fresh), "the hold restored");
    debug_write(&mut fresh, WAITER + 0x4, 1);
    run(&mut fresh, 1_000);
    assert_eq!(
        (seen(&fresh), fresh.sys.cpu),
        end,
        "restored into a fresh machine"
    );
}

/// The reads of a memo the attempt evaluates reach the hold: `RD`'s read action runs in its memo's frame inside the
/// attempt's, and the attempt takes that frame's words when it closes, so a write of `OPEN` wakes the load.
#[test]
fn a_stalled_read_action_wakes_on_the_reads_of_its_memo() {
    let mut m = rig(&[MOVS_R2_1, LDR_R1_RD, STR_R2_MARK]);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (1, 0, vec![]), "held");
    debug_write(&mut m, WAITER + 0x4, 1);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (2, 1, vec![ns(1_020).as_ps()]), "woken by `gate`");
}

/// A stall with a known end whose busy time a write cancels repeats at the write's instant: `BUSY` stalls until the
/// end `END` set, 2 us; a write of `END` at 1 us, which the attempt read, ends the busy time there, and the store
/// after the repeat follows at 1020 ns, not after 2 us.
#[test]
fn a_cancelled_busy_time_repeats_the_stall_early() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_BUSY, STR_R2_MARK]);
    debug_write(&mut m, WAITER + 0x20, 2_000);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (1, 0, vec![]), "held");
    assert_eq!(m.sys.held.cpu.and_then(Hold::ends), Some(ns(2_000)));
    debug_write(&mut m, WAITER + 0x20, 0);
    run(&mut m, 500);
    assert_eq!(
        seen(&m),
        (2, 1, vec![ns(1_020).as_ps()]),
        "the repeat at the cancel"
    );
}

/// A stall repeats at the expiry of a timeline value its attempt read, the earliest instant that value may change:
/// `EXPIRE` stalls on a timeline without a next change while the window until `END` (800 ns) is open, which it read
/// with `fx.value`; no cell it read changes, yet the hold ends at 800 ns, and the store after the repeat follows at
/// 820 ns, as after the cancel above. `EARLY`, a stall until 1500 ns, repeats at the earlier of its end and the
/// expiry: at 800 ns with the window until 800 ns, at 1500 ns with the window until 3 us.
#[test]
fn a_stall_on_a_timeline_read_repeats_at_its_expiry() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_EXPIRE, STR_R2_MARK]);
    debug_write(&mut m, WAITER + 0x20, 800);
    run(&mut m, 500);
    assert_eq!(seen(&m), (1, 0, vec![]), "held");
    let ends = |m: &Machine| m.sys.held.cpu.and_then(Hold::ends);
    assert_eq!(
        ends(&m),
        Some(ns(800)),
        "the expiry joins the stall's completion"
    );
    run(&mut m, 500);
    assert_eq!(
        seen(&m),
        (2, 1, vec![ns(820).as_ps()]),
        "the repeat at the expiry"
    );
    for (end, repeat) in [(800, 800), (3_000, 1_500)] {
        let mut m = rig(&[MOVS_R2_1, STR_R2_EARLY]);
        debug_write(&mut m, WAITER + 0x20, end);
        run(&mut m, 100);
        assert_eq!(ends(&m), Some(ns(repeat)), "the window until {end} ns");
    }
}

/// A latency keeps its completion whatever its attempt read: `LATE` answers after two edges while the window until
/// `END` (800 ns) is open; the access completes once, and the store after it follows long before 800 ns (as a repeat
/// at the window's expiry would not).
#[test]
fn a_latency_keeps_its_completion_whatever_its_attempt_read() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_LATE, STR_R2_MARK]);
    debug_write(&mut m, WAITER + 0x20, 800);
    run(&mut m, 1_000);
    let (attempts, done, marks) = seen(&m);
    assert_eq!((attempts, done, marks.len()), (1, 1, 1), "no repeat");
    assert!(
        marks[0] < ns(800).as_ps(),
        "the store follows the latency: {marks:?}"
    );
}

/// `attempt-placed-reads`: a stalling attempt that read a cell without a place, which no change could wake, is a
/// bug of the model; the hold refuses it, though the stall's known end would complete the access at 500 ns. The
/// test uses the harness's test core: the CPU's panic would come inside generated code, which can't unwind.
#[test]
#[should_panic(expected = "a held access whose attempt read only placed cells of its own row")]
fn a_stall_on_an_unplaced_cell_panics() {
    let mut h = Harness::of(Waiter::default()).expect("the harness builds");
    let _ = h.access(Request::write(0x24, 1));
}

/// The marker of a read that no cell carries, in a memo frame that closes inside an attempt, makes the memo
/// unmemoizable and records no read for the attempt: `RA`'s memo reads the attributes and `gate`; the hold lists
/// `gate` only and waits, a write of `OPEN` wakes it, and each later read calls the method again.
#[test]
fn a_marker_in_a_nested_memo_is_no_unplaced_read() {
    RA_CALLS.with(|calls| calls.set(0));
    let mut m = rig(&[MOVS_R2_1, LDR_R1_RA, STR_R2_MARK]);
    run(&mut m, 1_000);
    assert!(waits(&m), "held");
    let reads = m.sys.held.listings.iter().map(|l| l.reads.len());
    assert_eq!(reads.collect::<Vec<_>>(), [1], "`gate` only");
    debug_write(&mut m, WAITER + 0x4, 1);
    run(&mut m, 1_000);
    assert_eq!(seen(&m).2, [ns(1_020).as_ps()], "woken by `gate`");
    let calls = RA_CALLS.with(Cell::get);
    for _ in 0..2 {
        let read = m.with_cx(|sys, cx| sys.debug(cx, (WAITER + 0x28, Size::Word), None));
        assert_eq!(read, Ok(1));
    }
    assert_eq!(RA_CALLS.with(Cell::get), calls + 2, "unmemoizable");
}

/// A read of a reply's value in an attempt, a reserved cell of the machine's own that no cell holds, is skipped, as a
/// walk's is (`register_walk`): `CHECK`'s hold lists `gate` only, a write of `OPEN` wakes it, and its end forgets the
/// listing.
#[test]
fn a_reply_read_in_an_attempt_is_skipped() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_CHECK, STR_R2_MARK]);
    run(&mut m, 1_000);
    assert!(waits(&m), "held");
    let reads = m.sys.held.listings.iter().map(|l| l.reads.len());
    assert_eq!(
        reads.collect::<Vec<_>>(),
        [1],
        "`gate`: the reply is skipped"
    );
    assert_eq!(listed(&m), 1, "the waiter's table lists the hold");
    debug_write(&mut m, WAITER + 0x4, 1);
    run(&mut m, 1_000);
    assert_eq!(seen(&m), (0, 1, vec![ns(1_020).as_ps()]), "woken by `gate`");
    assert!(
        m.sys.held.listings.is_empty(),
        "the listing ended with the hold"
    );
}

/// The core never stalls: its register table's `STALLS` is `false` (no core register returns a `Reply`), so its
/// accesses record no attempt; a model with a `Reply` method has it, one without doesn't.
#[test]
fn the_core_window_never_stalls() {
    fn stalls<D: Description>() -> bool {
        <D::Model as ModelDef>::REGISTERS.is_some_and(|table| table.stalls)
    }
    assert!(!stalls::<CortexM>());
    assert!(stalls::<Waiter>());
    assert!(!stalls::<Driver>());
}

macro_rules! opener_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            AT @ 0x0 reset 0x0 { V @ 0:32 rw; }
            WAIT @ 0x4 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// `WAIT` stalls while `open` is clear, on a timeline without a next change; its own timer sets `open` at the
/// instant `AT` names (ns, 0: never).
#[sim_regs_macro::model(regs = opener_regs)]
pub mod opener {
    use sim_periph::model::Reply;
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct Opener {}

    struct Model {
        open: State<bool>,
        at: State<u64>,
    }

    impl Model {
        fn due(&self) -> impl Timeline<Value = bool> {
            let at = *self.at;
            let never = at == 0;
            Step::now(false).then_at(
                Instant::from_ps(if never { u64::MAX } else { at * 1_000 }),
                !never,
            )
        }

        #[on(self.due())]
        fn rise(&mut self) {
            *self.open = true;
        }

        #[write(AT)]
        fn set_at(&mut self, req: OpenerAtWrite) {
            *self.at = u64::from(req.written().bits());
        }

        #[read(WAIT)]
        fn wait(&self) -> Reply<u32, BusError> {
            if !*self.open {
                return Reply::stall_until(&Step::now(true), false);
            }
            Reply::ok(7)
        }
    }
}

/// The test core's stall wakes on its model's own timer: `WAIT` stalls with no known next change, and the timer
/// sets what it read at 500 ns, where the access completes.
#[test]
fn a_test_core_stall_wakes_on_its_models_timer() {
    let mut h = Harness::of(Opener::default()).expect("the harness builds");
    assert_eq!(h.access(Request::write(0x0, 500)), Reply::ok(0));
    assert_eq!(h.access(Request::read(0x4)), Reply::ok(7));
    assert_eq!(h.now(), ns(500));
}

/// The held accesses of [`Many`].
const MANY: usize = 70;

macro_rules! many_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            GO @ 0x0 reset 0x0 { V @ 0:32 rw; }
            SET @ 0x4 reset 0x0 { V @ 0:32 rw; }
            W[70] @ 0x100 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// `W[n]` stalls while `gates[n]` is clear, on a timeline without a next change; once it passes it opens
/// `gates[n + 1]`. `GO` opens `gates[0]`, and `SET` the gate it names.
#[sim_regs_macro::model(regs = many_regs)]
pub mod many {
    use sim_periph::model::Reply;
    use sim_periph::time::Step;
    use sim_periph::{BusError, Each, PortIndex, PortNumber, State};

    /// The index of a `W[n]`.
    pub(crate) type Held = PortNumber<0, 69>;

    /// The description.
    pub struct Many {}

    struct Model {
        gates: Each<Held, State<bool>>,
        attempts: Each<Held, State<u32>>,
    }

    impl Model {
        #[write(GO)]
        fn go(&mut self) {
            *self.gates[Held::from_index(0).unwrap()] = true;
        }

        #[write(SET)]
        fn set(&mut self, req: ManySetWrite) {
            let n = usize::try_from(req.written().bits()).unwrap();
            *self.gates[Held::from_index(n).unwrap()] = true;
        }

        #[write(W[n])]
        fn wait(&mut self, n: usize) -> Reply<(), BusError> {
            let held = Held::from_index(n).unwrap();
            *self.attempts[held] += 1;
            if !*self.gates[held] {
                return Reply::stall_until(&Step::now(true), false);
            }
            if let Some(next) = Held::from_index(n + 1) {
                *self.gates[next] = true;
            }
            Reply::ok(())
        }

        /// The attempts of each `W[n]`.
        pub(crate) fn attempts(&self) -> Vec<u32> {
            self.attempts.iter().map(|(_, a)| **a).collect()
        }
    }
}

/// The address of `W[n]`.
fn many_at(n: usize) -> u32 {
    0x100 + 4 * u32::try_from(n).unwrap()
}

/// More held accesses than a word has bits each wake on their own reads: 70 writes of `W[n]` held in one instant,
/// then `GO` opens the first gate, and each one that passes opens the next; each repeats once, woken by its own gate,
/// and no other change wakes it. The first 63 holds are listed by a bit each, the 7 after them past the bits, by id;
/// on a machine, `SET` opens the gate of the 67th hold alone, one past the bits: it repeats, and so does each one
/// after it whose gate the one before opens, while the 66 before it, those past the bits among them, stay held.
#[test]
fn many_holds_each_wake_on_their_own_reads() {
    let mut h = Harness::of(Many::default()).expect("the harness builds");
    let replies = h.same_instant(|s| {
        for n in 0..MANY {
            s.access(Request::write(many_at(n), 1));
        }
        s.access(Request::write(0x0, 1));
    });
    assert_eq!(replies, vec![Reply::ok(0); MANY + 1]);
    assert_eq!(h.now(), Instant::ZERO);
    let attempts = h.inspect(|m: &<Many as Description>::Model| m.attempts());
    assert_eq!(attempts, vec![2; MANY], "one stall and one repeat each");
    let mut m = many_rig();
    for n in 0..MANY {
        let write = TestAccess::of(&Request::write(MANY_AT + many_at(n), 1).issued_by(P0));
        assert!(m.test_access(write).is_err(), "W[{n}] held");
    }
    let listings = m.sys.held.listings.iter();
    let over = listings
        .filter(|l| matches!(l.id, ListingId::Over(_)))
        .count();
    assert_eq!(
        (m.sys.held.listings.len(), over),
        (MANY, MANY - sim_periph::HOLD_BITS),
        "past the bits"
    );
    debug_write(&mut m, MANY_AT + 0x4, 66);
    m.run_for(SimDuration::ZERO).unwrap();
    let attempts = m.model(m.find::<Many>("many").unwrap()).attempts();
    assert_eq!(attempts, [vec![1; 66], vec![2; MANY - 66]].concat());
}

/// Where [`many_rig`] places the [`Many`].
const MANY_AT: u32 = 0x4000_0000;

/// The test core's port that issues on [`many_rig`]'s interconnect.
const P0: MasterPort = MasterPort::from_parts(0, 0);

/// A test core with a [`Many`] behind its interconnect.
struct ManyRig {
    core: TestCorePart,
    matrix: BusMatrix,
    many: Many,
}

impl Component for ManyRig {}

impl Register for ManyRig {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("matrix", &self.matrix);
        at.field("many", &self.many);
    }
}

/// The machine of a [`ManyRig`], at 0.
fn many_rig() -> Machine {
    let core = TestCorePart::new(Vec::new());
    let many = Many::default();
    let matrix = BusMatrix::new();
    matrix.input(core.port(TestPort::P0));
    matrix.output(MANY_AT..MANY_AT + 0x400).to(&many);
    let rig = ManyRig { core, matrix, many };
    Machine::build_with(&rig, crate::BuildOptions::new()).unwrap()
}

/// Where the middleware tests place memory behind a [`Gate`], and the gate's registers.
const SRAM: u32 = 0x2000_0000;
const GATE: u32 = 0x4000_0000;

macro_rules! gate_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            LAT @ 0x0 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// Acting middleware in front of a memory: its request step stalls an access while `open` is 0, on a timeline
/// without a next change, and counts its runs. Its timer sets `other`, a cell the step doesn't read, at 500 ns, and
/// `open` at 1 us. `LAT` answers after an edge of `clk`, having read `other` and its own instant, a read no table
/// holds.
#[sim_regs_macro::model(regs = gate_regs)]
pub mod gate {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Latency, Now, Step, Timeline, TimelineExt};
    use sim_periph::{BusError, Clock, Instant, Polled, State};

    /// The description.
    pub struct Gate {}

    struct Model {
        pub clk: Polled<Clock>,
        open: State<u32>,
        other: State<u32>,
        ticks: State<u32>,
        steps: State<u32>,
    }

    impl Model {
        /// The ticks so far, one more at 500 ns and at 1 us, none after.
        fn tick_due(&self) -> impl Timeline<Value = u32> {
            let (ticks, next) = (*self.ticks, *self.ticks + 1);
            let ticking =
                Step::now(ticks).then_at(Instant::from_ps(u64::from(next) * 500_000), next);
            if next > 2 {
                Step::now(ticks).left()
            } else {
                ticking.right()
            }
        }

        #[on(self.tick_due())]
        fn tick(&mut self) {
            *self.ticks += 1;
            if *self.ticks == 1 {
                *self.other = 1;
            } else {
                *self.open = 1;
            }
        }

        #[read(LAT)]
        fn lat(&self) -> Reply<u32, BusError> {
            let _ = Now::default().instant();
            Reply::ok(*self.other).after(Latency::edges(&*self.clk, 1))
        }

        /// The runs of the request step.
        pub(crate) fn steps(&self) -> u32 {
            *self.steps
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(&mut self, _: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            *self.steps += 1;
            if *self.open == 0 {
                return Route::answer(Reply::stall_until(&Step::now(true), false));
            }
            Route::pass()
        }
    }
}

/// A harness with memory at `SRAM` behind a [`Gate`] at `GATE`, the gate's clock at 25 MHz.
fn gated() -> Harness {
    let gate = Gate::default();
    let (front, clk) = (gate.middleware(), gate.clk());
    let mut h = Harness::default()
        .at(SRAM, crate::Memory::new(0x10))
        .at(GATE, gate)
        .with(SRAM..SRAM + 0x10, front)
        .build()
        .expect("the harness builds");
    h.clock(&clk, Freq::hz(25_000_000).ok());
    h
}

/// The runs of the gate's request step in `h`.
fn steps(h: &Harness) -> u32 {
    h.inspect(|m: &<Gate as Description>::Model| m.steps())
}

/// A stall a middleware step answers wakes on the step's own reads: the read of `SRAM` waits on `open`; the timer's
/// write of `other` at 500 ns doesn't repeat it, its write of `open` at 1 us does, and the repeat passes.
#[test]
fn a_middleware_stall_wakes_on_its_steps_reads() {
    let mut h = gated();
    assert_eq!(h.access(Request::read(SRAM)), Reply::ok(0));
    assert_eq!(h.now(), ns(1_000), "woken by `open`");
    assert_eq!(steps(&h), 2, "the stall and the repeat, none at 500 ns");
}

/// A middleware stall lists only its step's reads, never those of an earlier timed answer: `LAT` answers after an
/// edge, its reads (`other`, and its own instant, which no table holds) left in the hold buffer; the read of `SRAM`
/// then stalls in the gate, which lists `open` alone, so the write of `other` at 500 ns doesn't repeat it and nothing
/// panics.
#[test]
fn a_middleware_stall_lists_no_earlier_attempts_reads() {
    let mut h = gated();
    assert_eq!(h.access(Request::read(GATE)), Reply::ok(0));
    assert_eq!(h.now(), ns(40), "the first edge");
    assert_eq!(h.access(Request::read(SRAM)), Reply::ok(0));
    assert_eq!(h.now(), ns(1_000), "woken by `open`");
    assert_eq!(steps(&h), 2, "the stall and the repeat");
}

macro_rules! ticker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            WAIT @ 0x0 reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// A model whose own timer ticks every 100 us, and whose `WAIT` stalls while `stuck` is 0, a cell nothing writes,
/// on a timeline without a next change.
#[sim_regs_macro::model(regs = ticker_regs)]
pub mod ticker {
    use sim_periph::model::Reply;
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct Ticker {}

    struct Model {
        ticks: State<u64>,
        stuck: State<u32>,
    }

    impl Model {
        /// The ticks so far, one more at the next multiple of 100 us.
        fn tick_due(&self) -> impl Timeline<Value = u64> {
            let next = *self.ticks + 1;
            Step::now(*self.ticks).then_at(Instant::from_ps(next * 100_000_000), next)
        }

        #[on(self.tick_due())]
        fn tick(&mut self) {
            *self.ticks += 1;
        }

        #[read(WAIT)]
        fn wait(&self) -> Reply<u32, BusError> {
            if *self.stuck == 0 {
                return Reply::stall_until(&Step::now(true), false);
            }
            Reply::ok(0)
        }
    }
}

/// `harness-access-completes`: a stall that no action wakes, while a model's timer keeps acting, panics once the
/// access hasn't completed 1 s of simulated time after it started.
#[test]
#[should_panic(
    expected = "a held access that completes within 1 s of simulated time: Read of 0x0 on port 0 \
                (harness-access-completes)"
)]
fn a_stall_no_action_wakes_panics_after_its_bound() {
    let mut h = Harness::of(ticker::Ticker::default()).expect("the harness builds");
    let _ = h.access(Request::read(0x0));
}

/// Acting middleware in front of a memory whose response step reads the reply's value: it stalls a read that
/// answers 0 while `open` is 0, on a timeline without a next change, and passes any other reply on. Its timer sets
/// `open` at 1 us.
#[sim_regs_macro::model]
pub mod valve {
    use sim_periph::access::{Kind, Neutral, Request};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct Valve {}

    struct Model {
        open: State<u32>,
    }

    impl Model {
        fn due() -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(1_000_000), true)
        }

        #[on(Self::due())]
        fn opens(&mut self) {
            *self.open = 1;
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn response(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
            reply: Reply<u32, BusError>,
        ) -> Reply<u32, BusError> {
            if req.kind() == Kind::Read && *self.open == 0 && reply.into_result() == Ok(0) {
                return Reply::stall_until(&Step::now(true), false);
            }
            reply
        }
    }
}

/// A response step that reads the reply's value runs again in every call of its place, on the target's fresh reply,
/// so the place it leaves untimed can see it stall later: a read of 5 passes the valve (the place is a call, not
/// timed), the memory then holds 0, and the next read's call stalls in the valve; the hold lists the valve's reads,
/// and its timer's write of `open` at 1 us wakes the read, which repeats and answers 0 there.
#[test]
fn an_untimed_place_whose_response_step_stalls_in_a_call_hands_its_reads() {
    let valve = valve::Valve::default();
    let front = valve.middleware();
    let mut h = Harness::default()
        .at(SRAM, crate::Memory::new(0x10))
        .with(SRAM..SRAM + 0x10, front)
        .join(valve)
        .build()
        .expect("the harness builds");
    assert_eq!(h.access(Request::write(SRAM, 5)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(SRAM)),
        Reply::ok(5),
        "the walk: passed"
    );
    assert_eq!(h.access(Request::write(SRAM, 0)), Reply::ok(0));
    assert_eq!(
        h.access(Request::read(SRAM)),
        Reply::ok(0),
        "the call: stalled, then woken"
    );
    assert_eq!(h.now(), ns(1_000), "woken by `open`");
}

/// Acting middleware whose request step counts its runs and, from the second on, stalls an access while `open` is 0,
/// on a timeline without a next change. Its timer sets `open` at 1 us.
#[sim_regs_macro::model]
pub mod acting_request {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Instant, State};

    /// The description.
    pub struct ActingRequest {}

    struct Model {
        runs: State<u32>,
        open: State<u32>,
    }

    impl Model {
        fn due() -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(1_000_000), true)
        }

        #[on(Self::due())]
        fn opens(&mut self) {
            *self.open = 1;
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(&mut self, _: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            *self.runs += 1;
            if *self.open == 0 && *self.runs >= 2 {
                return Route::answer(Reply::stall_until(&Step::now(true), false));
            }
            Route::pass()
        }
    }
}

/// [`acting_request`]'s rule in a response step, which reads no reply value.
#[sim_regs_macro::model]
pub mod acting_response {
    use sim_periph::access::{Neutral, Request};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct ActingResponse {}

    struct Model {
        runs: State<u32>,
        open: State<u32>,
    }

    impl Model {
        fn due() -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(1_000_000), true)
        }

        #[on(Self::due())]
        fn opens(&mut self) {
            *self.open = 1;
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn response(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
            reply: Reply<u32, BusError>,
        ) -> Reply<u32, BusError> {
            *self.runs += 1;
            if *self.open == 0 && *self.runs >= 2 {
                return Reply::stall_until(&Step::now(true), false);
            }
            reply
        }
    }
}

/// Acting middleware that passes its first access and forwards every later one 4 bytes on.
#[sim_regs_macro::model]
pub mod switch {
    use sim_periph::State;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;

    /// The description.
    pub struct Switch {}

    struct Model {
        seen: State<u32>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            *self.seen += 1;
            if *self.seen >= 2 {
                return Route::forward(req.with_addr(req.addr() + 4));
            }
            Route::pass()
        }
    }
}

/// Pure-looking middleware behind a [`switch`]: its request step stalls an access of `SRAM + 4` while `open` is 0,
/// on a timeline without a next change, and passes any other. Its timer sets `open` at 1 us.
#[sim_regs_macro::model]
pub mod far_gate {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{Instant, State};

    /// The description.
    pub struct FarGate {}

    struct Model {
        open: State<u32>,
    }

    impl Model {
        fn due() -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(1_000_000), true)
        }

        #[on(Self::due())]
        fn opens(&mut self) {
            *self.open = 1;
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
        ) -> Route<Neutral> {
            if req.addr() == super::SRAM + 4 && *self.open == 0 {
                return Route::answer(Reply::stall_until(&Step::now(true), false));
            }
            Route::pass()
        }
    }
}

/// [`far_gate`]'s rule in a response step.
#[sim_regs_macro::model]
pub mod far_back_gate {
    use sim_periph::access::{Neutral, Request};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct FarBackGate {}

    struct Model {
        open: State<u32>,
    }

    impl Model {
        fn due() -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(1_000_000), true)
        }

        #[on(Self::due())]
        fn opens(&mut self) {
            *self.open = 1;
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn response(
            &mut self,
            _: &mut Effects<'_>,
            (): (),
            req: &Request<Neutral>,
            reply: Reply<u32, BusError>,
        ) -> Reply<u32, BusError> {
            if req.addr() == super::SRAM + 4 && *self.open == 0 {
                return Reply::stall_until(&Step::now(true), false);
            }
            reply
        }
    }
}

/// The two reads of `SRAM` in `h`: the walk's, which passes, and the call's, which stalls in a step and is woken by
/// the step's timer at 1 us, where it answers 0.
fn read_twice_through_a_call(mut h: Harness) {
    assert_eq!(
        h.access(Request::read(SRAM)),
        Reply::ok(0),
        "the walk: passed"
    );
    assert_eq!(h.now(), Instant::ZERO);
    assert_eq!(
        h.access(Request::read(SRAM)),
        Reply::ok(0),
        "the call: stalled, then woken"
    );
    assert_eq!(h.now(), ns(1_000), "woken by `open`");
}

/// A harness with memory at `SRAM`, the middleware in front of it and their parts added by `join`.
fn behind(join: impl FnOnce(crate::HarnessBuilder) -> crate::HarnessBuilder) -> Harness {
    join(Harness::default().at(SRAM, crate::Memory::new(0x10)))
        .build()
        .expect("the harness builds")
}

/// A request step that acts in the walk runs again in the place's call, where it stalls on a count it wrote itself:
/// the call hands its reads, and its timer's write of `open` wakes the read.
#[test]
fn an_acting_request_step_that_stalls_in_a_call_hands_its_reads() {
    let step = acting_request::ActingRequest::default();
    let front = step.middleware();
    read_twice_through_a_call(behind(|b| b.with(SRAM..SRAM + 0x10, front).join(step)));
}

/// [`an_acting_request_step_that_stalls_in_a_call_hands_its_reads`] with the step's response step.
#[test]
fn an_acting_response_step_that_stalls_in_a_call_hands_its_reads() {
    let step = acting_response::ActingResponse::default();
    let front = step.middleware();
    read_twice_through_a_call(behind(|b| b.with(SRAM..SRAM + 0x10, front).join(step)));
}

/// A request step behind a forward that changed since the walk runs fresh in the call: the switch forwards the second
/// read to `SRAM + 4`, where the gate behind it stalls; the call hands the gate's reads.
#[test]
fn a_fresh_request_step_behind_a_changed_forward_hands_its_reads() {
    let (switch, gate) = (switch::Switch::default(), far_gate::FarGate::default());
    let (first, second) = (switch.middleware(), gate.middleware());
    let range = SRAM..SRAM + 0x10;
    read_twice_through_a_call(behind(|b| {
        b.with(range.clone(), first)
            .with(range, second)
            .join(switch)
            .join(gate)
    }));
}

/// [`a_fresh_request_step_behind_a_changed_forward_hands_its_reads`] with the gate's stall in its response step.
#[test]
fn a_fresh_response_step_behind_a_changed_forward_hands_its_reads() {
    let (switch, gate) = (
        switch::Switch::default(),
        far_back_gate::FarBackGate::default(),
    );
    let (first, second) = (switch.middleware(), gate.middleware());
    let range = SRAM..SRAM + 0x10;
    read_twice_through_a_call(behind(|b| {
        b.with(range.clone(), first)
            .with(range, second)
            .join(switch)
            .join(gate)
    }));
}

/// Whether a window open until 1 us is open, read with `fx.value`: the step that reads it reads no cell for it.
pub(crate) fn window_open(fx: &mut sim_periph::model::Effects<'_>) -> bool {
    use sim_periph::time::Step;
    fx.value(&Step::now(true).then_at(Instant::from_ps(1_000_000), false))
}

/// Middleware whose request step stalls an access while the window [`window_open`] says is open, on a
/// timeline without a next change.
#[sim_regs_macro::model]
pub mod window_request_walk {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::Step;

    /// The description.
    pub struct WindowRequestWalk {}

    struct Model {}

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            if crate::machine::held_wake_tests::window_open(fx) {
                return Route::answer(Reply::stall_until(&Step::now(true), false));
            }
            Route::pass()
        }
    }
}

/// Acting middleware whose request step counts its runs and, from the second on, stalls an access while the window
/// [`window_open`] says is open, on a timeline without a next change.
#[sim_regs_macro::model]
pub mod window_request_call {
    use sim_periph::State;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::Step;

    /// The description.
    pub struct WindowRequestCall {}

    struct Model {
        runs: State<u32>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            *self.runs += 1;
            if *self.runs >= 2 && crate::machine::held_wake_tests::window_open(fx) {
                return Route::answer(Reply::stall_until(&Step::now(true), false));
            }
            Route::pass()
        }
    }
}

/// Middleware whose response step stalls an access while the window [`window_open`] says is open, on a
/// timeline without a next change.
#[sim_regs_macro::model]
pub mod window_response_walk {
    use sim_periph::BusError;
    use sim_periph::access::{Neutral, Request};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::Step;

    /// The description.
    pub struct WindowResponseWalk {}

    struct Model {}

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn response(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
            reply: Reply<u32, BusError>,
        ) -> Reply<u32, BusError> {
            if crate::machine::held_wake_tests::window_open(fx) {
                return Reply::stall_until(&Step::now(true), false);
            }
            reply
        }
    }
}

/// Acting middleware whose response step counts its runs and, from the second on, stalls an access while the window
/// [`window_open`] says is open, on a timeline without a next change.
#[sim_regs_macro::model]
pub mod window_response_call {
    use sim_periph::access::{Neutral, Request};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::Step;
    use sim_periph::{BusError, State};

    /// The description.
    pub struct WindowResponseCall {}

    struct Model {
        runs: State<u32>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn response(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
            reply: Reply<u32, BusError>,
        ) -> Reply<u32, BusError> {
            *self.runs += 1;
            if *self.runs >= 2 && crate::machine::held_wake_tests::window_open(fx) {
                return Reply::stall_until(&Step::now(true), false);
            }
            reply
        }
    }
}

/// A stall a middleware step answers repeats at the expiry of a timeline value the step read: the step stalls while
/// a window open until 1 us is open, on a timeline without a next change, and no cell it read changes; the read of
/// `SRAM` repeats at 1 us and passes. In a walk, a step that stalls from its first run; in a call, one that stalls
/// from its second, after a read through the walk at 0; each for a request step and for a response step.
#[test]
fn a_middleware_stall_on_a_timeline_read_repeats_at_its_expiry() {
    fn at_the_expiry(mut h: Harness, walked_first: bool) {
        if walked_first {
            assert_eq!(
                h.access(Request::read(SRAM)),
                Reply::ok(0),
                "the walk: passed"
            );
            assert_eq!(h.now(), Instant::ZERO);
        }
        assert_eq!(h.access(Request::read(SRAM)), Reply::ok(0));
        assert_eq!(h.now(), ns(1_000), "repeated at the window's expiry");
    }
    let range = SRAM..SRAM + 0x10;
    let step = window_request_walk::WindowRequestWalk::default();
    let front = step.middleware();
    at_the_expiry(behind(|b| b.with(range.clone(), front).join(step)), false);
    let step = window_request_call::WindowRequestCall::default();
    let front = step.middleware();
    at_the_expiry(behind(|b| b.with(range.clone(), front).join(step)), true);
    let step = window_response_walk::WindowResponseWalk::default();
    let front = step.middleware();
    at_the_expiry(behind(|b| b.with(range.clone(), front).join(step)), false);
    let step = window_response_call::WindowResponseCall::default();
    let front = step.middleware();
    at_the_expiry(behind(|b| b.with(range, front).join(step)), true);
}
