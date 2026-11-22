//! Held accesses (`held.rs`): the rules of a hold, and the core held by its access on a machine with a CPU at
//! 100 MHz and a [`Slow`] model whose bus clock runs at 25 MHz (SP4-TIME's cases).

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_periph::{BusError, Freq, HoldIndex, Instant, SimDuration, Size};
use sim_periph_generic::FixedClock;
use sim_profile::Counter;
use sim_types::track::{self, Completion};

use crate::description::{Flatten, Register, TestCorePart, TestPort};
use crate::harness::{Bytes, Log, TestAccess, TestMemory};
use crate::held::{
    EventsThere, Held, Hold, Holder, Keep, ListingId, Step, Stopped, TestHold, TestId,
};
use crate::{BusMatrix, Component, Composite, Machine, Memory, MemoryBlock, SnapshotError};
use prober::Prober;
use sim_periph::access::{MasterPort, Neutral, Request};
use slow::Slow;

const FLASH: u32 = 0x0800_0000;
const SLOW: u32 = 0x4000_0000;

const fn ns(v: u64) -> Instant {
    Instant::from_ps(v * 1_000)
}

// ---------------------------------------------------------------- the rules of a hold

#[test]
fn a_hold_ends_where_its_completion_says() {
    let at = Hold::new(Completion::At(Some(ns(5))), ns(1), None);
    assert!(!at.repeats(), "a latency completes");
    assert_eq!(at.ends(), Some(ns(5)));
    let repeat = Hold::new(Completion::Repeat(Some(ns(7))), ns(1), None);
    assert!(repeat.repeats(), "a stall repeats");
    assert_eq!(repeat.ends(), Some(ns(7)));
    assert_eq!(
        Hold::new(Completion::At(None), ns(1), None).ends(),
        None,
        "a latency on a stopped clock"
    );
}

#[test]
fn a_stall_repeated_in_its_own_instant_that_asks_for_it_again_waits() {
    let now = ns(3);
    let first = Hold::new(Completion::Repeat(Some(now)), now, None);
    assert_eq!(
        first.ends(),
        Some(now),
        "the first repeat is in its own instant"
    );
    let again = Hold::new(Completion::Repeat(Some(now)), now, Some(now));
    assert_eq!(again.ends(), None, "a second one waits for a change");
    let later = Hold::new(Completion::Repeat(Some(ns(4))), now, Some(now));
    assert_eq!(
        later.ends(),
        Some(ns(4)),
        "a later instant is no repeat in place"
    );
    let elsewhere = Hold::new(Completion::Repeat(Some(now)), now, Some(ns(2)));
    assert_eq!(
        elsewhere.ends(),
        Some(now),
        "the last repeat was in another instant"
    );
    let latency = Hold::new(Completion::At(Some(now)), now, Some(now));
    assert_eq!(latency.ends(), Some(now), "only a stall repeats");
}

#[test]
fn the_events_before_the_end_of_a_hold_come_first() {
    let hold = Hold::new(Completion::At(Some(ns(10))), ns(0), None);
    let end = ns(100);
    assert_eq!(
        hold.step(Some(ns(9)), end, EventsThere::After),
        Step::Instant(ns(9))
    );
    assert_eq!(
        hold.step(Some(ns(10)), end, EventsThere::After),
        Step::Ends(ns(10)),
        "the CPU acts before the events at its instant"
    );
    assert_eq!(
        hold.step(Some(ns(10)), end, EventsThere::Before),
        Step::Instant(ns(10)),
        "a harness access comes after them"
    );
    assert_eq!(hold.step(None, end, EventsThere::After), Step::Ends(ns(10)));
    assert_eq!(
        hold.step(None, ns(9), EventsThere::After),
        Step::Done,
        "the run ends first"
    );
    let waits = Hold::new(Completion::Repeat(None), ns(0), None);
    assert_eq!(waits.step(Some(ns(1)), end, EventsThere::After), Step::Wait);
}

/// The listing kept as bit `i`.
fn bit(i: u32) -> ListingId {
    ListingId::Bit(HoldIndex::free((1 << i) - 1).unwrap())
}

/// `held` with the 63 bits taken by listings of the test core, in bit order: their holders.
fn all_bits_listed(held: &mut Held) -> Vec<Holder> {
    let bits: Vec<_> = (0..sim_periph::HOLD_BITS)
        .map(|_| Holder::Test(held.test_id()))
        .collect();
    for (i, &holder) in (0..).zip(&bits) {
        assert_eq!(held.listing(holder).id, bit(i), "the lowest free bit");
    }
    bits
}

/// A listing's name is unique among the live listings: the lowest free of the 63 bits while one is free, and past
/// them an id from a counter that wraps and skips an id a live listing has; a holder keeps its own listing.
#[test]
fn a_listing_id_skips_an_id_still_live() {
    let mut held = Held::default();
    let _ = all_bits_listed(&mut held);
    held.last_over = u32::MAX;
    assert_eq!(
        held.listing(Holder::Cpu).id,
        ListingId::Over(0),
        "the counter wraps"
    );
    held.last_over = u32::MAX;
    let test = Holder::Test(held.test_id());
    assert_eq!(
        held.listing(test).id,
        ListingId::Over(1),
        "0 is live: skipped"
    );
    let own = held.listing(Holder::Cpu).id;
    assert_eq!(own, ListingId::Over(0), "the holder's own listing");
    assert_eq!(held.end_listing(Holder::Cpu), Some(ListingId::Over(0)));
    assert_eq!(held.listing_id(Holder::Cpu), None, "ended");
    assert_eq!(held.listing_id(test), Some(ListingId::Over(1)));
}

/// An ended listing frees its bit, once, for the next listing.
#[test]
fn an_ended_listing_frees_its_bit() {
    let mut held = Held::default();
    let bits = all_bits_listed(&mut held);
    assert_eq!(held.end_listing(bits[5]), Some(bit(5)));
    assert_eq!(held.end_listing(bits[5]), None, "ended once");
    let next = Holder::Test(held.test_id());
    assert_eq!(
        held.listing(next).id,
        bit(5),
        "an ended listing's bit is free again"
    );
}

#[test]
fn a_kept_bus_access_completes_inside_its_action() {
    let kept = crate::host::kept_timing;
    let marker = track::put_timed(Ok(4), Completion::At(Some(ns(9))));
    assert_eq!(
        kept(Err(marker)),
        Ok(4),
        "DV4-kept-bus-timing: no latency added"
    );
    let marker = track::put_timed(Ok(0), Completion::Repeat(Some(ns(9))));
    assert_eq!(
        kept(Err(marker)),
        Err(BusError::Denied),
        "DV4-kept-bus-timing: a stall answers the bus error"
    );
    assert_eq!(track::take_timed(), None, "taken");
    assert_eq!(kept(Ok(3)), Ok(3));
    assert_eq!(kept(Err(BusError::Unmapped)), Err(BusError::Unmapped));
}

// ---------------------------------------------------------------- the core held by its access

/// The register list of a [`Slow`].
macro_rules! slow_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DR @ 0x0 reset 0x0 { V @ 0:32 ro; }
            STAMP @ 0x4 reset 0x0 { V @ 0:32 rw; }
            KEY @ 0x8 reset 0x0 { V @ 0:32 rw; }
            LAT @ 0xC reset 0x0 { V @ 0:32 rw; }
            CR @ 0x10 reset 0x0 { V @ 0:32 rw; }
            HUNG @ 0x14 reset 0x0 { V @ 0:32 rw; }
            RS @ 0x18 reset 0x0 { V @ 0:32 ro; }
            AGAIN @ 0x1C reset 0x0 { V @ 0:32 rw; }
            LA @ 0x20 reset 0x0 { V @ 0:32 ro; }
            LB @ 0x24 reset 0x0 { V @ 0:32 ro; }
            SL @ 0x28 reset 0x0 { V @ 0:32 ro; }
            TK @ 0x2C reset 0x0 { V @ 0:32 ro; }
        } }
    };
}

/// `DR` pops a count and answers after `LAT` edges of the bus clock; `STAMP` records the instant of each write and
/// its value; `KEY` stalls until the busy time `CR` started has passed (`FLASH_CR` on a busy bank); `HUNG` stalls on
/// a timeline without a next change; `RS` is a read (`&self`) that stalls while busy; `AGAIN` stalls until the busy
/// time has passed, then on a timeline that already has the value, every time; `LA` and `LB` answer after three
/// edges and one edge; `SL` stalls while busy, then answers after one edge; `TK` answers the tick count after one
/// edge. A tick every 50 ns puts events into every hold.
#[sim_regs_macro::model(regs = slow_regs)]
pub mod slow {
    use sim_periph::model::Reply;
    use sim_periph::time::{Clock, Latency, Now, Seek, Stamp, Step, Timeline};
    use sim_periph::{BusError, Instant, Polled, SimDuration, State};

    /// The description.
    pub struct Slow {}

    struct Model {
        pub bus: Polled<Clock>,
        pops: State<u32>,
        stamps: State<Vec<(u64, u32)>>,
        busy_end: State<u64>,
        attempts: State<u32>,
        keyed: State<u32>,
        hung: State<u32>,
        /// The attempts of `AGAIN`, and the instants of its first and its last, recorded without a read of the time.
        again: State<u32>,
        first_again: Stamp,
        last_again: Stamp,
        ticks: State<u32>,
    }

    impl Model {
        /// The tick count, one more at the next multiple of 50 ns.
        fn tick_due(&self) -> impl Timeline<Value = u32> {
            let next = *self.ticks + 1;
            Step::now(*self.ticks).then_at(Instant::from_ps(u64::from(next) * 50_000), next)
        }

        #[on(self.tick_due())]
        fn tick(&mut self) {
            *self.ticks += 1;
        }

        #[read(LA)]
        fn la(&self) -> Reply<u32, BusError> {
            Reply::ok(1).after(Latency::edges(&*self.bus, 3))
        }

        #[read(LB)]
        fn lb(&self) -> Reply<u32, BusError> {
            Reply::ok(2).after(Latency::edges(&*self.bus, 1))
        }

        #[read(TK)]
        fn tk(&self) -> Reply<u32, BusError> {
            Reply::ok(*self.ticks).after(Latency::edges(&*self.bus, 1))
        }

        #[read(SL)]
        fn sl(&self) -> Reply<u32, BusError> {
            if self.is_busy() {
                return Reply::stall_until(&self.busy(), false);
            }
            Reply::ok(3).after(Latency::edges(&*self.bus, 1))
        }

        /// Busy until the end `CR` started.
        fn busy(&self) -> impl Seek<Value = bool> {
            Step::now(true).then_at(Instant::from_ps(*self.busy_end), false)
        }

        /// Whether busy now, through the value of the busy timeline: a stalling attempt reads no instant itself.
        fn is_busy(&self) -> bool {
            Now::default().value(&self.busy())
        }

        #[read(DR)]
        fn pop(&mut self) -> Reply<u32, BusError> {
            *self.pops += 1;
            Reply::ok(*self.pops).after(Latency::edges(&*self.bus, *self.lat.v))
        }

        #[write(STAMP)]
        fn stamp(&mut self, req: SlowStampWrite) {
            let at = Now::default().instant().as_ps();
            self.stamps.push((at, req.written().bits()));
        }

        #[write(CR)]
        fn start(&mut self, req: SlowCrWrite) {
            let ns = req.written().bits();
            let now = Now::default().instant();
            let end = now.checked_add(SimDuration::from_ps(u64::from(ns) * 1000));
            *self.busy_end = end.unwrap_or(now).as_ps();
        }

        #[write(KEY)]
        fn key(&mut self) -> Reply<(), BusError> {
            if self.is_busy() {
                *self.attempts += 1;
                return Reply::stall_until(&self.busy(), false);
            }
            *self.keyed += 1;
            Reply::ok(())
        }

        #[write(HUNG)]
        fn hung(&mut self) -> Reply<(), BusError> {
            *self.hung += 1;
            Reply::stall_until(&Step::now(true), false)
        }

        /// A read that could be a memo (`&self`, no read of the time): while `CR` set a busy time, it stalls until
        /// that time has passed, and at the repeat again, in its own instant, with nothing it read changed.
        #[read(RS)]
        fn rs(&self) -> Reply<u32, BusError> {
            if *self.busy_end != 0 {
                return Reply::stall_until(&self.busy(), false);
            }
            Reply::ok(0x55)
        }

        #[write(AGAIN)]
        fn again(&mut self) -> Reply<(), BusError> {
            // The stamps record the attempt's instant as writes: the attempt reads no time, so its hold repeats where
            // its stalls say, not at a change of the time; and it reads no cell a later attempt writes (the first
            // stamp is written once), so two held attempts don't wake each other.
            *self.again += 1;
            if self.first_again.is_none() {
                self.first_again.record();
            }
            self.last_again.record();
            if self.is_busy() {
                return Reply::stall_until(&self.busy(), false);
            }
            Reply::stall_until(&Step::now(true), true)
        }

        /// What the model saw.
        pub(crate) fn seen(&self) -> Seen {
            Seen {
                pops: *self.pops,
                stamps: (*self.stamps).clone(),
                attempts: *self.attempts,
                keyed: *self.keyed,
                hung: *self.hung,
                again: Again {
                    attempts: *self.again,
                    first: (*self.first_again).map(Instant::as_ps),
                    last: (*self.last_again).map(Instant::as_ps),
                },
                ticks: *self.ticks,
            }
        }
    }

    /// What a [`Slow`] saw.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub(crate) struct Seen {
        pub(crate) pops: u32,
        /// The instant (ps) and value of each write of `STAMP`.
        pub(crate) stamps: Vec<(u64, u32)>,
        pub(crate) attempts: u32,
        pub(crate) keyed: u32,
        pub(crate) hung: u32,
        pub(crate) again: Again,
        pub(crate) ticks: u32,
    }

    /// The attempts of `AGAIN`, and the instants (ps) of the first and the last.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) struct Again {
        pub(crate) attempts: u32,
        pub(crate) first: Option<u64>,
        pub(crate) last: Option<u64>,
    }
}

/// A bus master of the kept `bus` parameter (`DV3-test-model-bus`): at 100 ns it reads the [`Slow`]'s `RS` and keeps
/// the answer.
#[sim_regs_macro::model]
pub mod prober {
    use sim_periph::time::{Now, Step, Timeline};
    use sim_periph::{Bus, BusError, Instant, MasterAccess, Size, State, access::NeutralAttrs};
    use sim_types::Addr;

    /// The description.
    pub struct Prober {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        /// The instant (ps) of the read.
        #[default(100_000)]
        at: State<u64>,
        answers: State<Vec<Result<u32, BusError>>>,
    }

    impl Model {
        /// Rises at the instant of the read.
        fn due(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(*self.at), true)
        }

        #[on(self.due())]
        fn probe(&mut self, bus: &mut dyn Bus) {
            let access = MasterAccess {
                addr: Addr::new(super::SLOW + 0x18),
                size: Size::Word,
                now: Now::default().instant(),
                attrs: NeutralAttrs::PRIVILEGED,
            };
            self.answers.push(bus.on(()).read(access));
        }

        /// The answers of the reads.
        pub(crate) fn answers(&self) -> Vec<Result<u32, BusError>> {
            (*self.answers).clone()
        }
    }
}

/// A CPU at 100 MHz with 4 KiB of flash, a [`Slow`] on a 25 MHz bus clock, and a [`Prober`], the core's two ports
/// and the prober's on a matrix.
#[derive(Composite)]
struct Rig {
    hclk: FixedClock,
    pclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    slow: Slow,
    prober: Prober,
}

// Thumb encodings (r0 holds `SLOW`).
const LDR_R1_DR: u16 = 0x6801;
const STR_R1_STAMP: u16 = 0x6041;
const MOVS_R2_1: u16 = 0x2201;
const STR_R2_KEY: u16 = 0x6082;
const STR_R2_STAMP: u16 = 0x6042;
const STR_R2_HUNG: u16 = 0x6142;
const LDR_R1_RS: u16 = 0x6981;
const STR_R2_AGAIN: u16 = 0x61C2;

/// SP4-TIME's firmware: `ldr r1, [DR]`; `str r1, [STAMP]`; `str 1, [KEY]`; `str 1, [STAMP]`; `str 1, [HUNG]`;
/// `str 1, [STAMP]`.
const SPIKE: &[u16] = &[
    LDR_R1_DR,
    STR_R1_STAMP,
    MOVS_R2_1,
    STR_R2_KEY,
    STR_R2_STAMP,
    STR_R2_HUNG,
    STR_R2_STAMP,
];

/// The image of `ops` after the vector table and `mov.w r0, #SLOW`, ending in `b .`.
fn image(ops: &[u16]) -> Vec<u8> {
    let mut bytes = vec![
        0x00, 0x10, 0x00, 0x20, 0x09, 0x00, 0x00, 0x08, 0x4f, 0xf0, 0x80, 0x40,
    ];
    for op in ops.iter().chain(&[0xe7fe]) {
        bytes.extend(op.to_le_bytes());
    }
    bytes
}

/// The rig running `ops` with `lat` in `LAT` and `busy` ns in `CR` (set by the debugger before the run), built with
/// `options`.
fn rig_with(ops: &[u16], (lat, busy): (u32, u32), options: crate::BuildOptions) -> Machine {
    let hclk = FixedClock::builder()
        .freq(Freq::hz(100_000_000).unwrap())
        .build();
    let pclk = FixedClock::builder()
        .freq(Freq::hz(25_000_000).unwrap())
        .build();
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let (flash, slow, prober) = (
        MemoryBlock::new(Memory::flash(0x1000)),
        Slow::default(),
        Prober::default(),
    );
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(sim_cortex_m::CorePort::CAhb));
    matrix.input(cpu.port(sim_cortex_m::CorePort::SAhb));
    matrix.input(prober.port(()));
    hclk.clock().to(cpu.processor_clock());
    pclk.clock().to(slow.bus());
    matrix.output(FLASH..FLASH + 0x1000).to(&flash);
    matrix.output(SLOW..SLOW + 0x400).to(&slow);
    let rig = Rig {
        hclk,
        pclk,
        cpu,
        matrix,
        flash,
        slow,
        prober,
    };
    let mut m = Machine::build_with(&rig, options).unwrap();
    assert!(m.write_memory(FLASH, &image(ops)));
    for (off, v) in [(0xC, lat), (0x10, busy)] {
        debug_write(&mut m, SLOW + off, v);
    }
    m
}

fn rig(ops: &[u16], lat: u32, busy: u32) -> Machine {
    rig_with(ops, (lat, busy), crate::BuildOptions::new())
}

fn debug_write(m: &mut Machine, addr: u32, v: u32) {
    m.with_cx(|sys, cx| sys.debug(cx, (addr, Size::Word), Some(v)))
        .unwrap();
}

/// The attempts of `AGAIN` and the instants (ps) of the first and the last.
const fn tried(attempts: u32, first: u64, last: u64) -> slow::Again {
    slow::Again {
        attempts,
        first: Some(first),
        last: Some(last),
    }
}

fn seen(m: &Machine) -> slow::Seen {
    m.model(m.find::<Slow>("slow").unwrap()).seen()
}

fn run(m: &mut Machine, ns: u64) {
    m.run_for(SimDuration::from_ps(ns * 1000)).unwrap();
}

#[test]
fn spike_time_cases() {
    // The read: without a latency the store after it is at 30 ns; with three edges of the 25 MHz clock after the
    // `ldr` at 10 ns, the next instruction starts at the third edge, 120 ns.
    let mut fast = rig(SPIKE, 0, 0);
    run(&mut fast, 2_000);
    assert_eq!(seen(&fast).stamps[0], (ns(30).as_ps(), 1));
    let mut slow = rig(SPIKE, 3, 0);
    run(&mut slow, 2_000);
    let s = seen(&slow);
    assert_eq!(s.pops, 1, "one pop");
    assert_eq!(
        s.stamps[0],
        (ns(120).as_ps(), 1),
        "the popped value, after the latency"
    );
    // The `FLASH_CR`-like stall: busy until 1 us, one stalled attempt, the repeat at 1 us keys, the next store at
    // 1020 ns.
    let mut stall = rig(SPIKE, 0, 1_000);
    run(&mut stall, 3_000);
    let s = seen(&stall);
    assert_eq!((s.attempts, s.keyed), (1, 1));
    assert_eq!(s.stamps[1], (ns(1_020).as_ps(), 1));
}

/// A stall without a known next change holds the core: the run reaches its end, the instruction after it never runs.
#[test]
fn a_stall_without_a_known_change_holds_the_core() {
    let mut m = rig(SPIKE, 0, 0);
    run(&mut m, 3_000);
    let s = seen(&m);
    assert_eq!(s.hung, 1, "one attempt");
    assert_eq!(s.stamps.len(), 2, "the store after `HUNG` not made");
    assert!(m.sys.held.cpu.is_some_and(|hold| hold.ends().is_none()));
    assert_eq!(m.now(), ns(3_000));
}

/// `movs r3, #1`; `lsls r3, r3, #10`; `ldr r1, [r0, r3]`: a load of `SLOW + 0x400`, past the [`Slow`]'s window,
/// where nothing is placed.
const LDR_PAST_SLOW: &[u16] = &[0x2301, 0x029B, 0x58C1];

/// A bus error without a timed answer holds nothing: the load is a precise `BusFault` at once, which records its
/// address (`BFSR.PRECISERR` and `BFSR.BFARVALID` [DDI0553 rB.z §D1.2.7 p.1467-1469], `BFAR` [DDI0553 rB.z §D1.2.6
/// p.1466]).
#[test]
fn a_bus_error_without_a_timed_answer_faults_at_once() {
    const CFSR: u32 = 0xE000_ED28;
    const BFAR: u32 = 0xE000_ED38;
    const PRECISERR_BFARVALID: u32 = 1 << 9 | 1 << 15;
    let mut m = rig(LDR_PAST_SLOW, 0, 0);
    run(&mut m, 1_000);
    assert_eq!(m.sys.held.cpu, None, "the CPU not held");
    let read = |m: &mut Machine, addr| {
        m.with_cx(|sys, cx| sys.debug(cx, (addr, Size::Word), None))
            .unwrap()
    };
    assert_eq!(
        read(&mut m, CFSR) & PRECISERR_BFARVALID,
        PRECISERR_BFARVALID
    );
    assert_eq!(read(&mut m, BFAR), SLOW + 0x400);
}

/// `W4-3`: a stall is never memoized: the repeat of a `&self` read at the end of the busy time calls the read again,
/// though nothing it read changed, and its fresh answer, a stall in its own instant again, holds the core; a memo
/// would serve the attempt's 0 to the store after it.
#[test]
fn a_stall_is_never_memoized() {
    let mut m = rig(&[LDR_R1_RS, STR_R1_STAMP], 0, 1_000);
    run(&mut m, 2_000);
    assert_eq!(seen(&m).stamps, [], "the store after the read not made");
    let waits = Hold::new(Completion::Repeat(None), ns(1_000), None);
    assert_eq!(m.sys.held.cpu, Some(waits));
}

/// A run that stalls on its first access ran no instruction, and the core retires nothing while the access holds
/// it: a debugger's `DHCSR` read during the hold sees no instruction retired since the halted read at the
/// stalling `ldr`, and a read once the `ldr` and the store after it ran sees them [DDI0553 rB.z §D1.2.39 p.1532].
#[test]
fn a_dhcsr_read_during_a_held_access_sees_no_retired_cycles() {
    const DHCSR: u32 = 0xE000_EDF0;
    const DEBUG: u32 = 0xA05F_0001;
    const S_RETIRE_ST: u32 = 1 << 24;
    let retired = |m: &mut Machine| {
        let dhcsr = m.with_cx(|sys, cx| sys.debug(cx, (DHCSR, Size::Word), None));
        dhcsr.unwrap() & S_RETIRE_ST != 0
    };
    // `ldr r1, [SL]` (stalls while busy, until 1 us); `str r1, [STAMP]`.
    let mut m = rig(&[0x6A81, STR_R1_STAMP], 0, 1_000);
    // A breakpoint on the `ldr`, after `mov.w r0, #SLOW` (`FP_COMP0`, `FP_CTRL` [DDI0553 rB.z §D1.2.109 p.1654]).
    for (addr, v) in [
        (DHCSR, DEBUG),
        (0xE000_2008, (FLASH + 12) | 1),
        (0xE000_2000, 0b11),
    ] {
        debug_write(&mut m, addr, v);
    }
    run(&mut m, 100);
    assert!(retired(&mut m), "the halted read: the `mov.w` retired");
    debug_write(&mut m, DHCSR, DEBUG);
    run(&mut m, 400);
    assert!(m.sys.held.cpu.is_some(), "the `ldr` held until 1 us");
    assert!(!retired(&mut m), "a read during the hold");
    // Workaround of a divergence (a backlog item): the `ldr` runs again at the hold's end and the core halts at its
    // breakpoint again, where hardware takes an FPB match once, instead of the instruction, and then executes it
    // with its stall [DDI0553 rB.z §B13.4 p.323 (RWJFB), §E2.1.407 p.2082-2083]. The test turns the breakpoint off.
    debug_write(&mut m, 0xE000_2000, 0b10);
    run(&mut m, 1_500);
    assert_eq!(seen(&m).stamps.len(), 1, "the store after the `ldr`");
    assert!(retired(&mut m), "a read after the `ldr` retired");
}

/// `adds r0, #4`; `movs r1, #7`; `movs r2, #1`; `stm r0!, {r1, r2}` (`STAMP`, then `KEY`); `subs r0, #8`;
/// `str r2, [r0]` (`STAMP`).
const STM: &[u16] = &[0x3004, 0x2107, MOVS_R2_1, 0xC006, 0x3808, 0x6002];

/// An `STM` stalled on its second access repeats the whole instruction at the repeat, its first access included
/// (promises.md "Accesses"), and its base register is written back once.
#[test]
fn a_stalled_stm_repeats_its_first_access() {
    let mut m = rig(STM, 0, 1_000);
    run(&mut m, 2_000);
    let s = seen(&m);
    assert_eq!((s.attempts, s.keyed), (1, 1));
    let values: Vec<u32> = s.stamps.iter().map(|&(_, v)| v).collect();
    assert_eq!(
        values,
        [7, 7, 1],
        "the first access twice, then the store after the STM"
    );
    assert_eq!(
        s.stamps[1].0,
        ns(1_000).as_ps(),
        "the repeat at the end of the busy time"
    );
}

/// `movs r3, #0x20`; `adds r3, r3, r0`; `ldm r3!, {r1, r2}` (`LA`, then `LB`); `str r2, [STAMP]`.
const LDM: &[u16] = &[0x2320, 0x181B, 0xCB06, STR_R2_STAMP];

/// The accesses of one instruction that wait out latencies run in sequence (promises.md "Accesses", `held.rs`): the
/// second access reaches its target at the first one's completion, and the next instruction starts at the first CPU
/// cycle at or after the second completion.
///
/// On a window: the `ldm` at 30 ns reaches `LA`, which completes at its third edge of the 25 MHz clock (120 ns); `LB`
/// is reached there and completes at its next edge (160 ns), where the `str` after the `ldm` stores `LB`'s value.
///
/// Through an interconnect ([`Chained`]): `ldm r0!, {r1, r2}` over `A` (two edges of [`lag::Lag`]) and `B` (two
/// [`lag::Lag`]s in a row, four edges): `A` is reached two edges after the `ldm`'s start, `B` four edges after `A`, and
/// the stamp after the `ldm` at the first cycle at or after `B`; in the interpreter as compiled. With the middleware's
/// clock at 80 MHz (an edge every 12.5 ns), `A` completes between two CPU cycles, and `B` is reached there, not at
/// the next cycle.
#[test]
fn two_latencies_of_one_instruction_run_in_sequence() {
    let mut m = rig(LDM, 0, 0);
    run(&mut m, 1_000);
    assert_eq!(
        seen(&m).stamps,
        [(ns(160).as_ps(), 2)],
        "the value of `LB`, stored at its completion after `LA`'s"
    );
    let t0 = ldm_start();
    let s = both(A, &[LDM_R0_R1_R2]);
    let ta = edge(t0, 2);
    assert_eq!(s.a, [(ta, false, 1)], "A two edges after the start, once");
    let tb = edge(ta, 4);
    assert_eq!(s.b, [(tb, false, 1)], "B four edges after A, once");
    assert_eq!(
        s.s,
        [(cycle(tb), true, 1)],
        "the next instruction at B's completion, r1 = A's value"
    );
    let program = chained_program(A, &[LDM_R0_R1_R2]);
    let mut m = chained_at(
        sim_engine::EngineConfig::compile_first(),
        &program,
        80_000_000,
    );
    run(&mut m, 2_000);
    let s = recs(&m);
    let every = |t: u64, n: u64| (t / 12_500 + n) * 12_500;
    let (ta, tb) = (every(t0, 2), every(every(t0, 2), 4));
    assert_ne!(ta, cycle(ta), "A completes between two cycles");
    assert_eq!(
        (s.a[0].0, s.b[0].0),
        (ta, tb),
        "B reached at A's completion"
    );
    assert_eq!(s.s[0].0, cycle(tb));
}

// ---------------------------------------------------------------- an instruction stopped by a latency

/// One read-write word at 0x0.
macro_rules! rec_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            REG @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A word that records each access: a read pops a count (its value), a write keeps its value; both with the instant
/// the access reached it.
#[sim_regs_macro::model(regs = rec_regs)]
pub(crate) mod rec {
    use sim_periph::model::Reply;
    use sim_periph::time::Now;
    use sim_periph::{BusError, State};

    /// The description.
    pub struct Rec {}

    struct Model {
        pops: State<u32>,
        seen: State<Vec<(u64, bool, u32)>>,
    }

    impl Model {
        #[read(REG)]
        fn pop(&mut self) -> Reply<u32, BusError> {
            *self.pops += 1;
            let v = *self.pops;
            self.seen.push((Now::default().instant().as_ps(), false, v));
            Reply::ok(v)
        }

        #[write(REG)]
        fn put(&mut self, req: RecRegWrite) {
            let v = req.written().bits();
            self.seen.push((Now::default().instant().as_ps(), true, v));
        }

        /// The accesses: instant (ps), whether a write, and the value.
        pub(crate) fn seen(&self) -> Vec<(u64, bool, u32)> {
            (*self.seen).clone()
        }
    }
}

/// A word whose every write stalls on a timeline that already has its value (the [`Slow`]'s `AGAIN` without its busy
/// time): it counts the attempts and stamps the last one's instant, recorded without a read of the time.
#[sim_regs_macro::model(regs = rec_regs)]
pub(crate) mod again {
    use sim_periph::model::Reply;
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct Again {}

    struct Model {
        attempts: State<u32>,
        last: Stamp,
    }

    impl Model {
        #[write(REG)]
        fn again(&mut self) -> Reply<(), BusError> {
            *self.attempts += 1;
            self.last.record();
            Reply::stall_until(&Step::now(true), true)
        }

        /// The attempts and the instant of the last one.
        pub(crate) fn tried(&self) -> (u32, Option<Instant>) {
            (*self.attempts, *self.last)
        }
    }
}

/// A word whose value flips from 0 to 1 at 95 ns, a timer event of its own; writes are ignored.
#[sim_regs_macro::model(regs = rec_regs)]
pub(crate) mod flips {
    use sim_periph::model::Reply;
    use sim_periph::time::{Step, Timeline};
    use sim_periph::{BusError, Instant, State};

    /// The description.
    pub struct Flips {}

    struct Model {
        v: State<u32>,
        /// The instant (ps) of the flip.
        #[default(95_000)]
        at: State<u64>,
    }

    impl Model {
        /// Rises at the instant of the flip.
        fn due(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(*self.at), true)
        }

        #[on(self.due())]
        fn flip(&mut self) {
            *self.v = 1;
        }

        #[read(REG)]
        fn value(&self) -> Reply<u32, BusError> {
            Reply::ok(*self.v)
        }

        #[write(REG)]
        fn put(&mut self, _: FlipsRegWrite) {}

        /// The value now.
        pub(crate) fn current(&self) -> u32 {
            *self.v
        }
    }
}

const SRAM: u32 = 0x2000_0000;
/// Untimed.
const U: u32 = 0x3000_0000;
/// Behind one [`lag::Lag`].
const A: u32 = 0x3000_0004;
/// Behind two [`lag::Lag`]s in a row.
const B: u32 = 0x3000_0008;
/// Untimed: the stamp of the instruction after the one under test.
const S: u32 = 0x3000_000C;
/// Behind one [`lag::Lag`], with [`again::Again`] in the word above it.
const C: u32 = 0x3000_0010;
/// Untimed, stalls every write ([`again::Again`]).
const AGAIN_AT: u32 = 0x3000_0014;
/// Behind one [`lag::Lag`], with [`flips::Flips`] in the word above it.
const E: u32 = 0x3000_0018;
/// Untimed, its value flips to 1 at 95 ns ([`flips::Flips`]).
const FLIPS_AT: u32 = 0x3000_001C;
/// A [`Slow`] behind one [`lag::Lag`].
const SLOW_LAGGED: u32 = 0x3100_0000;

/// A CPU at 100 MHz whose S-AHB port a matrix attaches to the [`rec::Rec`]s `U`, `A`, `B`, `S`, and `C`, to an
/// [`again::Again`] above `C`, and to a [`Slow`]; every [`lag::Lag`] and the [`Slow`] count edges of a 25 MHz clock (an
/// edge every 40 ns from 0).
#[derive(Composite)]
struct Chained {
    cpu: CortexM,
    hclk: FixedClock,
    pclk: FixedClock,
    flash: MemoryBlock,
    sram: MemoryBlock,
    u: rec::Rec,
    a: rec::Rec,
    b: rec::Rec,
    s: rec::Rec,
    slow: Slow,
    lag: lag::Lag,
    lag2: lag::Lag,
    c: rec::Rec,
    again: again::Again,
    e: rec::Rec,
    flips: flips::Flips,
    matrix: BusMatrix,
}

/// The [`Chained`] machine in `config`, running `program` from 0x40 behind a vector table (`SysTick`'s handler at
/// 0x80).
fn chained(config: sim_engine::EngineConfig, program: &[u16]) -> Machine {
    chained_at(config, program, 25_000_000)
}

/// [`chained`] with the clock of the [`lag::Lag`]s and the [`Slow`] at `hz`.
fn chained_at(config: sim_engine::EngineConfig, program: &[u16], hz: u64) -> Machine {
    let board = Chained {
        cpu: CortexM::builder().spec(CortexMSpec::CORTEX_M33).build(),
        hclk: FixedClock::builder()
            .freq(Freq::hz(100_000_000).unwrap())
            .build(),
        pclk: FixedClock::builder().freq(Freq::hz(hz).unwrap()).build(),
        flash: MemoryBlock::new(Memory::flash(0x1000)),
        sram: MemoryBlock::new(Memory::ram(0x1000)),
        u: rec::Rec::default(),
        a: rec::Rec::default(),
        b: rec::Rec::default(),
        s: rec::Rec::default(),
        slow: Slow::default(),
        lag: lag::Lag::default(),
        lag2: lag::Lag::default(),
        c: rec::Rec::default(),
        again: again::Again::default(),
        e: rec::Rec::default(),
        flips: flips::Flips::default(),
        matrix: BusMatrix::new(),
    };
    wire_chained(&board);
    let mut options = crate::BuildOptions::new();
    options.jit(config);
    let mut m = Machine::build_with(&board, options).unwrap();
    assert!(m.write_memory(FLASH, &chained_image(program)));
    m
}

/// The clocks and the matrix of `board`.
fn wire_chained(board: &Chained) {
    use sim_cortex_m::CorePort;
    board.hclk.clock().to(board.cpu.processor_clock());
    for clk in [board.lag.clk(), board.lag2.clk()] {
        board.pclk.clock().to(clk);
    }
    board.pclk.clock().to(board.slow.bus());
    let matrix = &board.matrix;
    let c_ahb = matrix.input(board.cpu.port(CorePort::CAhb));
    let s_ahb = matrix.input(board.cpu.port(CorePort::SAhb));
    let output = |at: u32, size: u32| matrix.output(at..at + size);
    output(FLASH, 0x1000).to(&board.flash).from([c_ahb]);
    output(SRAM, 0x1000).to(&board.sram).from([s_ahb]);
    output(U, 4).to(&board.u).from([s_ahb]);
    (output(A, 4).with(board.lag.middleware()))
        .to(&board.a)
        .from([s_ahb]);
    (output(B, 4).with(board.lag.middleware()))
        .with(board.lag2.middleware())
        .to(&board.b)
        .from([s_ahb]);
    output(S, 4).to(&board.s).from([s_ahb]);
    (output(C, 4).with(board.lag.middleware()))
        .to(&board.c)
        .from([s_ahb]);
    output(AGAIN_AT, 4).to(&board.again).from([s_ahb]);
    (output(E, 4).with(board.lag.middleware()))
        .to(&board.e)
        .from([s_ahb]);
    output(FLIPS_AT, 4).to(&board.flips).from([s_ahb]);
    (output(SLOW_LAGGED, 0x400).with(board.lag.middleware()))
        .to(&board.slow)
        .from([s_ahb]);
}

/// The image of `program` at 0x40 behind a vector table (the stack at the end of SRAM, the reset at 0x40), with
/// `SysTick`'s handler at 0x80: it turns `SysTick` off (`r5` holds `SYST_CSR`), stamps `r1`, and returns.
fn chained_image(program: &[u16]) -> Vec<u8> {
    let mut halves = vec![0; 0x20];
    let mut vector = |n: usize, word: u32| {
        halves[2 * n] = (word & 0xFFFF) as u16;
        halves[2 * n + 1] = (word >> 16) as u16;
    };
    vector(0, SRAM + 0x1000);
    vector(1, FLASH + 0x41);
    vector(15, FLASH + 0x81);
    halves.extend_from_slice(program);
    assert!(halves.len() <= 0x40, "the program fits before the handler");
    halves.resize(0x40, 0);
    halves.extend([0x2600, 0x602E, STAMP_R1, 0x4770]);
    halves.iter().flat_map(|h| h.to_le_bytes()).collect()
}

/// `movw rd, #lo; movt rd, #hi`.
fn movw_movt(rd: u16, value: u32) -> [u16; 4] {
    // `imm16` is `imm4:i:imm3:imm8` in the two halfwords.
    let half = |first: u16, imm: u16| {
        [
            first | ((imm >> 11) & 1) << 10 | imm >> 12,
            ((imm >> 8) & 7) << 12 | rd << 8 | (imm & 0xFF),
        ]
    };
    let b = value.to_le_bytes();
    let (lo, hi) = (
        u16::from_le_bytes([b[0], b[1]]),
        u16::from_le_bytes([b[2], b[3]]),
    );
    let [a, b] = half(0xF240, lo);
    let [c, d] = half(0xF2C0, hi);
    [a, b, c, d]
}

/// `b .`
const SPIN: u16 = 0xE7FE;
/// `str r1, [r7]` (`r7` = `S`).
const STAMP_R1: u16 = 0x6039;
/// `ldm r0!, {r1, r2}`.
const LDM_R0_R1_R2: u16 = 0xC806;
/// `ldm r0!, {r1, r2, r3}`.
const LDM_R0_R1_R2_R3: u16 = 0xC80E;
/// `stm r0!, {r1, r2, r3}`.
const STM_R0_R1_R2_R3: u16 = 0xC00E;

/// `r0` = `base`, `r7` = `S`, `r1` = 0x11, `r2` = 0x22, `r3` = 0x33, then `op`, then `str r1, [r7]` and `b .`.
fn chained_program(base: u32, op: &[u16]) -> Vec<u16> {
    let mut p = Vec::new();
    p.extend(movw_movt(0, base));
    p.extend(movw_movt(7, S));
    p.extend([0x2111, 0x2222, 0x2333]);
    p.extend(op);
    p.extend([STAMP_R1, SPIN]);
    p
}

/// What the [`rec::Rec`]s of a [`Chained`] saw: per access its instant (ps), whether a write, and the value.
#[derive(Debug, PartialEq, Eq)]
struct Recs {
    u: Vec<(u64, bool, u32)>,
    a: Vec<(u64, bool, u32)>,
    b: Vec<(u64, bool, u32)>,
    s: Vec<(u64, bool, u32)>,
}

fn recs(m: &Machine) -> Recs {
    let of = |name| m.model(m.find::<rec::Rec>(name).unwrap()).seen();
    Recs {
        u: of("u"),
        a: of("a"),
        b: of("b"),
        s: of("s"),
    }
}

/// `op` over `base` for 2 us in the interpreter and compiled: what the targets saw, the same in both.
fn both(base: u32, op: &[u16]) -> Recs {
    let [interpreted, compiled] = [
        sim_engine::EngineConfig::interpret_only(),
        sim_engine::EngineConfig::compile_first(),
    ]
    .map(|config| {
        let mut m = chained(config, &chained_program(base, op));
        run(&mut m, 2_000);
        recs(&m)
    });
    assert_eq!(interpreted, compiled, "the interpreter against the JIT");
    compiled
}

/// The `n`-th edge of the 25 MHz clock after `t` (ps).
const fn edge(t: u64, n: u64) -> u64 {
    (t / 40_000 + n) * 40_000
}

/// The first 100 MHz CPU cycle at or after `t` (ps).
const fn cycle(t: u64) -> u64 {
    t.div_ceil(10_000) * 10_000
}

/// The instant (ps) the instruction under test starts at in [`chained_program`]: where an untimed `ldr` there reaches
/// `U`.
fn ldm_start() -> u64 {
    let s = both(U, &[0x6801]);
    s.u[0].0
}

/// `ldm r0!, {r1, r2, r3}` over `U`, `A`, `B`: `U`, read before the first access that waits, is read again when the
/// instruction runs again at `A`'s completion, and the instruction keeps the second value; `A` and `B` are reached
/// once (promises.md "Accesses"). `stm` over the same words writes `U` twice, `A` and `B` once.
#[test]
fn an_earlier_untimed_access_repeats_once() {
    let t0 = ldm_start();
    let (ta, tb) = (edge(t0, 2), edge(edge(t0, 2), 4));
    let s = both(U, &[LDM_R0_R1_R2_R3]);
    assert_eq!(
        s.u,
        [(t0, false, 1), (ta, false, 2)],
        "U again at A's completion"
    );
    assert_eq!((s.a.len(), s.b.len()), (1, 1), "A and B once");
    assert_eq!(s.b[0].0, tb);
    assert_eq!(s.s, [(cycle(tb), true, 2)], "r1 = U's second value");
    let s = both(U, &[STM_R0_R1_R2_R3]);
    assert_eq!(s.u, [(t0, true, 0x11), (ta, true, 0x11)], "U written again");
    assert_eq!(s.a, [(ta, true, 0x22)], "A written once");
    assert_eq!(
        s.b,
        [(tb, true, 0x33)],
        "B written once, at A's completion and four edges"
    );
}

/// `SysTick` (reload 3, on the processor clock) pends while the `ldm` over `U`, `A`, `B` waits: `ICSR.PENDSTSET`
/// [DDI0553 rB.z §D1.2.126] reads 1 inside `B`'s latency, before `B` is reached. The instruction runs again before
/// the core's `on_event`, so it completes, each target reached once, and the handler runs after it: its stamps, and
/// the `str` after the `ldm`, all come at `B`'s completion or later.
#[test]
fn an_exception_waits_for_the_instruction() {
    const ICSR: u32 = 0xE000_ED04;
    const PENDSTSET: u32 = 1 << 26;
    let mut op = Vec::new();
    op.extend(movw_movt(5, 0xE000_E010));
    op.extend([0x2603, 0x606E, 0x2600, 0x60AE, 0x2607, 0x602E]); // RVR = 3, CVR = 0, CSR = 7
    op.push(LDM_R0_R1_R2_R3);
    let s = both(U, &op);
    let ta = edge(s.u[0].0, 2);
    let tb = edge(ta, 4);
    assert_eq!(s.a, [(ta, false, 1)], "A once");
    assert_eq!(s.b, [(tb, false, 1)], "B once, after A");
    assert!(
        s.s.len() > 1,
        "the handler's stamps and the str's: {:?}",
        s.s
    );
    assert!(
        s.s.iter().all(|&(t, ..)| t >= tb),
        "after the ldm: {:?}",
        s.s
    );
    let mut m = chained(
        sim_engine::EngineConfig::compile_first(),
        &chained_program(U, &op),
    );
    run(&mut m, (tb - 10_000) / 1_000);
    assert_eq!(recs(&m).b, [], "B not reached yet");
    let icsr = m
        .with_cx(|sys, cx| sys.debug(cx, (ICSR, Size::Word), None))
        .unwrap();
    assert_eq!(icsr & PENDSTSET, PENDSTSET, "SysTick pends during the hold");
}

/// A stall in a replay repeats as outside one (promises.md "Accesses", and the run's rule in
/// `a_stall_whose_timeline_has_its_value_repeats_at_the_next_cycle`): `stm r0!, {r1, r2}` over `C` (behind a
/// [`lag::Lag`] at 80 MHz, an edge every 12.5 ns) and [`again::Again`]. The `stm` starts at `t0`; `C` completes two
/// edges later, at `tc`, between two CPU cycles, and the replay there makes the first attempt at `tc`. It stalls on a
/// timeline that has its value, so the instruction repeats, now at the CPU position: the replay started at `b`, the
/// later of the `stm`'s own end and the first cycle at or after `tc`, and each attempt leaves the CPU the `stm`'s
/// cycles `p` on, so attempt `k` (from 2) is at `b + (k - 1) p`. Time goes on; `C` is written once, and the store after
/// the `stm` never runs.
#[test]
fn a_stall_in_a_replay_repeats_at_the_cpu_position() {
    use sim_isa_thumb::costs::{CORTEX_M33, CostClass};
    const STM_R0_R1_R2: u16 = 0xC006;
    let t0 = ldm_start();
    let program = chained_program(C, &[STM_R0_R1_R2]);
    let mut m = chained_at(
        sim_engine::EngineConfig::compile_first(),
        &program,
        80_000_000,
    );
    let again = |m: &Machine| m.model(m.find::<again::Again>("again").unwrap()).tried();
    let mut instants = Vec::new();
    for _ in 0..200 {
        run(&mut m, 5);
        let (attempts, last) = again(&m);
        instants.resize(
            usize::try_from(attempts).unwrap(),
            last.map_or(0, Instant::as_ps),
        );
    }
    let tc = (t0 / 12_500 + 2) * 12_500;
    let p = u64::from(CORTEX_M33.cycles(CostClass::StoreMultiple(2))) * 10_000;
    let b = (t0 + p).max(cycle(tc));
    assert_ne!(tc, cycle(tc), "C completes between two cycles");
    assert!(instants.len() > 3, "{instants:?}");
    let expected: Vec<u64> = (0..instants.len() as u64)
        .map(|k| if k == 0 { tc } else { b + k * p })
        .collect();
    assert_eq!(
        instants, expected,
        "the first attempt at C's completion, then one every stm"
    );
    let c = m.model(m.find::<rec::Rec>("c").unwrap()).seen();
    assert_eq!(
        c,
        [(tc, true, 0x11)],
        "C written once, at its latency's end"
    );
    assert_eq!(recs(&m).s, [], "held");
    assert_eq!(m.now(), ns(1_000));
}

/// A latency that ends inside its instruction's own cycles: the `stm` over `C` and the stalling word above it, behind
/// the [`lag::Lag`] at 80 MHz. `C`'s walk pauses at the `stm`'s start `t0` and resumes at its latency's end
/// `tc` = 87.5 ns, before the `stm`'s own end, in time order whatever the CPU position: one long run and runs split
/// into slices of 1, 5, 7, and 30 ns write `C` at `tc`.
#[test]
fn split_runs_where_a_latency_ends_inside_its_instruction() {
    const STM_R0_R1_R2: u16 = 0xC006;
    let t0 = ldm_start();
    let tc = (t0 / 12_500 + 2) * 12_500;
    assert_eq!(tc, 87_500);
    let program = chained_program(C, &[STM_R0_R1_R2]);
    let machine = || {
        chained_at(
            sim_engine::EngineConfig::compile_first(),
            &program,
            80_000_000,
        )
    };
    let written = |m: &Machine| m.model(m.find::<rec::Rec>("c").unwrap()).seen();
    let mut whole = machine();
    run(&mut whole, 1_000);
    assert_eq!(written(&whole), [(tc, true, 0x11)], "one run");
    for slice in [1, 5, 7, 30] {
        let mut m = machine();
        for _ in 0..(1_000 / slice) {
            run(&mut m, slice);
        }
        run(&mut m, 1_000 % slice);
        assert_eq!(written(&m), [(tc, true, 0x11)], "slices of {slice} ns");
    }
}

/// An access after a latency reaches its target at that latency's completion, before the events after it
/// (promises.md "Accesses"): `ldm r0!, {r1, r2}` over `E` (behind the [`lag::Lag`] at 80 MHz) and [`flips::Flips`],
/// then `str r2, [r7]`. The `ldm` starts at `t0` = 70 ns and ends its own cycles at 100 ns; `E` completes at
/// `tc` = 87.5 ns, and the flip comes at 95 ns, between the two. The replay at `tc` reads the word before the flip:
/// the stamp stores 0, in one run and in runs split into slices of 1, 5, 7, and 30 ns; the flip still happens.
#[test]
fn a_fresh_access_after_a_latency_runs_before_later_events() {
    use sim_isa_thumb::costs::{CORTEX_M33, CostClass};
    const STR_R2_S: u16 = 0x603A;
    let t0 = ldm_start();
    let tc = (t0 / 12_500 + 2) * 12_500;
    let end = t0 + u64::from(CORTEX_M33.cycles(CostClass::LoadMultiple(2))) * 10_000;
    assert!(
        tc < 95_000 && 95_000 < end,
        "the flip between E's completion and the ldm's end"
    );
    let program = chained_program(E, &[LDM_R0_R1_R2, STR_R2_S]);
    for slice in [1_000, 1, 5, 7, 30] {
        let mut m = chained_at(
            sim_engine::EngineConfig::compile_first(),
            &program,
            80_000_000,
        );
        for _ in 0..(1_000 / slice) {
            run(&mut m, slice);
        }
        run(&mut m, 1_000 % slice);
        let s = recs(&m).s;
        assert_eq!(
            s.first().map(|&(_, _, v)| v),
            Some(0),
            "slices of {slice} ns: {s:?}"
        );
        let e = m.model(m.find::<rec::Rec>("e").unwrap()).seen();
        assert_eq!(e, [(tc, false, 1)], "slices of {slice} ns");
        let flips = m.model(m.find::<flips::Flips>("flips").unwrap());
        assert_eq!(flips.current(), 1, "the flip");
    }
}

/// A key of the log reads back from its serialized form for each reason of an access, and one of no reason doesn't.
#[test]
fn a_log_key_reads_back_for_each_reason() {
    use crate::held::LogKey;
    use sim_types::AccessKind;
    for kind in [
        AccessKind::Data,
        AccessKind::Fetch,
        AccessKind::Stack,
        AccessKind::VectorFetch,
    ] {
        let key = LogKey { addr: 8, kind };
        let json = serde_json::to_value(key).unwrap();
        assert_eq!(serde_json::from_value::<LogKey>(json).unwrap(), key);
    }
    for kind in [serde_json::json!(4), serde_json::json!("Data")] {
        let bad = serde_json::json!({ "addr": 8, "kind": kind });
        assert!(serde_json::from_value::<LogKey>(bad).is_err(), "{kind}");
    }
}

/// The [`Chained`] machine running the `ldm` over `U`, `A`, `B`, compiled.
fn chained_ldm() -> Machine {
    let program = chained_program(U, &[LDM_R0_R1_R2_R3]);
    chained(sim_engine::EngineConfig::compile_first(), &program)
}

/// Slices of 1, 7, and 30 ns end where one run does, inside each latency too.
#[test]
fn split_runs_inside_a_latency_match_one_run() {
    let whole = both(U, &[LDM_R0_R1_R2_R3]);
    for slice in [1, 7, 30] {
        let mut m = chained_ldm();
        for _ in 0..(2_000 / slice) {
            run(&mut m, slice);
        }
        run(&mut m, 2_000 % slice);
        assert_eq!(recs(&m), whole, "slices of {slice} ns");
    }
}

/// A snapshot inside `A`'s latency (the walk paused, the log empty), of the `ldm` and of an `stm` (a paused write), and
/// one inside `B`'s (the walk paused again in the replay, `U` and `A` logged), through its bytes and restored into a
/// new machine, runs on as the machine that took it.
#[test]
fn a_snapshot_inside_a_latency_restores_the_pause() {
    let t0 = ldm_start() / 1_000;
    let cases = [LDM_R0_R1_R2_R3, STM_R0_R1_R2_R3]
        .map(|op| (op, t0 + 10))
        .into_iter();
    for (op, at) in cases.chain([(LDM_R0_R1_R2_R3, t0 + 100)]) {
        let whole = both(U, &[op]);
        let machine = || {
            chained(
                sim_engine::EngineConfig::compile_first(),
                &chained_program(U, &[op]),
            )
        };
        let mut m = machine();
        run(&mut m, at);
        let stopped = m.sys.held.stopped.as_ref().map(Stopped::form);
        assert!(
            m.sys
                .held
                .stopped
                .as_ref()
                .is_some_and(|s| s.paused.is_some()),
            "paused at {at} ns"
        );
        let bytes = m.snapshot().unwrap().to_bytes();
        let mut fresh = machine();
        fresh
            .restore(&crate::Snapshot::from_bytes(&bytes).unwrap())
            .unwrap();
        let restored = fresh.sys.held.stopped.as_ref().map(Stopped::form);
        assert_eq!(restored, stopped, "the stop restored");
        assert_eq!(fresh.sys.held.log, m.sys.held.log, "the log restored");
        run(&mut fresh, 2_000 - at);
        assert_eq!(recs(&fresh), whole, "restored at {at} ns");
    }
}

/// A tap on `A` sees the `ldm`'s access there once, as the CPU issued it at the instruction's start, with the answer
/// its resumed walk gave: the replays answer it from the log.
#[test]
fn a_tap_sees_a_paused_access_once_with_its_answer() {
    use crate::{Interest, Tap};
    use sim_periph::model::PortIndex;
    let t0 = ldm_start();
    let mut m = chained_ldm();
    m.add_tap(Tap {
        range: A..A + 4,
        interest: Interest::Accesses,
        master: None,
    });
    run(&mut m, 2_000);
    let hits = m.take_tap_hits();
    assert_eq!(hits.len(), 1, "{hits:?}");
    let request = &hits[0].request;
    assert_eq!((request.addr(), request.at.as_ps()), (A, t0));
    let s_ahb = MasterPort::from_parts(0, sim_cortex_m::CorePort::SAhb.index());
    assert_eq!(request.attrs().master, sim_periph::MasterId::from(s_ahb));
    assert_eq!(hits[0].response, Ok(1));
}

/// A snapshot whose paused walk names a chain the machine doesn't have is refused, and so is one that goes on past
/// its chain's steps, and one whose walk or access as issued has a request of no direction.
#[test]
fn a_snapshot_with_a_paused_walk_off_its_chain_is_refused() {
    let mut m = chained_ldm();
    run(&mut m, ldm_start() / 1_000 + 10);
    let snapshot = m.snapshot().unwrap();
    // The paused walk is the first of `paused`, the access as issued the second.
    for (field, value) in [
        ("0/chain", 99),
        ("0/next", 9),
        ("0/req/kind", 9),
        ("1/kind", 9),
    ] {
        let mut json = serde_json::to_value(&snapshot).unwrap();
        let pointer = format!("/system/stopped/paused/{field}");
        *json.pointer_mut(&pointer).unwrap() = value.into();
        let damaged: crate::Snapshot = serde_json::from_value(json).unwrap();
        assert!(
            matches!(m.restore(&damaged), Err(SnapshotError::Mismatch)),
            "{field} {value}"
        );
    }
}

/// `ldr r1, [r0, #0x24]` (`LB`) of a [`Slow`] behind a [`lag::Lag`]: the walk pauses two edges, and the resumed
/// access reaches `LB`, which answers after one more edge; the CPU holds until then and the `ldr` completes from the
/// log: the stamp after it at that edge, with `LB`'s value.
#[test]
fn a_target_latency_behind_a_pause_holds_the_cpu_again() {
    let t0 = ldm_start();
    let s = both(SLOW_LAGGED, &[0x6A41]);
    assert_eq!(s.s, [(cycle(edge(edge(t0, 2), 1)), true, 2)]);
}

/// A stall in a stopped instruction repeats in its next replay, the log's answers served.
///
/// Behind a pause: `movs r2, #200`; `str r2, [r0, #0x10]` (`CR`: busy for 200 ns from where it's reached);
/// `str r1, [r0, #0x8]` (`KEY`) of a [`Slow`] behind a [`lag::Lag`]: the `KEY` write reaches the target two edges
/// after its start, inside the busy time, and stalls until it ends; the replay at the repeat walks the write again
/// from the first step, two edges more, where it keys.
///
/// In a replay: `ldm r3!, {r1, r2}` over `LB` and `SL` on a window, busy until 1 us: `LB` at 30 ns completes at its
/// edge, 40 ns; the replay there serves `LB` and stalls on `SL` until 1 us; the replay there serves `LB` again, and
/// `SL` answers 3 after its next edge, 1040 ns, where the `str` after the `ldm` stores it.
#[test]
fn a_stall_in_a_stopped_instruction_repeats_in_the_next_replay() {
    let mut m = chained(
        sim_engine::EngineConfig::compile_first(),
        &chained_program(SLOW_LAGGED, &[0x22C8, 0x6102, 0x6081]),
    );
    run(&mut m, 2_000);
    let slow = m.model(m.find::<Slow>("slow").unwrap()).seen();
    assert_eq!(
        (slow.attempts, slow.keyed),
        (1, 1),
        "one stalled attempt, one key"
    );
    assert!(m.sys.held.stopped.is_none(), "the instruction completed");
    // `movs r3, #0x24`; `adds r3, r3, r0`; `ldm r3!, {r1, r2}`; `str r2, [STAMP]`.
    let mut m = rig(&[0x2324, 0x181B, 0xCB06, STR_R2_STAMP], 0, 1_000);
    run(&mut m, 2_000);
    assert_eq!(seen(&m).stamps, [(ns(1_040).as_ps(), 3)]);
}

/// A stall on a timeline that already has its value repeats the instruction at the first CPU cycle at or after the
/// attempt's instant, but not before the position the attempt left the core at, so each attempt is in an instant of
/// its own and time goes on. The run goes in slices of one CPU cycle (10 ns), each of which holds at most one cycle
/// start and so at most one attempt in an instant of its own: the instant of each attempt is the last one recorded at
/// the end of the slice it came in, and two attempts in one slice would record one instant twice.
///
/// The instants follow from the cost table at 100 MHz: the first `str` starts after `mov.w` and `movs` (two ALU
/// instructions), and each attempt leaves the core a store's cycles on, where the repeat starts, not at the next
/// cycle after the attempt's instant.
#[test]
fn a_stall_whose_timeline_has_its_value_repeats_at_the_next_cycle() {
    use sim_isa_thumb::costs::{CORTEX_M33, CostClass};
    let mut m = rig(&[MOVS_R2_1, STR_R2_AGAIN, STR_R2_STAMP], 0, 0);
    let mut instants = Vec::new();
    for _ in 0..100 {
        run(&mut m, 10);
        let again = seen(&m).again;
        let attempts = usize::try_from(again.attempts).unwrap();
        instants.resize(attempts, again.last.unwrap_or(0));
    }
    let cycle = ns(10).as_ps();
    let first = 2 * u64::from(CORTEX_M33.cycles(CostClass::Alu)) * cycle;
    let period = u64::from(CORTEX_M33.cycles(CostClass::Store)) * cycle;
    let expected: Vec<u64> = (0..instants.len() as u64)
        .map(|i| first + i * period)
        .collect();
    assert!(instants.len() > 2, "{instants:?}");
    assert_eq!(
        instants, expected,
        "an attempt every store, from the third cycle"
    );
    assert!(seen(&m).stamps.is_empty(), "held");
    assert_eq!(m.now(), ns(1_000));
}

/// `DV4-kept-bus-timing`: the [`Prober`]'s read of `RS` through its kept `bus` while the [`Slow`] is busy answers the
/// bus error, and no timed answer is left in the slot; a read once the busy time has passed answers the value.
#[test]
fn a_kept_bus_access_of_a_stalling_target_is_denied() {
    let mut busy = rig(&[], 0, 1_000);
    run(&mut busy, 200);
    let prober = busy.find::<Prober>("prober").unwrap();
    assert_eq!(busy.model(prober).answers(), [Err(BusError::Denied)]);
    assert_eq!(track::take_timed(), None, "no timed answer left");
    assert_eq!(busy.sys.held.cpu, None, "the CPU not held");
    let mut idle = rig(&[], 0, 0);
    run(&mut idle, 200);
    let prober = idle.find::<Prober>("prober").unwrap();
    assert_eq!(idle.model(prober).answers(), [Ok(0x55)]);
}

/// A hold takes only its own attempt's reads: every timed answer replaces the hold buffer. A debugger's read of `RS`
/// and the [`Prober`]'s kept-bus read of it at 100 ns stall on `busy_end` and hold nothing; the CPU's load of `DR`
/// answers after four edges, having read `pops` and `LAT`; its write of `HUNG` then stalls, held, having read no cell
/// (its `+=` writes `hung`). Writes of `CR` and `LAT`, which only the earlier attempts read, leave the hold in place.
#[test]
fn a_hold_takes_only_its_own_attempts_reads() {
    let mut m = rig(&[LDR_R1_DR, MOVS_R2_1, STR_R2_HUNG], 4, 1_000);
    let debugged = m.with_cx(|sys, cx| sys.debug(cx, (SLOW + 0x18, Size::Word), None));
    assert_eq!(
        m.sys.held.cpu, None,
        "the debugger's read holds nothing: {debugged:?}"
    );
    run(&mut m, 1_000);
    let prober = m.find::<Prober>("prober").unwrap();
    assert_eq!(m.model(prober).answers(), [Err(BusError::Denied)]);
    assert_eq!(seen(&m).hung, 1, "held");
    let reads = m.sys.held.listings.iter().map(|l| l.reads.len());
    assert_eq!(
        reads.collect::<Vec<_>>(),
        [0],
        "none of the earlier attempts' reads"
    );
    for (off, v) in [(0x10, 2_000), (0xC, 1)] {
        m.with_cx(|sys, cx| {
            let written = sys.debug(cx, (SLOW + off, Size::Word), Some(v));
            let now = sys.now();
            sys.catch_up_writers(cx, now);
            written
        })
        .unwrap();
    }
    run(&mut m, 1_000);
    assert_eq!(seen(&m).hung, 1, "still held");
}

/// `DV4-data-latency-call`: a constant latency on a constant-address load ends the run per access: every loop
/// iteration is entered by the dispatcher, none chained.
#[test]
fn dv4_data_latency_call_ends_the_run_per_access() {
    let mut options = crate::BuildOptions::new();
    options.profiler(crate::Recorder::counting());
    // `ldr r1, [DR]`; `b` back to it.
    let mut m = rig_with(&[LDR_R1_DR, 0xe7fd], (1, 0), options);
    run(&mut m, 10_000);
    let pops = u64::from(seen(&m).pops);
    let c = m.profiler().counts();
    assert!(pops > 100, "{pops} pops");
    assert!(
        c[Counter::Blocks] - c[Counter::Chained] >= pops,
        "a run per access"
    );
}

/// `DV4-debug-immediate`: a debugger write of a stalling register returns at once, as its attempt answered, without
/// running the machine.
#[test]
fn a_debugger_write_of_a_stalling_register_returns_at_once() {
    let mut m = rig(SPIKE, 0, 1_000);
    debug_write(&mut m, SLOW + 0x8, 1);
    assert_eq!(seen(&m).attempts, 1, "the attempt ran");
    assert_eq!(m.now(), Instant::ZERO);
    assert_eq!(m.sys.held.cpu, None, "nothing held");
}

/// A test core with a [`Slow`] behind its interconnect, which its port `P0` issues on, the bus clock at 25 MHz.
struct TestRig {
    core: TestCorePart,
    pclk: FixedClock,
    matrix: BusMatrix,
    slow: Slow,
}

impl Component for TestRig {}

impl Register for TestRig {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("pclk", &self.pclk);
        at.field("matrix", &self.matrix);
        at.field("slow", &self.slow);
    }
}

/// The test rig, busy until 1 us, settled at 0.
fn test_rig() -> Machine {
    let core = TestCorePart::new(Vec::new());
    let pclk = FixedClock::builder()
        .freq(Freq::hz(25_000_000).unwrap())
        .build();
    let slow = Slow::default();
    pclk.clock().to(slow.bus());
    let matrix = BusMatrix::new();
    matrix.input(core.port(TestPort::P0));
    matrix.output(SLOW..SLOW + 0x400).to(&slow);
    let rig = TestRig {
        core,
        pclk,
        matrix,
        slow,
    };
    let mut m = Machine::build_with(&rig, crate::BuildOptions::new()).unwrap();
    debug_write(&mut m, SLOW + 0x10, 1_000);
    m.run_for(SimDuration::ZERO).unwrap();
    m
}

/// The test core's access `req` through its port `P0`.
fn issued(req: Request<Neutral>) -> TestAccess {
    TestAccess::of(&req.issued_by(MasterPort::from_parts(0, 0)))
}

/// The test core's write of `KEY`, which stalls until 1 us.
fn key() -> TestAccess {
    issued(Request::write(SLOW + 0x8, 1))
}

/// The test core's write of `AGAIN`: it stalls until 1 us, then in its own instant every time.
fn again() -> TestAccess {
    issued(Request::write(SLOW + 0x1C, 1))
}

/// Each held access of the test core has its own instant of the last repeat: the first access repeats at 1 us and
/// asks for that instant again, so it waits; a second one made at 1 us after it repeats there once before it waits,
/// as an access whose own last repeat was not in that instant.
#[test]
fn each_held_test_access_repeats_in_its_own_instant_once() {
    let mut m = test_rig();
    assert!(m.test_access(again()).is_err(), "held");
    m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
    assert_eq!(
        seen(&m).again,
        tried(2, 0, ns(1_000).as_ps()),
        "the attempt, the repeat"
    );
    assert!(m.test_access(again()).is_err(), "held");
    m.run_for(SimDuration::ZERO).unwrap();
    let at = ns(1_000).as_ps();
    assert_eq!(
        seen(&m).again,
        tried(4, 0, at),
        "the second access's attempt and its one repeat"
    );
    assert_eq!(m.test_hold_ends(), None, "both wait");
}

/// The test rig with `LAT` at 25 edges (a read of `DR` completes at 1 us, with the tick there) and busy until
/// 1010 ns, between two ticks; a read of `DR` and a write of `AGAIN` held, both made at 0.
fn two_held() -> (Machine, TestId) {
    let mut m = test_rig();
    debug_write(&mut m, SLOW + 0xC, 25);
    debug_write(&mut m, SLOW + 0x10, 1_010);
    let dr = issued(Request::read(SLOW));
    let read = m.test_access(dr).unwrap_err();
    assert!(m.test_access(again()).is_err(), "held");
    (m, read)
}

/// One run over the ends of two held accesses of the test core: the latency's completion at 1 us does not end the
/// planning of the other, so the stall repeats at its own instant, 1010 ns, though no event is due there (the next
/// tick is at 1050 ns); there it asks for its own instant again and waits.
#[test]
fn each_held_test_access_ends_at_its_own_instant_in_one_run() {
    let (mut m, read) = two_held();
    m.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    assert_eq!(m.take_test_answer(read), Some(Ok(1)), "the popped value");
    assert_eq!(
        seen(&m).again,
        tried(2, 0, ns(1_010).as_ps()),
        "the attempt and the repeat"
    );
}

/// The replay of a log with held accesses of the test core keeps no answer: no harness waits for one.
#[test]
fn a_replayed_held_access_keeps_no_answer() {
    let (mut recorded, _) = two_held();
    recorded.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    let mut replayed = test_rig();
    debug_write(&mut replayed, SLOW + 0xC, 25);
    debug_write(&mut replayed, SLOW + 0x10, 1_010);
    replayed.replay(recorded.input_log()).unwrap();
    replayed.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    assert_eq!(seen(&replayed), seen(&recorded), "the same run");
    assert_eq!(replayed.sys.held.answered, [], "nothing kept");
}

/// The replay of a read of `SL`, which stalls until 1 us and whose repeat is held again by its latency (the 25 MHz
/// edge at 1040 ns), keeps no answer either: the repeat's hold carries its access's `Keep`.
#[test]
fn a_replayed_access_held_again_at_its_repeat_keeps_no_answer() {
    let sl = issued(Request::read(SLOW + 0x28));
    let mut recorded = test_rig();
    let read = recorded.test_access(sl).unwrap_err();
    recorded.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    assert_eq!(
        recorded.take_test_answer(read),
        Some(Ok(3)),
        "the repeat's answer"
    );
    let mut replayed = test_rig();
    replayed.replay(recorded.input_log()).unwrap();
    replayed.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    assert_eq!(replayed.now(), recorded.now());
    assert_eq!(replayed.sys.held.test, [], "completed");
    assert_eq!(replayed.sys.held.answered, [], "nothing kept");
}

/// A held access of the test core is under way inside a harness's call: no quiet point for a snapshot.
#[test]
fn a_held_test_access_is_no_quiet_point() {
    let mut m = test_rig();
    assert!(m.snapshot().is_ok(), "quiet before the access");
    assert!(m.test_access(key()).is_err(), "held");
    assert_eq!(m.test_hold_ends(), Some(ns(1_000)));
    assert!(matches!(m.snapshot(), Err(SnapshotError::NotQuiet(_))));
}

/// The held accesses of the test core end in the order of their instants, the first issued first on a tie, and
/// one without an instant last.
#[test]
fn the_test_core_s_held_accesses_end_in_the_order_of_their_instants() {
    let mut held = Held::default();
    let push = |held: &mut Held, completion| {
        let id = held.test_id();
        held.test.push(TestHold {
            id,
            access: key(),
            hold: Hold::new(completion, ns(0), None),
            answer: Ok(0),
            repeated: None,
            keep: Keep::Answer,
        });
        id
    };
    assert_eq!(held.first_test(), None);
    push(&mut held, Completion::Repeat(None));
    let late = push(&mut held, Completion::At(Some(ns(20))));
    let first = push(&mut held, Completion::Repeat(Some(ns(10))));
    let tie = push(&mut held, Completion::At(Some(ns(10))));
    // The later issued of the tie ahead in the list: only the id puts the first issued first.
    let n = held.test.len();
    held.test.swap(n - 2, n - 1);
    let order = |held: &Held| held.first_test().map(|i| held.test[i].id);
    assert_eq!(
        order(&held),
        Some(first),
        "the earliest, the first issued of a tie"
    );
    held.test.retain(|test| test.id != first);
    assert_eq!(order(&held), Some(tie));
    held.test.retain(|test| test.id != tie);
    assert_eq!(order(&held), Some(late), "one without an instant last");
}

/// The events before the end of the test core's hold run first, and a run that ends before it leaves it held; at
/// its end the access repeats, after the events there, and its answer waits for the harness.
#[test]
fn a_held_test_access_repeats_after_the_events_before_its_end() {
    let mut m = test_rig();
    let id = m.test_access(key()).unwrap_err();
    m.run_for(SimDuration::from_ps(500_000)).unwrap();
    assert_eq!(seen(&m).ticks, 10, "a tick every 50 ns");
    assert_eq!(m.take_test_answer(id), None, "still held");
    m.run_for(SimDuration::from_ps(500_000)).unwrap();
    let s = seen(&m);
    assert_eq!((s.ticks, s.attempts, s.keyed), (20, 1, 1));
    assert_eq!(m.take_test_answer(id), Some(Ok(0)), "the repeat's answer");
    assert_eq!(m.take_test_answer(id), None, "taken");
    assert_eq!(m.test_hold_ends(), None);
}

/// The run against slices of `slice` ns: the same model state and CPU position.
fn split(slice: u64) {
    let mut whole = rig(SPIKE, 3, 1_000);
    run(&mut whole, 3_000);
    let mut parts = rig(SPIKE, 3, 1_000);
    for _ in 0..(3_000 / slice) {
        run(&mut parts, slice);
    }
    run(&mut parts, 3_000 % slice);
    assert_eq!(seen(&whole), seen(&parts), "slices of {slice} ns");
    // A core that does not execute (held by `HUNG` at the end) is caught up with the time at the next plan.
    assert_eq!(
        whole.sys.sync_cpu(),
        parts.sys.sync_cpu(),
        "slices of {slice} ns"
    );
}

/// A snapshot at `at` ns, inside a hold, then a run to 3 us; restored, the run to 3 us again: the same state.
fn snap(at: u64) {
    let mut m = rig(SPIKE, 3, 1_000);
    run(&mut m, at);
    let hold = m.sys.held.cpu;
    assert!(hold.is_some(), "held at {at} ns");
    let snapshot = m.snapshot().unwrap();
    run(&mut m, 3_000 - at);
    let end = (seen(&m), m.sys.cpu);
    m.restore(&snapshot).unwrap();
    assert_eq!(m.sys.held.cpu, hold, "the hold restored");
    run(&mut m, 3_000 - at);
    assert_eq!((seen(&m), m.sys.cpu), end, "restored at {at} ns");
}

#[test]
fn held_access_split_runs_and_snapshots() {
    for slice in [1, 7, 30, 100, 1_000] {
        split(slice);
    }
    // 50 ns: inside the latency (it completes at 120 ns); 500 ns: inside the stall (it ends at 1000 ns).
    snap(50);
    snap(500);
    snap_at_the_repeat();
    snap_after_the_repeat();
}

/// A snapshot after a repeat in its own instant: the `str` to `AGAIN` at 20 ns stalls until the busy time ends at
/// 1 us, where a tick is due, so the run to 1 us runs the repeat, which stalls in its own instant again and waits
/// (`held.rs`); the restore keeps the hold and the instant of the last repeat.
fn snap_after_the_repeat() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_AGAIN, STR_R2_STAMP], 0, 1_000);
    run(&mut m, 1_000);
    let hold = Hold::new(Completion::Repeat(None), ns(1_000), None);
    assert_eq!(m.sys.held.cpu, Some(hold), "held without a known end");
    assert_eq!(
        seen(&m).again,
        tried(2, ns(20).as_ps(), ns(1_000).as_ps()),
        "the attempt and the repeat"
    );
    let snapshot = m.snapshot().unwrap();
    run(&mut m, 2_000);
    let end = (seen(&m), m.sys.cpu);
    m.restore(&snapshot).unwrap();
    assert_eq!(m.sys.held.repeated, Some(ns(1_000)));
    assert_eq!(m.sys.held.cpu, Some(hold));
    run(&mut m, 2_000);
    assert_eq!((seen(&m), m.sys.cpu), end, "restored after the repeat");
}

/// A snapshot at the instant of a repeat with no event due there: the busy time ends at 1010 ns, between two ticks,
/// so the run to 1010 ns ends after the hold ends and before the repeated `str` runs. The repeat then stalls in its
/// own instant again and waits, in the run from the snapshot as in the run from the restore, which needs the
/// instant of the last repeat in the snapshot.
fn snap_at_the_repeat() {
    let mut m = rig(&[MOVS_R2_1, STR_R2_AGAIN, STR_R2_STAMP], 0, 1_010);
    run(&mut m, 1_010);
    assert_eq!(m.sys.held.cpu, None, "the hold ended");
    assert_eq!(m.sys.held.repeated, Some(ns(1_010)));
    let at = ns(20).as_ps();
    assert_eq!(seen(&m).again, tried(1, at, at), "the repeat not run yet");
    let snapshot = m.snapshot().unwrap();
    run(&mut m, 2_000);
    let end = (seen(&m), m.sys.cpu);
    assert_eq!(
        end.0.again,
        tried(2, ns(20).as_ps(), ns(1_010).as_ps()),
        "the attempt and the repeat"
    );
    m.restore(&snapshot).unwrap();
    run(&mut m, 2_000);
    assert_eq!((seen(&m), m.sys.cpu), end, "restored at the repeat");
}

// ---------------------------------------------------------------- a middleware's latency

/// Middleware that passes each access on after two edges of its clock `clk`.
#[sim_regs_macro::model]
pub mod lag {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;
    use sim_periph::time::Latency;
    use sim_periph::{Clock, Polled};

    /// The description.
    pub struct Lag {}

    struct Model {
        pub clk: Polled<Clock>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(&mut self, _: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            Route::pass().after(Latency::edges(&*self.clk, 2))
        }
    }
}

/// A harness with a [`Slow`] at `SLOW` behind `lags` [`lag::Lag`]s in a row, every clock at 25 MHz (an edge every
/// 40 ns from 0).
fn lagged(lags: usize) -> crate::Harness {
    let slow = Slow::default();
    let bus = slow.bus();
    let lags: Vec<lag::Lag> = (0..lags).map(|_| lag::Lag::default()).collect();
    let mut builder = crate::Harness::default().at(SLOW, slow);
    for lag in &lags {
        builder = builder.with(SLOW..SLOW + 0x400, lag.middleware());
    }
    let clocks: Vec<_> = lags.iter().map(lag::Lag::clk).collect();
    for lag in lags {
        builder = builder.join(lag);
    }
    let mut h = builder.build().expect("the harness builds");
    let mhz25 = Freq::hz(25_000_000).ok();
    h.clock(&bus, mhz25);
    for clk in &clocks {
        h.clock(clk, mhz25);
    }
    h
}

/// Two middleware latencies and the target's chain, each from where the one before ended: the access at 0 reaches
/// the second step at the first's second edge (80 ns), the target at the second's (160 ns), and completes at the
/// target's edge after that (200 ns), when the harness gets its answer.
#[test]
fn chained_latencies_complete_at_their_sum() {
    let mut h = lagged(2);
    assert_eq!(
        h.access(Request::read(SLOW + 0x2C)),
        sim_periph::model::Reply::ok(3)
    );
    assert_eq!(
        h.now(),
        ns(200),
        "two edges, two edges, and one edge of 40 ns"
    );
}

/// The target behind a middleware latency runs when the access reaches it: the read at 0 reaches `TK` at the second
/// edge (80 ns), after the tick at 50 ns wrote the count, so it answers 1, not the 0 of the access's start. A target
/// without a latency of its own completes the access where it reaches it: the write of `STAMP` at 120 ns reaches it
/// at 200 ns, and records that instant.
#[test]
fn a_target_behind_a_latency_samples_at_completion() {
    let mut h = lagged(1);
    assert_eq!(
        h.access(Request::read(SLOW + 0x2C)),
        sim_periph::model::Reply::ok(1)
    );
    assert_eq!(h.now(), ns(120), "the target's edge after it");
    assert_eq!(
        h.access(Request::write(SLOW + 0x4, 9)),
        sim_periph::model::Reply::ok(0)
    );
    assert_eq!(h.now(), ns(200));
    let stamps = h.inspect(|m: &<Slow as sim_periph::model::Description>::Model| m.seen().stamps);
    assert_eq!(stamps, [(ns(200).as_ps(), 9)]);
}

/// A stall behind a pause repeats the whole access (promises.md "Accesses": repeated, then complete after its
/// latency counted from there), so the middleware's latency counts again from the repeat. Every clock has an edge
/// every 40 ns from 0. The write of 1000 to `CR` at 0 reaches the target after the [`lag::Lag`]'s two edges, at
/// 80 ns, and makes it busy until 1080 ns. The read of `SL` at 80 ns reaches it at 160 ns and stalls until 1080 ns;
/// the repeat there reaches it two edges later again, at 1160 ns, no longer busy, and completes after `SL`'s own
/// edge, at 1200 ns (a repeat from the stalling target on would complete at 1120 ns).
#[test]
fn a_stall_behind_a_pause_repeats_the_whole_access() {
    const EDGE: u64 = 40;
    let mut h = lagged(1);
    assert_eq!(
        h.access(Request::write(SLOW + 0x10, 1_000)),
        sim_periph::model::Reply::ok(0)
    );
    let busy_end = 2 * EDGE + 1_000;
    assert_eq!(h.now(), ns(2 * EDGE));
    assert_eq!(
        h.access(Request::read(SLOW + 0x28)),
        sim_periph::model::Reply::ok(3)
    );
    let repeat_reaches = busy_end + 2 * EDGE;
    assert_eq!(
        h.now(),
        ns(repeat_reaches + EDGE),
        "the stall's end, the lag again, SL's edge"
    );
}

// ---------------------------------------------------------------- a held read through the chain and a writer

/// The source the [`Writer`](writer::Writer) copies from, word `i` = `0xA0 + i`.
const SRC: u32 = 0x2000_0000;
/// The destination it copies to, behind the gate on the test core's port `P0` only.
const DST: u32 = 0x2000_1000;
/// A word behind the [`Stamp`](stamp::Stamp), which no grant covers.
const OTHER: u32 = 0x2000_2000;
/// A routed test memory, a window whose description accepts deferred writes, one JIT page.
const TMEM: u32 = 0x2000_3000;
/// A RAM the writer may cover with `GO` = 3.
const RAM: u32 = 0x2000_4000;
/// The [`Pair`](pair::Pair)'s `GO` register.
const PAIR: u32 = 0x4000_4000;
/// The `MARK` register of the [`Stamp`](stamp::Stamp) in front of [`OTHER`].
const STAMP: u32 = 0x4000_5000;
/// The writer's `GO` register.
const WRITER: u32 = 0x4000_2000;

/// `GO` (a write starts a copy).
macro_rules! go_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            GO @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A deferred writer (`DV3-test-model-bus`): a write of `GO` at `t` covers the 16 bytes from [`SRC`] and from
/// [`DST`], and word `i` moves at `t + (i + 1) * 10 ps`, all of it in its catch-ups; with `GO` = 2 every catch-up
/// also reads [`OTHER`], which no grant covers (a model bug, `catch-up-granted`); with `GO` = 3 it also asks to
/// cover the 16 bytes from [`TMEM`] and a word each of [`RAM`], of flash (`SRC + 16`), of [`OTHER`], and of its own
/// window as destinations, and writes word `i` to [`TMEM`] as well; with `GO` = 4 only its exact catch-ups read
/// [`OTHER`].
#[sim_regs_macro::model(regs = go_regs)]
pub mod writer {
    use sim_periph::time::Now;
    use sim_periph::{
        Bus, CatchUpRequest, Covered, Deferral, FieldWrite, Instant, MasterAccess, SimDuration,
        Size, State, access::NeutralAttrs,
    };
    use sim_types::Addr;

    /// The description.
    pub struct Writer {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        deferral: Deferral,
        start: State<Instant>,
        copied: State<u32>,
        /// A write of `GO` = 2: every catch-up also reads `OTHER`, which no grant covers.
        stray: State<bool>,
        /// A write of `GO` = 4: every exact catch-up also reads `OTHER`.
        stray_exact: State<bool>,
        /// A write of `GO` = 3: the copy also covers and writes `TMEM`.
        wide: State<bool>,
    }

    impl Model {
        #[write(GO.V)]
        fn go(&mut self, req: FieldWrite<WriterGo, u32>) {
            use crate::machine::held_tests::{DST, OTHER, RAM, SRC, TMEM, WRITER};
            *self.stray = req.written() == 2;
            *self.stray_exact = req.written() == 4;
            *self.wide = req.written() == 3;
            *self.start = Now::default().instant();
            *self.copied = 0;
            let mut covered = vec![
                Covered::source(SRC..SRC + 16),
                Covered::destination(DST..DST + 16),
            ];
            if *self.wide {
                let word = |addr: u32| Covered::destination(addr..addr + 4);
                covered.push(Covered::destination(TMEM..TMEM + 16));
                covered.extend([RAM, SRC + 16, OTHER, WRITER].map(word));
            }
            (self.deferral).cover(covered);
        }

        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
            let now = req.now().instant();
            if *self.stray || *self.stray_exact && req.exact {
                let access = MasterAccess {
                    addr: Addr::new(super::OTHER),
                    size: Size::Word,
                    now,
                    attrs: NeutralAttrs::PRIVILEGED,
                };
                let _ = bus.on(()).read(access);
            }
            while *self.copied < 4 {
                let i = *self.copied;
                let at = *self.start + SimDuration::from_ps(u64::from(i + 1) * 10);
                if at > now {
                    break;
                }
                let access = |addr: u32| MasterAccess {
                    addr: Addr::new(addr + 4 * i),
                    size: Size::Word,
                    now: at,
                    attrs: NeutralAttrs::PRIVILEGED,
                };
                let word = bus.on(()).read(access(super::SRC)).unwrap_or(0xDEAD);
                bus.on(()).write(access(super::DST), word).unwrap_or(());
                if *self.wide {
                    bus.on(()).write(access(super::TMEM), word).unwrap_or(());
                }
                *self.copied += 1;
            }
        }

        /// Whether its grants cover the word at `addr` as a destination.
        pub(crate) fn covers(&self, addr: u32) -> bool {
            self.deferral.granted(addr, 4, true)
        }
    }
}

/// Acting middleware: holds every access until 125 ps, then passes it.
#[sim_regs_macro::model]
pub mod gate {
    use sim_periph::Instant;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::{Effects, Reply};
    use sim_periph::time::{Seek, Step};

    /// The description.
    pub struct Gate {}

    struct Model {}

    impl Model {
        /// Open from 125 ps.
        fn open() -> impl Seek<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(125), true)
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            if fx.value(&Self::open()) {
                Route::pass()
            } else {
                Route::answer(Reply::stall_until(&Self::open(), true))
            }
        }
    }
}

/// `MARK` (a write notes its place).
macro_rules! mark_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            MARK @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Acting middleware: on every access through it, it notes the instant of its entry and its place in the order of
/// that instant, and warns; a write of its `MARK` notes them too.
#[sim_regs_macro::model(regs = mark_regs)]
pub mod stamp {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;
    use sim_periph::{Instant, State, Warning};
    use sim_types::track;

    /// The description.
    pub struct Stamp {}

    struct Model {
        places: State<Vec<(Instant, u32)>>,
    }

    impl Model {
        #[write(MARK.V)]
        fn mark(&mut self) {
            self.places.push((track::instant(), track::order()));
        }

        /// For each access through it and each write of `MARK`, the instant of its entry and its place in the order
        /// of that instant.
        pub(crate) fn places(&self) -> Vec<(Instant, u32)> {
            (*self.places).clone()
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(
            &mut self,
            fx: &mut Effects<'_>,
            (): (),
            _: &Request<Neutral>,
        ) -> Route<Neutral> {
            self.places.push((track::instant(), track::order()));
            fx.warn(Warning::Unmapped { offset: 7 });
            Route::pass()
        }
    }
}

/// A deferred writer with two master ports (`DV3-test-model-bus`): a write of `GO` asks to cover the 16 bytes from
/// [`DST`] as a destination; it makes no beats.
#[sim_regs_macro::model(regs = go_regs)]
pub mod pair {
    use sim_periph::{Bus, CatchUpRequest, Covered, Deferral, FieldWrite};
    use sim_regs_macro::PortIndex;

    /// The description.
    pub struct Pair {}

    /// Its two master ports.
    #[derive(Hash, PortIndex)]
    #[expect(
        unreachable_pub,
        reason = "the port type of `MasterPorts`, a public trait, names it"
    )]
    pub enum PairPort {
        /// The port that reaches [`DST`](super::DST) plain.
        P0,
        /// The port behind a step.
        P1,
    }

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = PairPort;
    }

    struct Model {
        deferral: Deferral,
    }

    impl Model {
        #[write(GO.V)]
        fn go(&mut self, _: FieldWrite<PairGo, u32>) {
            use crate::machine::held_tests::DST;
            (self.deferral).cover([Covered::destination(DST..DST + 16)]);
        }

        #[catch_up]
        #[expect(
            clippy::unused_self,
            reason = "a `#[catch_up]` method takes its model; the pair makes no beats"
        )]
        fn catch_up(&mut self, _: CatchUpRequest, _: &mut dyn Bus) {}

        /// Whether its grants cover `DST` as a destination.
        pub(crate) fn covers(&self) -> bool {
            self.deferral.granted(super::DST, 4, true)
        }
    }
}

/// The test core, the source memory, the destination (a logged test memory), the writer, and the gate in front of
/// the test core's port `P0`; a memory at [`OTHER`] behind the [`Stamp`](stamp::Stamp) on every port; the routed
/// test memory at [`TMEM`]; a RAM at [`RAM`]; the [`Fetcher`](fetcher::Fetcher); the [`Pair`](pair::Pair), its port
/// `P1` behind a second stamp. The test core's port `P1` and the writer's and the fetcher's ports reach the rest
/// plain.
struct GatedRig {
    core: TestCorePart,
    matrix: BusMatrix,
    src: MemoryBlock,
    dst: TestMemory<Bytes>,
    writer: writer::Writer,
    gate: gate::Gate,
    other: MemoryBlock,
    stamp: stamp::Stamp,
    tmem: TestMemory<Bytes>,
    ram: MemoryBlock,
    fetcher: fetcher::Fetcher,
    pair: pair::Pair,
    front: stamp::Stamp,
}

impl Component for GatedRig {}

impl Register for GatedRig {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("matrix", &self.matrix);
        at.field("src", &self.src);
        at.field("dst", &self.dst);
        at.field("writer", &self.writer);
        at.field("gate", &self.gate);
        at.field("other", &self.other);
        at.field("stamp", &self.stamp);
        at.field("tmem", &self.tmem);
        at.field("ram", &self.ram);
        at.field("fetcher", &self.fetcher);
        at.field("pair", &self.pair);
        at.field("front", &self.front);
    }
}

/// The gated rig's machine, `SRC` filled, and the log of its destination.
fn gated_rig_logged() -> (Machine, Log) {
    let core = TestCorePart::new(Vec::new());
    let (writer, gate) = (writer::Writer::default(), gate::Gate::default());
    let (fetcher, pair, front) = (
        fetcher::Fetcher::default(),
        pair::Pair::default(),
        stamp::Stamp::default(),
    );
    let log = Log::default();
    let src = MemoryBlock::new(Memory::flash(0x1000));
    let dst = TestMemory::<Bytes>::new(DST, 0x1000, &log);
    let matrix = BusMatrix::new();
    matrix
        .input(core.port(TestPort::P0))
        .with(gate.middleware());
    matrix.input(core.port(TestPort::P1));
    matrix.input(writer.port(()));
    matrix.input(fetcher.port(()));
    matrix.input(pair.port(pair::PairPort::P0));
    matrix
        .input(pair.port(pair::PairPort::P1))
        .with(front.middleware());
    matrix.output(SRC..SRC + 0x1000).to(&src);
    matrix.output(DST..DST + 0x1000).to(&dst);
    matrix.output(WRITER..WRITER + 4).to(&writer);
    matrix.output(FETCHER..FETCHER + 4).to(&fetcher);
    matrix.output(PAIR..PAIR + 4).to(&pair);
    let (other, stamp) = (
        MemoryBlock::new(Memory::new(0x1000)),
        stamp::Stamp::default(),
    );
    matrix
        .output(OTHER..OTHER + 0x1000)
        .with(stamp.middleware())
        .to(&other);
    matrix.output(STAMP..STAMP + 4).to(&stamp);
    let tmem = TestMemory::<Bytes>::new(TMEM, 0x1000, &Log::default());
    matrix.output(TMEM..TMEM + 0x1000).to(&tmem);
    let ram = MemoryBlock::new(Memory::new(0x1000));
    matrix.output(RAM..RAM + 0x1000).to(&ram);
    let rig = GatedRig {
        core,
        matrix,
        src,
        dst,
        writer,
        gate,
        other,
        stamp,
        tmem,
        ram,
        fetcher,
        pair,
        front,
    };
    let mut m = Machine::build_with(&rig, crate::BuildOptions::new()).unwrap();
    let words: Vec<u8> = (0..4_u32).flat_map(|i| (0xA0 + i).to_le_bytes()).collect();
    assert!(m.write_memory(SRC, &words));
    (m, log)
}

/// The gated rig's machine, `SRC` filled.
fn gated_rig() -> Machine {
    gated_rig_logged().0
}

/// The test core's master port `port`.
fn core_port(port: TestPort) -> MasterPort {
    MasterPort::from_parts(0, sim_periph::model::PortIndex::index(port))
}

/// The gated rig at 100 ps, the writer's `GO` written there with `go` through the test core's port `P1`.
fn gated_go(go: u32) -> (Machine, Log) {
    let (mut m, log) = gated_rig_logged();
    m.run_for(SimDuration::from_ps(100)).unwrap();
    let write = TestAccess::of(&Request::write(WRITER, go).issued_by(core_port(TestPort::P1)));
    assert_eq!(m.test_access(write), Ok(Ok(0)), "the copy starts at 100 ps");
    (m, log)
}

/// The test core's access `req` on its port `port`, held by the gate until 125 ps, and its answer after the run
/// there.
fn held_until_125(
    m: &mut Machine,
    req: Request<Neutral>,
    port: TestPort,
) -> Option<Result<u32, BusError>> {
    let Err(id) = m.test_access(TestAccess::of(&req.issued_by(core_port(port)))) else {
        panic!("the gate holds the access")
    };
    let end = m.test_hold_ends().expect("the hold ends");
    assert_eq!(end, Instant::from_ps(125));
    m.run_for(SimDuration::from_ps(25)).unwrap();
    m.take_test_answer(id)
}

/// The accesses `log` holds of the word at `addr`: instant, master port, and written value.
fn served(log: &Log, addr: u32) -> Vec<(Instant, MasterPort, Option<u32>)> {
    let records = &log.lock().records;
    let at = records
        .iter()
        .map(|r| &r.accessed)
        .filter(|a| a.addr == addr);
    at.map(|a| (a.at, a.master, a.value)).collect()
}

/// A test core read and a test core write of `DST + 4`, made at 100 ps through the gate on its port `P0` and held
/// until 125 ps, repeat inside the run there: the writer, whose grant covers the bytes (its own port reaches them
/// with no middleware), catches up first (its beat at 120 ps writes `DST + 4`), and the memory records each access
/// once.
#[test]
fn a_harness_memory_read_through_the_chain_catches_up_the_writer() {
    let (mut m, log) = gated_go(1);
    let handle = m.find::<writer::Writer>("writer").expect("the writer");
    let covers = m.model(handle).covers(DST + 4);
    assert!(covers, "its destination is granted");
    let read = held_until_125(&mut m, Request::read(DST + 4), TestPort::P0);
    assert_eq!(read, Some(Ok(0xA1)), "after the beat at 120 ps");
    let writer = MasterPort::from_parts(handle.slot().index(), 0);
    let (p0, p1) = (core_port(TestPort::P0), core_port(TestPort::P1));
    let ps = Instant::from_ps;
    assert_eq!(
        served(&log, DST + 4),
        [(ps(120), writer, Some(0xA1)), (ps(125), p0, None)]
    );
    let (mut m, log) = gated_go(1);
    let write = held_until_125(&mut m, Request::write(DST + 4, 0x55), TestPort::P0);
    assert_eq!(write, Some(Ok(0)));
    let read = TestAccess::of(&Request::read(DST + 4).issued_by(p1));
    assert_eq!(
        m.test_access(read),
        Ok(Ok(0x55)),
        "the write came after the beat"
    );
    assert_eq!(
        served(&log, DST + 4),
        [
            (ps(120), writer, Some(0xA1)),
            (ps(125), p0, Some(0x55)),
            (ps(125), p1, None)
        ]
    );
}

/// A catch-up inside another master's walk (the held read of `DST + 4` through the chain, repeated at 125 ps) makes
/// its own beats into its granted bytes at their targets while the walk has the chains: its beats into the test
/// memory at [`TMEM`] at 110 and 120 ps.
#[test]
fn a_catch_up_inside_a_walk_makes_its_own_beats() {
    let (mut m, _) = gated_go(3);
    let read = held_until_125(&mut m, Request::read(DST + 4), TestPort::P0);
    assert_eq!(read, Some(Ok(0xA1)));
    let read = TestAccess::of(&Request::read(TMEM + 4).issued_by(core_port(TestPort::P1)));
    assert_eq!(
        m.test_access(read),
        Ok(Ok(0xA1)),
        "its beat at 120 ps, made inside the read's walk"
    );
}

/// A catch-up that reads bytes no grant covers (`GO` = 2: [`OTHER`], behind the stamp) is a model bug the machine
/// stops at (`catch-up-granted`): here inside another master's walk, the read of `DST + 4` through the chain.
#[test]
#[should_panic(expected = "catch-up-granted: a catch-up accessed")]
fn a_catch_up_past_its_grants_inside_a_walk_is_a_model_bug() {
    let (mut m, _) = gated_go(2);
    let read = TestAccess::of(&Request::read(DST + 4).issued_by(core_port(TestPort::P1)));
    let _ = m.test_access(read);
}

/// [`a_catch_up_past_its_grants_inside_a_walk_is_a_model_bug`] outside a walk: the writer's catch-up at the end of
/// a run.
#[test]
#[should_panic(expected = "catch-up-granted: a catch-up accessed")]
fn a_catch_up_past_its_grants_at_the_end_of_a_run_is_a_model_bug() {
    let (mut m, _) = gated_go(2);
    let _ = m.run_for(SimDuration::from_ps(15));
}

/// An exact catch-up past its grants is a model bug as well (`catch-up-granted`): with `GO` = 4 only the writer's
/// exact catch-ups read [`OTHER`], and a test core fetch of `DST`, bytes the writer covers as a destination, makes it
/// go exact inside the fetch's walk (machine-description.md "Deferred writers").
#[test]
#[should_panic(expected = "catch-up-granted: a catch-up accessed")]
fn an_exact_catch_up_past_its_grants_is_a_model_bug() {
    let (mut m, _) = gated_go(4);
    let attrs = sim_periph::access::NeutralAttrs {
        kind: sim_types::AccessKind::Fetch,
        ..sim_periph::access::NeutralAttrs::PRIVILEGED
    };
    let fetch = Request::new(attrs.kind, DST, Size::Word, None, attrs);
    let _ = m.test_access(TestAccess::of(&fetch.issued_by(core_port(TestPort::P1))));
}

/// A bulk copy on a port index the [`Fetcher`](fetcher::Fetcher) doesn't declare is not made on guest RAM either
/// (`DV4-bus-port-untyped`), though the view of the page its declared port reads is learned: `RAM + 4` stays 0.
#[test]
fn an_undeclared_port_copies_nothing_on_guest_ram() {
    let mut m = gated_rig();
    m.run_for(SimDuration::from_ps(100)).unwrap();
    let p1 = core_port(TestPort::P1);
    let write = |m: &mut Machine, addr, value| {
        let access = TestAccess::of(&Request::write(addr, value).issued_by(p1));
        assert_eq!(m.test_access(access), Ok(Ok(0)), "{addr:#x}");
    };
    write(&mut m, RAM, 0x77);
    write(&mut m, FETCHER, RAM);
    m.run_for(SimDuration::from_ps(10)).unwrap();
    write(&mut m, FETCHER, RAM | 1);
    m.run_for(SimDuration::from_ps(10)).unwrap();
    let fetcher = m.find::<fetcher::Fetcher>("fetcher").expect("the fetcher");
    assert_eq!(
        m.model(fetcher).answers(),
        [Ok(0x77), Err(BusError::Unmapped)],
        "port 0, then index 1"
    );
    assert_eq!(
        m.model(fetcher).copies(),
        [false],
        "no bulk copy on index 1"
    );
    let read = TestAccess::of(&Request::read(RAM + 4).issued_by(p1));
    assert_eq!(m.test_access(read), Ok(Ok(0)), "RAM + 4 unchanged");
}

/// A deferred writer's grants come from where its port leads (machine-description.md "Deferred writers"): memory and
/// the routed test memory, a window whose description accepts deferred writes, are granted; memory behind middleware
/// and a `#[model]` model's window never are. Its beats into the test memory are its own, made at their instants.
#[test]
fn a_writers_grants_follow_where_its_port_leads() {
    let (mut m, _) = gated_go(3);
    let handle = m.find::<writer::Writer>("writer").expect("the writer");
    let words = [DST, TMEM, RAM, SRC + 16, OTHER, WRITER];
    let covers = words.map(|addr| m.model(handle).covers(addr));
    assert_eq!(
        covers,
        [true, true, true, false, false, false],
        "the test memories and RAM; never flash, behind the stamp, or the writer's own window"
    );
    m.run_for(SimDuration::from_ps(50)).unwrap();
    let read = TestAccess::of(&Request::read(TMEM + 12).issued_by(core_port(TestPort::P1)));
    assert_eq!(
        m.test_access(read),
        Ok(Ok(0xA3)),
        "its last beat, at 140 ps"
    );
}

/// A writer is granted bytes only where every port of it an interconnect attaches leads them to one target with no
/// step: the [`Pair`](pair::Pair)'s port `P0` reaches [`DST`] plain, its port `P1` through a stamp, so it gets no
/// grant (machine-description.md "Deferred writers").
#[test]
fn a_writer_with_a_port_behind_a_step_gets_no_grant() {
    let mut m = gated_rig();
    let go = TestAccess::of(&Request::write(PAIR, 1).issued_by(core_port(TestPort::P1)));
    assert_eq!(m.test_access(go), Ok(Ok(0)));
    let pair = m.find::<pair::Pair>("pair").expect("the pair");
    assert!(!m.model(pair).covers(), "one port behind the stamp");
}

/// A bus master's access through an acting middleware step, made inside the master's own handler (the
/// [`Fetcher`](fetcher::Fetcher)'s read of [`OTHER`] at 100 ps), runs the step as a handler of the step's slot there
/// (SP4-HOST hole 8): at the master's instant, as an access of the step's model, numbered in that model's order of
/// the instant after its own `MARK` write at 100 ps (instants.md "The order of actions in one instant"); the step's
/// warning booked to the step's slot at that instant. A test master stands in for the GPDMA of the plan's test: a
/// framework crate's unit test can't place a peripheral crate's model (the crate layers), and the rule is the
/// machine's, not the model's.
#[test]
fn a_step_inside_another_slots_handler_keeps_the_instants_order() {
    let mut m = gated_rig();
    m.run_for(SimDuration::from_ps(100)).unwrap();
    let _ = m.take_warnings();
    let p1 = core_port(TestPort::P1);
    let mark = TestAccess::of(&Request::write(STAMP, 1).issued_by(p1));
    assert_eq!(m.test_access(mark), Ok(Ok(0)), "the stamp's own operation");
    let fetch = TestAccess::of(&Request::write(FETCHER, OTHER).issued_by(p1));
    assert_eq!(m.test_access(fetch), Ok(Ok(0)));
    m.run_for(SimDuration::from_ps(10)).unwrap();
    let fetcher = m.find::<fetcher::Fetcher>("fetcher").expect("the fetcher");
    assert_eq!(
        m.model(fetcher).answers(),
        [Ok(0)],
        "read through the stamp"
    );
    let stamp = m.find::<stamp::Stamp>("stamp").expect("the stamp");
    let at = Instant::from_ps(100);
    assert_eq!(
        m.model(stamp).places(),
        [(at, 1), (at, 2)],
        "the mark, then the step as the model's next access"
    );
    let warned: Vec<_> = m
        .take_warnings()
        .kept
        .iter()
        .map(|w| (w.time, w.slot))
        .collect();
    assert_eq!(warned, [(at, stamp.slot())], "booked to the step's slot");
}

/// The stamp's `MARK` write, a test core read of [`OTHER`] through the stamp's step, and a second `MARK` write, all
/// at `at` on the test core's port `P1`: the stamp's places of that instant.
fn mark_step_mark(m: &mut Machine) -> Vec<(Instant, u32)> {
    let p1 = core_port(TestPort::P1);
    for req in [
        Request::write(STAMP, 1),
        Request::read(OTHER),
        Request::write(STAMP, 2),
    ] {
        assert_eq!(m.test_access(TestAccess::of(&req.issued_by(p1))), Ok(Ok(0)));
    }
    let stamp = m.find::<stamp::Stamp>("stamp").expect("the stamp");
    m.model(stamp).places()
}

/// A step that no handler runs (the test core's walk) at instant 0 is an access of its model as well: it takes the
/// model's next place after the `MARK` write (the model's operations at power-on take the first places of 0),
/// not 0 and not the mark's, and the second mark the place after it.
#[test]
fn a_step_at_instant_zero_takes_its_models_next_place() {
    let mut m = gated_rig();
    let places = mark_step_mark(&mut m);
    let [(_, mark), (_, step), (_, later)] = places[..] else {
        panic!("two marks and a step: {places:?}")
    };
    let at: Vec<_> = places.iter().map(|&(at, _)| at).collect();
    assert_eq!(at, [Instant::ZERO; 3], "all at instant 0");
    assert_eq!(
        (step, later),
        (mark + 1, mark + 2),
        "the step numbered between the marks"
    );
}

/// After a step, a later operation of the step's model at the same instant takes the next place, so what the step
/// recorded orders before it: places 1 (mark), 2 (step), 3 (mark) at 100 ps.
#[test]
fn a_later_operation_of_the_step_model_orders_after_the_step() {
    let mut m = gated_rig();
    m.run_for(SimDuration::from_ps(100)).unwrap();
    let at = Instant::from_ps(100);
    assert_eq!(mark_step_mark(&mut m), [(at, 1), (at, 2), (at, 3)]);
}

// ---------------------------------------------------------------- a kept-bus access through the chains

/// `ADDR` (a write reads that address through the kept `bus`, at once).
macro_rules! addr_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            ADDR @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A bus master of the kept `bus` parameter (`DV3-test-model-bus`): a write of `ADDR` reads that address through its
/// one port in the same instant and keeps the answer. With bit 0 of `ADDR` set it names port index 1 instead, which
/// it doesn't declare (`DV4-bus-port-untyped`): it reads the word at the address without the bit, then asks a bulk
/// copy of it to the word after, and keeps both answers.
#[sim_regs_macro::model(regs = addr_regs)]
pub mod fetcher {
    use sim_periph::model::PortNumber;
    use sim_periph::time::{Now, Stamp, Step};
    use sim_periph::{
        Bus, BusError, FieldWrite, MasterAccess, SimDuration, Size, State, access::NeutralAttrs,
    };
    use sim_types::Addr;

    /// The description.
    pub struct Fetcher {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        from: State<u32>,
        go: Stamp,
        answers: State<Vec<Result<u32, BusError>>>,
        copies: State<Vec<bool>>,
    }

    impl Model {
        #[write(ADDR.V)]
        fn addr(&mut self, req: FieldWrite<FetcherAddr, u32>) {
            *self.from = req.written();
            self.go.record_after(SimDuration::ZERO);
        }

        #[on(Step::events(&self.go))]
        fn fetch(&mut self, bus: &mut dyn Bus) {
            let (addr, undeclared) = (*self.from & !1, *self.from & 1 != 0);
            let now = Now::default().instant();
            let access = MasterAccess {
                addr: Addr::new(addr),
                size: Size::Word,
                now,
                attrs: NeutralAttrs::PRIVILEGED,
            };
            if !undeclared {
                self.answers.push(bus.on(()).read(access));
                return;
            }
            let mut on = bus.on(PortNumber::<0, 1>::try_from(1).unwrap());
            self.answers.push(on.read(access));
            let copied = on.copy(Addr::new(addr), Addr::new(addr + 4), 4, now);
            self.copies.push(copied);
        }

        /// The answers of the reads.
        pub(crate) fn answers(&self) -> Vec<Result<u32, BusError>> {
            (*self.answers).clone()
        }

        /// The answers of the bulk copies on the undeclared port.
        pub(crate) fn copies(&self) -> Vec<bool> {
            (*self.copies).clone()
        }
    }
}

/// Where the harness places the [`Fetcher`](fetcher::Fetcher).
const FETCHER: u32 = 0x4000_3000;

/// `DV4-kept-bus-timing` on the chains: a kept-bus read of the [`Slow`] behind a [`lag::Lag`] goes on at once past the
/// step's latency; `DR` answers after its own latency, at once; `RS` stalls while the `Slow` is busy and answers the
/// bus error.
#[test]
fn a_kept_bus_access_through_the_chains_completes_at_once() {
    let slow = Slow::default();
    let (bus, lag, fetcher) = (slow.bus(), lag::Lag::default(), fetcher::Fetcher::default());
    let clk = lag.clk();
    let mut h = crate::Harness::default()
        .at(SLOW, slow)
        .at(FETCHER, fetcher)
        .with(SLOW..SLOW + 0x400, lag.middleware())
        .join(lag)
        .build()
        .expect("the harness builds");
    let mhz25 = Freq::hz(25_000_000).ok();
    h.clock(&bus, mhz25);
    h.clock(&clk, mhz25);
    let write = |h: &mut crate::Harness, addr, v| {
        let written = h.access(Request::write(addr, v));
        assert_eq!(written, sim_periph::model::Reply::ok(0), "{addr:#x}");
    };
    write(&mut h, SLOW + 0xC, 2);
    write(&mut h, FETCHER, SLOW);
    h.advance(SimDuration::from_ps(1));
    write(&mut h, SLOW + 0x10, 1_000);
    write(&mut h, FETCHER, SLOW + 0x18);
    h.advance(SimDuration::from_ps(1));
    let answers =
        h.inspect(|f: &<fetcher::Fetcher as sim_periph::model::Description>::Model| f.answers());
    assert_eq!(
        answers,
        [Ok(1), Err(BusError::Denied)],
        "DR's first pop; RS stalled while busy"
    );
}

/// An access on a port index the [`Fetcher`](fetcher::Fetcher) doesn't declare, while the harness's interconnect
/// attaches its declared port, answers `Unmapped` (`DV4-bus-port-untyped`): the read of the harness memory, which its
/// declared port reads; the bulk copy on it is not made (no view of the index learns a page). Neither takes the old
/// table, which reaches every part.
#[test]
fn an_undeclared_port_beside_attached_ports_is_unmapped() {
    type Model = <fetcher::Fetcher as sim_periph::model::Description>::Model;
    const SRAM: u32 = 0x2000_0000;
    let fetcher = fetcher::Fetcher::default();
    let mut h = crate::Harness::default()
        .at(SRAM, Memory::new(0x10))
        .at(FETCHER, fetcher)
        .build()
        .expect("the harness builds");
    let write = |h: &mut crate::Harness, addr, v| {
        let written = h.access(Request::write(addr, v));
        assert_eq!(written, sim_periph::model::Reply::ok(0), "{addr:#x}");
    };
    h.advance(SimDuration::from_ps(100));
    write(&mut h, SRAM, 7);
    write(&mut h, FETCHER, SRAM);
    h.advance(SimDuration::from_ps(1));
    write(&mut h, FETCHER, SRAM | 1);
    h.advance(SimDuration::from_ps(1));
    let answers = h.inspect(|f: &Model| f.answers());
    assert_eq!(
        answers,
        [Ok(7), Err(BusError::Unmapped)],
        "port 0, then index 1"
    );
    let copies = h.inspect(|f: &Model| f.copies());
    assert_eq!(copies, [false], "no bulk copy on index 1");
}

/// A CPU load whose walk a latency pauses, in a loop, allocates nothing once warm (coding-guidelines.md "Runtime
/// hygiene", a paused access): the pause's buffers go back to its chain at the resume, and the log keeps its
/// buffer. `ldr r1, [r0]` (`DR` of a [`Slow`] behind a [`lag::Lag`]), `b` back to it, for 2 us after 2 us; then a
/// loop whose `ldm` the CPU stops and replays.
#[test]
fn a_paused_cpu_access_in_steady_state_allocates_nothing() {
    let mut m = chained(
        sim_engine::EngineConfig::compile_first(),
        &chained_program(SLOW_LAGGED, &[LDR_R1_DR, 0xE7FD]),
    );
    run(&mut m, 2_000);
    let pops = seen_slow(&m).pops;
    sim_engine::set_attribution(true);
    sim_engine::discard_allocs();
    run(&mut m, 2_000);
    let allocs = sim_engine::take_allocs();
    sim_engine::set_attribution(false);
    assert_eq!(seen_slow(&m).pops - pops, 25, "a load every two edges");
    assert_eq!(allocs.count, 0);
    // The stop and the replay of an `ldm` too: `ldr r1, [r0]` (`DR`); `mov r3, r0`; `adds r3, #0x20`;
    // `ldm r3!, {r1, r2}` (`LA` and `LB`, behind the lag and each answering after edges of its own), `b` back.
    let program = chained_program(SLOW_LAGGED, &[LDR_R1_DR, 0x4603, 0x3320, 0xCB06, 0xE7FA]);
    let mut m = chained(sim_engine::EngineConfig::compile_first(), &program);
    run(&mut m, 2_000);
    let pops = seen_slow(&m).pops;
    sim_engine::set_attribution(true);
    sim_engine::discard_allocs();
    run(&mut m, 2_000);
    let allocs = sim_engine::take_allocs();
    sim_engine::set_attribution(false);
    assert!(seen_slow(&m).pops > pops, "the loop goes on");
    assert_eq!(
        allocs.count, 0,
        "the ldm's stops, resumes, log, and replays"
    );
}

/// What the [`Slow`] of a [`Chained`] saw.
fn seen_slow(m: &Machine) -> slow::Seen {
    m.model(m.find::<Slow>("slow").unwrap()).seen()
}
