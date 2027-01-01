//! The core's clock is an input in the chip's state (specs/architecture/signals.md, "The core's clock"): the
//! core runs on the clock its input holds when a run starts; a clock changed between runs, by host code through
//! `CortexM::drive`, reaches the core at its next run, whose first cycle is the new clock's first edge at or after the
//! run's start; one changed during a run, by a write callback through a connection, ends the run at the boundary after
//! the write's instruction, and the core goes on there on the new clock (specs/architecture/agenda.md, "The early
//! end"). A recording callback target sees each access at the edge of its instruction's first cycle on the clock it ran
//! on, its exact value rounded up to a picosecond, from a `u128` reference of the test's own; so are the instants the
//! runs reach and the core's cycles.

use core::num::NonZeroU32;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, MemoryView, Model, ModelId,
    Producer, Shape, Target, View,
};
use sim::signal::{Digital, Input, Level, Outputs, Word};
use sim::time::{Clock, CycleAt, Freq, Instant};
use sim_arch_armv8m::{Fpu, Stop as Reason};
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
use sim_test_support::allocations;

use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE};

/// The recording target's base, past the flash and the RAM.
const DEVICE: u32 = 0x4000_0000;
const DEVICE_SIZE: u32 = 0x100;
/// The recorder's register whose write sets its clock to 48 MHz.
const SWITCH: u32 = 4;

/// Picoseconds per second.
const TICKS: u128 = 1_000_000_000_000;

/// 160 MHz and 48 MHz.
const FAST: u64 = 160_000_000;
const SLOW: u64 = 48_000_000;

/// The clock of `hz` whose edge 0 falls at `anchor` ps.
fn clock(hz: u64, anchor: u64) -> Clock {
    Clock::new(
        Freq::from_hz(hz).expect("hz is a frequency"),
        Instant::from_ps(anchor),
    )
}

/// A target that records the instant of each access, and whose write of [`SWITCH`] sets its clock output to 48 MHz;
/// a read answers 0. One callback range both ways over its window, no bytes.
struct Recorder<'a> {
    seen: &'a mut Vec<Instant>,
    clock: &'a mut Outputs<Digital, 1>,
}

impl MemoryView for Recorder<'_> {
    const SIZE: u32 = DEVICE_SIZE;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: DEVICE_SIZE,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        self.seen.push(access.instant().into());
        Ok(0)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        self.seen.push(access.instant().into());
        if access.offset() == SWITCH {
            self.clock.set(0, Digital::clock(clock(SLOW, 0)));
        }
        Ok(())
    }
}

/// The test chip's state: the flash, the RAM, the recorder's instants and clock output, host code's clock source, and
/// the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Clocked {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    seen: Vec<Instant>,
    device: Outputs<Digital, 1>,
    source: Outputs<Digital, 1>,
    clock: Input<Digital>,
}

/// The test chip's targets, for either chip.
const fn targets() -> [Target<Clocked>; 3] {
    [
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |c: &mut Clocked, view, access| sim::memory::read(&mut c.flash, view, access),
            write: |c: &mut Clocked, view, access, value| {
                sim::memory::write(&mut c.flash, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
        },
        Target {
            base: DEVICE,
            shape: Shape::of::<Recorder<'static>>(),
            read: |c, view, access| {
                let mut recorder = Recorder {
                    seen: &mut c.seen,
                    clock: &mut c.device,
                };
                sim::memory::read(&mut recorder, view, access)
            },
            write: |c, view, access, value| {
                let mut recorder = Recorder {
                    seen: &mut c.seen,
                    clock: &mut c.device,
                };
                sim::memory::write(&mut recorder, view, access, value)
            },
        },
    ]
}

const TARGETS: [Target<Clocked>; 3] = targets();

/// Host code's output, its clock source.
struct Source;

impl<C: Chip<State = Clocked>> Producer<C> for Source {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = None;
    const OUTPUTS: fn(&mut Clocked) -> &mut Self::Outputs = |c| &mut c.source;
}

/// The recorder's output, its clock.
struct Device;

impl<C: Chip<State = Clocked>> Producer<C> for Device {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DEVICE));
    const OUTPUTS: fn(&mut Clocked) -> &mut Self::Outputs = |c| &mut c.device;
}

/// Host code's clock source into the core's clock input: a producer with no model.
struct HostClock;

impl Consumer<Hosted> for HostClock {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Clocked) -> &mut Input<Digital> = |c| &mut c.clock;
}

/// The chip whose core's clock host code sets.
struct Hosted;

impl Chip for Hosted {
    type State = Clocked;
    const TARGETS: &'static [Target<Clocked>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Source, 0, HostClock>()];
}

impl CortexMChip for Hosted {
    const CLOCK: fn(&Clocked) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// A read may change no bytes a fetch reads on the chip whose recorder, a producer with a read callback, backs no
/// bytes, and whose one consumer, the core, has no model: no consumer backs bytes (`Bus::READS_CHANGE`).
#[test]
fn reads_change_no_code_where_no_consumer_backs_bytes() {
    const { assert!(!Bus::<Switched>::READS_CHANGE) };
}

/// The recorder's clock into the core's clock input.
struct DeviceClock;

impl Consumer<Switched> for DeviceClock {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Clocked) -> &mut Input<Digital> = |c| &mut c.clock;
}

/// The chip whose core's clock the recorder's write callback sets.
struct Switched;

impl Chip for Switched {
    type State = Clocked;
    const TARGETS: &'static [Target<Clocked>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Device, 0, DeviceClock>()];
}

impl CortexMChip for Switched {
    const CLOCK: fn(&Clocked) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// Four times `LDR r1, [r2]` (T1, §C2.4.78), Load 2; `STR r0, [r2, #4]` (T1, §C2.4.183), Store 2; `MOVS r0, #1`
/// (T1, §C2.4.119), Alu 1; `STRH r3, [r2, #8]` (T1, §C2.4.193), Store 2; `ADDS r0, #1` (T2, §C2.4.5), Alu 1: 8 cycles
/// each, the costs of `costs::m4` [100166 r0p1-04 Table 3-1].
const BODY: [u16; 5] = [0x6811, 0x6050, 0x2001, 0x8113, 0x3001];

/// The program at `ENTRY`: `MOVS r2, #1` at cycle 0 and `LSLS r2, r2, #30` (T2, §C2.4.101) at 1, Alu 1 each, r2 the
/// recorder's base; [`BODY`] four times from cycle 2; `BKPT` (§C2.4.25) at cycle 34, Exception 1.
fn program() -> Vec<u16> {
    let mut program = vec![0x2201, 0x0792];
    for _ in 0..4 {
        program.extend(BODY);
    }
    program.push(BKPT);
    program
}

/// The cycles of the program's accesses from the machine's start: in each body from cycle `c`, the `LDR` at `c`, the
/// `STR` at `c + 2`, and the `STRH` at `c + 5`.
fn accesses() -> Vec<u64> {
    (0..4)
        .flat_map(|k| [0, 2, 5].map(|at| 2 + 8 * k + at))
        .collect()
}

/// A segment of the core's cycles on one clock: its first cycle, the clock's frequency and anchor in ps, and the
/// clock's edge of its first cycle.
#[derive(Clone, Copy)]
struct Segment {
    cycle: u64,
    hz: u64,
    anchor: u64,
    edge: u64,
}

impl Segment {
    /// The segment from `cycle` on the clock of `hz` anchored at `anchor`, from its first edge at or after `start` ps:
    /// the least `n` whose instant, `anchor + ceil(n × 10^12 / hz)`, is at or after `start`.
    fn from(cycle: u64, (hz, anchor): (u64, u64), start: u64) -> Self {
        let edge = (0..u64::MAX)
            .find(|&n| instant_of(hz, anchor, n) >= start)
            .expect("an edge at or after the start");
        Self {
            cycle,
            hz,
            anchor,
            edge,
        }
    }
}

/// The instant of edge `n` of the clock of `hz` anchored at `anchor`, in ps, exactly: rounded up once.
fn instant_of(hz: u64, anchor: u64, n: u64) -> u64 {
    let ps = (u128::from(n) * TICKS).div_ceil(u128::from(hz));
    anchor + u64::try_from(ps).expect("an instant of the line")
}

/// The instant of the core's cycle `cycle`, on the last of `segments` that starts at or before it.
fn edge_of(segments: &[Segment], cycle: u64) -> Instant {
    let segment = segments
        .iter()
        .rev()
        .find(|s| s.cycle <= cycle)
        .expect("a segment holds the cycle");
    Instant::from_ps(instant_of(
        segment.hz,
        segment.anchor,
        segment.edge + cycle - segment.cycle,
    ))
}

/// The core of the chip `C` with the program in its flash, its clock source and its clock input `(hz, anchor)`.
fn core<C: CortexMChip<State = Clocked>>(hz: u64, anchor: u64) -> CortexM<C> {
    core_running::<C>(hz, anchor, &program())
}

/// The core of the chip `C` with `code` at `ENTRY`, its clock source and its clock input `(hz, anchor)`.
fn core_running<C: CortexMChip<State = Clocked>>(hz: u64, anchor: u64, code: &[u16]) -> CortexM<C> {
    core_on(Digital::clock(clock(hz, anchor)), code)
}

/// The core of the chip `C` with `code` at `ENTRY`, its clock source and its clock input `source`.
fn core_on<C: CortexMChip<State = Clocked>>(source: Digital, code: &[u16]) -> CortexM<C> {
    let mut bus = Bus::<C>::new(Clocked {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        seen: Vec::new(),
        device: Outputs::new([source]),
        source: Outputs::new([source]),
        clock: Input::new(source),
    });
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&Flash::table().code(ENTRY, code).0);
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    CortexM::new(
        config,
        bus,
        Translator::new().expect("the translator builds"),
    )
}

/// The accesses `core` recorded against the reference on `segments`, and its halt at the edge of cycle 35.
fn check_accesses<C: CortexMChip<State = Clocked>>(core: &CortexM<C>, segments: &[Segment]) {
    let want: Vec<Instant> = accesses()
        .into_iter()
        .map(|cycle| edge_of(segments, cycle))
        .collect();
    assert_eq!(core.bus().state().seen, want);
    let stop = core.stop().expect("the core halted at the BKPT");
    assert_eq!(
        (stop.reason, stop.at, core.cycles().get()),
        (Reason::Halted, edge_of(segments, 35), 35)
    );
}

/// Host code switches the core's clock from 160 MHz to 48 MHz and back between runs: each access is on the old clock
/// through the run's end and on the new clock from its first edge at or after the next run's start, and so are the
/// reached instants and the cycles. The first run ends at cycle 9, at 56 250 ps; 48 MHz's first edge at or after it is
/// its edge 3, at 62 500 ps; the second run ends at cycle 30, at 500 000 ps, 160 MHz's edge 80. A run of the stopped
/// core changes nothing.
#[test]
fn host_code_switches_the_core_s_clock_between_runs() {
    let mut core = core::<Hosted>(FAST, 0);
    let mut segments = vec![Segment::from(0, (FAST, 0), 0)];
    for (until, next, cycles) in [(56_250, SLOW, 9), (500_000, FAST, 30)] {
        let reached = core.run_until(Instant::from_ps(until));
        assert_eq!(core.cycles().get(), cycles, "until {until}");
        assert_eq!(reached, edge_of(&segments, cycles), "until {until}");
        core.drive(|c| c.source.set(0, Digital::clock(clock(next, 0))));
        segments.push(Segment::from(cycles, (next, 0), reached.as_ps()));
    }
    assert_eq!(
        segments.iter().map(|s| s.edge).collect::<Vec<_>>(),
        [0, 3, 80]
    );
    let end = Instant::from_ps(1_000_000);
    assert_eq!(core.run_until(end), end);
    check_accesses(&core, &segments);
    // A stopped core reaches the instant it is given, its stop as it was.
    let later = Instant::from_ps(2_000_000);
    assert_eq!(core.run_until(later), later);
    check_accesses(&core, &segments);
}

/// Host code's drive is an operation at the core's now: the core's clock input takes its change at the instant the run
/// reached, 56 250 ps, not at the bus's earlier now.
#[test]
fn a_drive_changes_an_input_at_the_core_s_now() {
    let mut core = core::<Hosted>(FAST, 0);
    let reached = core.run_until(Instant::from_ps(56_250));
    core.drive(|c| c.source.set(0, Digital::clock(clock(SLOW, 0))));
    assert_eq!(core.bus().state().clock.last().at, reached);
}

/// A write callback that sets a clock output into the core's input during a run, the first `STR` at cycle 4, 25 000 ps:
/// the run ends at the boundary after it, cycle 6 at 37 500 ps, and the core goes on on the new clock from its first
/// edge at or after it, its edge 2 at 41 667 ps, within the same `run_until`. The run to 125 000 ps reaches the first
/// boundary at or after it on the slow segment: the `MOVS` at cycle 6, the `STRH` at 7, the `ADDS` at 9, and the next
/// `LDR` at cycle 10, 48 MHz's edge 2 + 4 = 6, exactly 125 000 ps.
#[test]
fn a_clock_changed_during_a_run_switches_the_core_at_the_boundary_after_its_store() {
    let mut core = core::<Switched>(FAST, 0);
    let fast = Segment::from(0, (FAST, 0), 0);
    let reached = core.run_until(Instant::from_ps(125_000));
    assert_eq!(
        core.bus().state().clock.last().at,
        Instant::from_ps(25_000),
        "the STR at cycle 4"
    );
    let slow = Segment::from(6, (SLOW, 0), edge_of(&[fast], 6).as_ps());
    assert_eq!(slow.edge, 2);
    assert_eq!(
        (reached, core.cycles().get()),
        (Instant::from_ps(125_000), 10)
    );
    assert_eq!(reached, edge_of(&[fast, slow], 10));
    core.run_until(Instant::from_ps(1_000_000));
    check_accesses(&core, &[fast, slow]);
}

/// A clock anchored at 1 000 ps starts the core at its edge 0: every access and the halt 1 000 ps later than at 0.
#[test]
fn a_clock_anchored_at_1_000_ps_starts_the_core_at_its_edge_0() {
    let mut core = core::<Hosted>(FAST, 1_000);
    core.run_until(Instant::from_ps(1_000_000));
    check_accesses(&core, &[Segment::from(0, (FAST, 1_000), 0)]);
    assert_eq!(
        core.bus().state().seen[0],
        Instant::from_ps(1_000 + 2 * 6_250)
    );
}

/// A core whose input never changes runs as today: in slices, each reaching the edge of its cycles on its one clock.
#[test]
fn a_core_whose_clock_never_changes_runs_as_today() {
    let mut core = core::<Hosted>(SLOW, 0);
    let segments = [Segment::from(0, (SLOW, 0), 0)];
    for until in [1, 62_500, 104_167, 145_834, 250_000, 300_000, 437_500] {
        let reached = core.run_until(Instant::from_ps(until));
        assert_eq!(
            reached,
            edge_of(&segments, core.cycles().get()),
            "until {until}"
        );
    }
    core.run_until(Instant::from_ps(1_000_000));
    check_accesses(&core, &segments);
}

/// `ADDS r0, #1` (T2, §C2.4.5) and `B` back to it (T2, §C2.4.19: -6 from the pc of 4 past it).
const ADDS_LOOP: [u16; 2] = [0x3001, 0xE7FD];

/// Runs across changes of the core's clock allocate nothing (coding-guidelines.md, "Runtime hygiene").
#[test]
fn runs_across_changes_of_the_core_s_clock_allocate_nothing() {
    let mut core = core_running::<Hosted>(FAST, 0, &ADDS_LOOP);
    let mut until = 0;
    let mut step = |core: &mut CortexM<Hosted>, k: u64| {
        until += 100_000;
        core.run_until(Instant::from_ps(until));
        let next = if k.is_multiple_of(2) { SLOW } else { FAST };
        core.drive(|c| c.source.set(0, Digital::clock(clock(next, 0))));
    };
    for k in 0..2 {
        step(&mut core, k);
    }
    let counted = allocations(|| {
        for k in 0..100 {
            step(&mut core, k);
        }
    });
    assert_eq!(counted, 0);
    assert!(core.stop().is_none());
    assert_eq!(
        core.bus().state().clock.value(),
        Digital::clock(clock(FAST, 0))
    );
}

// ---- a clock that stops, ends, or hasn't started ----

/// The clock of `hz` anchored at 0 for its first `rises` rises, low after.
fn ending(hz: u64, rises: u32) -> Digital {
    let one = NonZeroU32::MIN;
    Digital::periodic(
        clock(2 * hz, 0),
        one,
        one,
        NonZeroU32::new(rises),
        Level::Low,
    )
}

/// Host code stops the clock at cycle 9, by either level, and starts another at 300 001 ps: between them the core
/// reaches every instant it is given and uses no cycle, and its next cycle is the new clock's first edge at or after the
/// start.
#[test]
fn a_level_stops_the_core_and_a_clock_starts_it_again() {
    for level in [Digital::LOW, Digital::HIGH] {
        let mut core = core::<Hosted>(FAST, 0);
        core.run_until(Instant::from_ps(56_250));
        core.drive(|c| c.source.set(0, level));
        for until in [60_000, 300_001] {
            let until = Instant::from_ps(until);
            assert_eq!(core.run_until(until), until);
            assert_eq!(core.cycles().get(), 9);
        }
        core.drive(|c| c.source.set(0, Digital::clock(clock(SLOW, 0))));
        assert_eq!(
            core.bus().state().clock.last().at,
            Instant::from_ps(300_001)
        );
        core.run_until(Instant::from_ps(2_000_000));
        let fast = Segment::from(0, (FAST, 0), 0);
        check_accesses(&core, &[fast, Segment::from(9, (SLOW, 0), 300_001)]);
    }
}

/// A core whose clock input is a level at its reset uses no cycle until a clock starts, in one run or in many: its cycle
/// 0 is then that clock's first edge at or after the start.
#[test]
fn a_reset_on_a_level_waits_for_the_first_clock() {
    for level in [Digital::LOW, Digital::HIGH] {
        for step in [1_000, 100_001] {
            let mut core = core_on::<Hosted>(level, &program());
            let mut until = 0;
            while until < 100_001 {
                until = 100_001.min(until + step);
                let until = Instant::from_ps(until);
                assert_eq!((core.run_until(until), core.cycles().get()), (until, 0));
            }
            assert_eq!(core.stop(), None);
            core.drive(|c| c.source.set(0, Digital::clock(clock(FAST, 0))));
            core.run_until(Instant::from_ps(2_000_000));
            check_accesses(&core, &[Segment::from(0, (FAST, 0), 100_001)]);
        }
    }
}

/// A clock of 10 rises stops the core by itself after the instruction at its last, cycle 9, with no change delivered, in
/// one run or in many: the load at cycle 10 waits for the next clock.
#[test]
fn a_clock_that_ends_stops_the_core_with_no_change() {
    for step in [1_000, 6_250, 1_000_000] {
        let mut core = core_on::<Hosted>(ending(FAST, 10), &program());
        for until in (step..=1_000_000).step_by(step) {
            core.run_until(Instant::from_ps(until as u64));
        }
        assert_eq!(core.cycles().get(), 10, "{step}");
        assert_eq!(core.bus().state().clock.last().at, Instant::from_ps(0));
        let later = Instant::from_ps(1_000_001);
        assert_eq!(core.run_until(later), later);
        core.drive(|c| c.source.set(0, Digital::clock(clock(SLOW, 0))));
        core.run_until(Instant::from_ps(3_000_000));
        let fast = Segment::from(0, (FAST, 0), 0);
        check_accesses(&core, &[fast, Segment::from(10, (SLOW, 0), 1_000_001)]);
    }
}

/// `rises` rises of 10 kHz from 0, endless for `None`, each high for one tick of 160 MHz: 100 us from one to the next.
fn sparse(rises: Option<u32>) -> Digital {
    let rest = NonZeroU32::new(15_999).expect("not 0");
    let count = rises.and_then(NonZeroU32::new);
    Digital::periodic(clock(FAST, 0), NonZeroU32::MIN, rest, count, Level::Low)
}

/// After the last rise of a signal the core's now is the chip's time, however long the signal's period: a run ends at the
/// instant it is given, and a clock that host code starts there gives the next cycle. The last instruction is the MOVS at
/// cycle 0, of 1 cycle, or the LDR at cycle 2, of 2.
#[test]
fn a_clock_that_ends_with_a_long_rest_leaves_the_core_at_the_run_s_end() {
    for (rises, cycles, last) in [(1, 1, 0), (3, 4, 200_000_000)] {
        for after in [1, 6_250, 10_000, 99_999_999, 100_000_001] {
            let mut core = core_on::<Hosted>(sparse(Some(rises)), &program());
            let until = last + after;
            let end = Instant::from_ps(until);
            assert_eq!(core.run_until(end), end, "{rises} {after}");
            assert_eq!(core.cycles().get(), cycles, "{rises} {after}");
            core.drive(|c| c.source.set(0, Digital::clock(clock(SLOW, 0))));
            assert_eq!(core.bus().state().clock.last().at, end);
            core.run_until(Instant::from_ps(until + 2_000_000));
            let sparse = Segment::from(0, (10_000, 0), 0);
            check_accesses(&core, &[sparse, Segment::from(cycles, (SLOW, 0), until)]);
        }
    }
}

/// Runs cut anywhere around the last rise, at 200 us, never take the core's now back, and from there on each ends at the
/// instant it is given.
#[test]
fn the_core_s_now_never_goes_back_at_the_end_of_its_clock() {
    for step in [7_001, 1_000_000, 33_333_333] {
        let mut core = core_on::<Hosted>(sparse(Some(3)), &program());
        let mut now = Instant::from_ps(0);
        for k in 0..100 {
            let until = Instant::from_ps(199_990_000 + k * step);
            let reached = core.run_until(until);
            assert!(reached >= now.max(until), "{until:?}");
            if until > Instant::from_ps(200_000_000) {
                assert_eq!(reached, until);
            }
            core.drive(|_| ());
            assert!(core.bus().now() >= now);
            now = reached;
        }
        assert_eq!(core.cycles().get(), 4, "{step}");
    }
}

/// A signal of 1 Hz ticks with the longest rest has its next rise past the last instant: one cycle, and every run ends at
/// its own instant.
#[test]
fn a_clock_with_one_rise_in_the_range_leaves_the_core_at_the_run_s_end() {
    let slow = Digital::periodic(
        clock(1, 0),
        NonZeroU32::MIN,
        NonZeroU32::MAX,
        None,
        Level::Low,
    );
    let mut core = core_on::<Hosted>(slow, &program());
    for until in [1, 10_000, u64::MAX - 1, u64::MAX] {
        let until = Instant::from_ps(until);
        assert_eq!((core.run_until(until), core.cycles().get()), (until, 1));
    }
}

/// A core whose clock has one rise in all, at 1 000 ps, starts at it, as on any clock.
#[test]
fn a_clock_of_one_rise_starts_the_core_at_it() {
    let once = Digital::pulse(clock(FAST, 1_000), CycleAt::ZERO);
    let mut core = core_on::<Hosted>(once, &program());
    let rise = Instant::from_ps(1_000);
    assert_eq!(
        (core.run_until(Instant::from_ps(0)), core.cycles().get()),
        (rise, 0)
    );
}

/// A core that waits on a level, and gets a clock of one rise, at 20 000 ps: its one instruction, the BKPT, halts it
/// there.
#[test]
fn a_switch_to_a_clock_of_one_rise_takes_the_core_to_it() {
    let mut core = core_on::<Hosted>(Digital::LOW, &[BKPT]);
    core.run_until(Instant::from_ps(10_000));
    let once = Digital::pulse(clock(FAST, 20_000), CycleAt::ZERO);
    core.drive(|c| c.source.set(0, once));
    core.run_until(Instant::from_ps(50_000));
    let stop = core.stop().expect("the core halted at the BKPT");
    assert_eq!(
        (stop.reason, stop.at),
        (Reason::Halted, Instant::from_ps(20_000))
    );
}

/// The chip whose recorder's store of [`SWITCH`] has its model start 48 MHz `AFTER` ps later, the core's clock left as it
/// is.
struct Armed<const AFTER: u64>;

/// The recorder's clock into the core's clock input, on any chip.
struct ArmedClock;

impl<const AFTER: u64> Consumer<Armed<AFTER>> for ArmedClock {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Clocked) -> &mut Input<Digital> = |c| &mut c.clock;
}

impl<const AFTER: u64> Chip for Armed<AFTER> {
    type State = Clocked;
    const TARGETS: &'static [Target<Clocked>] = &{
        let mut targets = targets();
        targets[2].write = |c, view, access, _| {
            c.seen.push(access.instant().into());
            if access.offset() == SWITCH {
                let start = access.instant().as_ps() + AFTER;
                view.wake_at(Some(Instant::from_ps(start)));
            }
            Ok(())
        };
        targets
    };
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Device, 0, ArmedClock>()];
    const MODELS: &'static [Model<Clocked>] = &[Model::at(&[DEVICE], |c, _, _| {
        c.device.set(0, Digital::clock(clock(SLOW, 0)));
    })];
}

impl<const AFTER: u64> CortexMChip for Armed<AFTER> {
    const CLOCK: fn(&Clocked) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// The store at cycle 4, of 2 cycles, falls on the clock's last rise, at 400 us, and arms the model `AFTER` ps later: the
/// model wakes at its instant, and the core's cycle 6 is the first edge of the model's clock at or after it.
fn check_armed<const AFTER: u64>() {
    let mut core = core_on::<Armed<AFTER>>(sparse(Some(5)), &program());
    core.run_until(Instant::from_ps(400_000_000 + AFTER + 2_000_000));
    let slow = Segment::from(6, (SLOW, 0), 400_000_000 + AFTER);
    check_accesses(&core, &[Segment::from(0, (10_000, 0), 0), slow]);
}

#[test]
fn a_wake_up_near_the_last_cycle_of_a_clock_that_ends_is_at_its_instant() {
    check_armed::<1>();
    check_armed::<6_250>();
    check_armed::<6_251>();
    check_armed::<99_999_999>();
}

/// The chip whose recorder's store of [`SWITCH`] stops the core's own clock, and whose model starts 48 MHz 1 us after
/// it.
struct Gated;

/// The recorder's clock into the core's clock input.
struct GatedClock;

impl Consumer<Gated> for GatedClock {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Clocked) -> &mut Input<Digital> = |c| &mut c.clock;
}

/// [`TARGETS`] with the recorder's gating write.
const GATED: [Target<Clocked>; 3] = {
    let mut targets = targets();
    targets[2].write = |c, view, access, _| {
        c.seen.push(access.instant().into());
        if access.offset() == SWITCH {
            c.device.set(0, Digital::LOW);
            let start = access.instant().as_ps() + 1_000_000;
            view.wake_at(Some(Instant::from_ps(start)));
        }
        Ok(())
    };
    targets
};

impl Chip for Gated {
    type State = Clocked;
    const TARGETS: &'static [Target<Clocked>] = &GATED;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Device, 0, GatedClock>()];
    const MODELS: &'static [Model<Clocked>] = &[Model::at(&[DEVICE], |c, _, _| {
        c.device.set(0, Digital::clock(clock(SLOW, 0)));
    })];
}

impl CortexMChip for Gated {
    const CLOCK: fn(&Clocked) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// Each store at cycles 4, 12, 20, and 28 stops the core's clock at the boundary after it, 2 cycles later; the chip's
/// time goes on to its model, which starts the clock 1 us after the store, all in one `run_until`.
#[test]
fn a_store_that_stops_its_core_s_clock_waits_for_the_model_that_starts_it() {
    let mut core = core::<Gated>(FAST, 0);
    core.run_until(Instant::from_ps(20_000_000));
    let mut segments = vec![Segment::from(0, (FAST, 0), 0)];
    for store in [4, 12, 20, 28] {
        let start = edge_of(&segments, store).as_ps() + 1_000_000;
        segments.push(Segment::from(store + 2, (SLOW, 0), start));
    }
    check_accesses(&core, &segments);
}

/// The bits of a word are no clock's edges, and the core counts a clock's: it panics on them
/// (`core-clock-is-periodic`).
#[test]
#[should_panic(expected = "a core's clock is a level or periodic")]
fn a_core_on_the_bits_of_a_word_panics() {
    let word = Word::new(0b101, 3).expect("3 bits");
    let bits = Digital::bits(
        clock(FAST, 0),
        NonZeroU32::MIN,
        word,
        Level::Low,
        Level::Low,
    );
    let _ = core_on::<Hosted>(bits, &program());
}
