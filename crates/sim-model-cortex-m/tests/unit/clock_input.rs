//! The core's clock is an input in the chip's state (specs/architecture/signals.md, "The core's clock"): the
//! core runs on the clock its input holds when a run starts; a clock changed between runs, by host code through
//! `CortexM::drive`, reaches the core at its next run, whose first cycle is the new clock's first edge at or after the
//! run's start; one changed during a run, by a write callback through a connection, ends the run at the boundary after
//! the write's instruction, and the core goes on there on the new clock (specs/architecture/agenda.md, "The early
//! end"). A recording callback target sees each access at the edge of its instruction's first cycle on the clock it ran
//! on, its exact value rounded up to a picosecond, from a `u128` reference of the test's own; so are the instants the
//! runs reach and the core's cycles.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Shape, Target,
    View,
};
use sim::signal::{Input, Output};
use sim::time::{Clock, Freq, Instant};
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
    clock: &'a mut Output<Clock>,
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
            self.clock.set(clock(SLOW, 0));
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
    device: Output<Clock>,
    source: Output<Clock>,
    clock: Input<Clock>,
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

/// Host code's clock source into the core's clock input: a producer with no target.
struct HostClock;

impl Connect<Hosted> for HostClock {
    type Value = Clock;
    const FROM: Option<u32> = None;
    const OUTPUT: fn(&Clocked) -> &Output<Clock> = |c| &c.source;
    const INPUT: fn(&mut Clocked) -> &mut Input<Clock> = |c| &mut c.clock;
}

/// The chip whose core's clock host code sets.
struct Hosted;

impl Chip for Hosted {
    type State = Clocked;
    const TARGETS: &'static [Target<Clocked>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<HostClock>()];
}

impl CortexMChip for Hosted {
    const CLOCK: fn(&Clocked) -> &Input<Clock> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// A read may change no bytes a fetch reads on the chip whose recorder, a producer with a read callback, backs no
/// bytes, and whose one consumer, the core, has no target: no consumer backs bytes (`Bus::READS_CHANGE`).
#[test]
fn reads_change_no_code_where_no_consumer_backs_bytes() {
    const { assert!(!Bus::<Switched>::READS_CHANGE) };
}

/// The recorder's clock into the core's clock input.
struct DeviceClock;

impl Connect<Switched> for DeviceClock {
    type Value = Clock;
    const FROM: Option<u32> = Some(DEVICE);
    const OUTPUT: fn(&Clocked) -> &Output<Clock> = |c| &c.device;
    const INPUT: fn(&mut Clocked) -> &mut Input<Clock> = |c| &mut c.clock;
}

/// The chip whose core's clock the recorder's write callback sets.
struct Switched;

impl Chip for Switched {
    type State = Clocked;
    const TARGETS: &'static [Target<Clocked>] = &TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<DeviceClock>()];
}

impl CortexMChip for Switched {
    const CLOCK: fn(&Clocked) -> &Input<Clock> = |c| &c.clock;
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
    let mut bus = Bus::<C>::new(Clocked {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        seen: Vec::new(),
        device: Output::new(clock(hz, anchor)),
        source: Output::new(clock(hz, anchor)),
        clock: Input::new(clock(hz, anchor)),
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
        core.drive(|c| c.source.set(clock(next, 0)));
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
    core.drive(|c| c.source.set(clock(SLOW, 0)));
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
        core.drive(|c| c.source.set(clock(next, 0)));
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
    assert_eq!(core.bus().state().clock.value(), clock(FAST, 0));
}
