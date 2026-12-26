//! The code tracking is the bus's (specs/architecture/memory.md, "Code tracking"): cores that run on one bus in turns, a
//! core that runs on two, buses swapped and cloned between runs, and host code's writes. Each core then runs the bytes
//! its bus holds, on a translator of its own and on one that all share, and a run after no change flushes nothing.

use core::mem::swap;

use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim::time::{CoreClock, CycleAt, CycleCount, Instant};
use sim::{Budget, CoreState};
use sim_arch_armv8m::{Armv8m, Exception, ExecutionState};
use sim_engine::__private::stats;
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::Ram;

use crate::{BKPT, arch, bkpt, clock};

/// The chip: a RAM at 0, which holds the code.
struct OneRam;

impl Chip for OneRam {
    type State = Ram<0x400>;
    const TARGETS: &'static [Target<Ram<0x400>>] = &[Target {
        base: 0,
        shape: Shape::of::<Ram<0x400>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
}

/// `MOVS r0, #n` (T1, §C2.4.119).
const fn movs(n: u16) -> u16 {
    0x2000 | n
}

/// `STRH r1, [r2]` (T1, §C2.4.233).
const STRH: u16 = 0x8011;

/// Where the first program lies: `MOVS r0, #n`, then `BKPT`.
const FIRST: u32 = 0x100;
/// Where the second lies, of the same form.
const SECOND: u32 = 0x140;
/// Where the program lies that stores r1 at r2, then `BKPT`.
const STORE: u32 = 0x200;

/// The bus whose first program gives `first` in r0, its second `second`.
fn bus(first: u16, second: u16) -> TrackedBus<OneRam> {
    let mut bus = Bus::new(Ram);
    let ram = bus.view_mut(0).expect("the RAM has a view");
    for (at, code) in [(FIRST, movs(first)), (SECOND, movs(second)), (STORE, STRH)] {
        let bytes = [code, BKPT].map(u16::to_le_bytes).concat();
        ram[at as usize..][..4].copy_from_slice(&bytes);
    }
    TrackedBus::new(bus)
}

/// The translators of a case: one each, or one that all share.
struct Translators(Vec<Translator<Armv8m, OneRam>>);

impl Translators {
    fn new(count: usize) -> Self {
        let translator = || Translator::new().expect("the translator builds");
        Self((0..count).map(|_| translator()).collect())
    }

    /// The flushes of all.
    fn flushes(&self) -> u64 {
        self.0.iter().map(|t| stats(t).flushes).sum()
    }

    /// Runs `core` on `bus` from `pc` to the program's `BKPT`, on the `k`th translator or the one: r0 after it.
    fn run(
        &mut self,
        k: usize,
        core: &mut Core<Armv8m>,
        bus: &mut TrackedBus<OneRam>,
        pc: u32,
    ) -> u32 {
        let state = core.arch_mut().state_mut();
        (state.pc, state.exception) = (pc, Exception::None.into());
        state.execution_state = ExecutionState::Running.into();
        let budget = Budget {
            clock: CoreClock::new(clock()),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(1_000),
        };
        let count = self.0.len();
        let end: CoreState<_> = self.0[k % count].run(core, bus, budget).core;
        assert_eq!(end, bkpt(pc + 2));
        core.arch().state().r[0]
    }
}

/// A core in Thumb state with halting debug, r1 `MOVS r0, #7`, r2 the first program.
fn core() -> Core<Armv8m> {
    let mut arch = arch(48);
    let state = arch.state_mut();
    (state.t, state.halting_debug) = (1, 1);
    (state.r[1], state.r[2]) = (u32::from(movs(7)), FIRST);
    Core::new(arch)
}

/// One core's store into the code the other runs: the other runs the new code, and the first too.
fn a_core_s_store_reaches_the_other_core_s_code(count: usize) {
    let mut all = Translators::new(count);
    let (mut bus, mut a, mut b) = (bus(1, 2), core(), core());
    assert_eq!(all.run(1, &mut b, &mut bus, FIRST), 1);
    assert_eq!(all.run(0, &mut a, &mut bus, FIRST), 1);
    all.run(0, &mut a, &mut bus, STORE);
    assert_eq!(all.run(1, &mut b, &mut bus, FIRST), 7);
    assert_eq!(all.run(0, &mut a, &mut bus, FIRST), 7);
}

/// The same store by the core's write from Rust, `__private::write`.
fn a_write_from_rust_reaches_both_cores(count: usize) {
    let mut all = Translators::new(count);
    let (mut bus, mut a, mut b) = (bus(1, 2), core(), core());
    assert_eq!(all.run(0, &mut a, &mut bus, FIRST), 1);
    assert_eq!(all.run(1, &mut b, &mut bus, FIRST), 1);
    let at = Transfer::new(FIRST, Width::W16).expect("an aligned transfer");
    sim_engine::__private::write(&mut bus, at, u32::from(movs(7)), Instant::from_ps(0))
        .expect("the RAM takes the write");
    assert_eq!(all.run(1, &mut b, &mut bus, FIRST), 7);
    assert_eq!(all.run(0, &mut a, &mut bus, FIRST), 7);
}

/// One core on two buses in turn, each bus with a translator of its own or one for both: it runs each bus's code. With
/// one for both, the key check tells the buses apart; with one each, a translator sees one bus only, and the case holds
/// that the core brings nothing of the other bus's code with it.
fn a_core_on_two_buses_runs_each_one_s_code(count: usize) {
    let mut all = Translators::new(count);
    let (mut x, mut y, mut a) = (bus(1, 2), bus(3, 4), core());
    for _ in 0..2 {
        assert_eq!(all.run(0, &mut a, &mut x, FIRST), 1);
        assert_eq!(all.run(1, &mut a, &mut y, FIRST), 3);
    }
}

/// Two buses swapped in place between runs: each core runs the code of the bus it is given, at the address where the
/// other's lay.
fn cores_whose_buses_are_swapped_run_the_other_s_code(count: usize) {
    let mut all = Translators::new(count);
    let (mut x, mut y, mut a, mut b) = (bus(1, 2), bus(3, 4), core(), core());
    assert_eq!(all.run(0, &mut a, &mut x, FIRST), 1);
    assert_eq!(all.run(1, &mut b, &mut y, FIRST), 3);
    swap(&mut x, &mut y);
    assert_eq!(all.run(0, &mut a, &mut x, FIRST), 3);
    assert_eq!(all.run(1, &mut b, &mut y, FIRST), 1);
    // The buses inside the owners, swapped by host code.
    swap(x.bus_mut(), y.bus_mut());
    assert_eq!(all.run(0, &mut a, &mut x, FIRST), 1);
    assert_eq!(all.run(1, &mut b, &mut y, FIRST), 3);
}

/// A clone of the bus, then a store into one: each core runs the code of its own.
fn a_clone_and_its_original_hold_their_own_code(count: usize) {
    let mut all = Translators::new(count);
    let (mut x, mut a, mut b) = (bus(1, 2), core(), core());
    assert_eq!(all.run(0, &mut a, &mut x, FIRST), 1);
    let mut y = x.clone();
    assert_eq!(all.run(1, &mut b, &mut y, FIRST), 1);
    all.run(0, &mut a, &mut x, STORE);
    assert_eq!(all.run(1, &mut b, &mut y, FIRST), 1);
    assert_eq!(all.run(0, &mut a, &mut x, FIRST), 7);
}

/// Host code's write between runs, by a transfer and by the view: both cores run the new code.
fn a_host_s_write_reaches_both_cores(count: usize) {
    let mut all = Translators::new(count);
    let (mut bus, mut a, mut b) = (bus(1, 2), core(), core());
    for (pc, r0) in [(FIRST, 1), (SECOND, 2)] {
        assert_eq!(all.run(0, &mut a, &mut bus, pc), r0);
        assert_eq!(all.run(1, &mut b, &mut bus, pc), r0);
    }
    let at = Transfer::new(FIRST, Width::W16).expect("an aligned transfer");
    bus.bus_mut()
        .write(at, u32::from(movs(5)), || Instant::from_ps(0))
        .expect("the RAM takes the write");
    assert_eq!(all.run(0, &mut a, &mut bus, FIRST), 5);
    assert_eq!(all.run(1, &mut b, &mut bus, FIRST), 5);
    // The write discarded the second program too: both translate it anew before the write by the view.
    assert_eq!(all.run(0, &mut a, &mut bus, SECOND), 2);
    assert_eq!(all.run(1, &mut b, &mut bus, SECOND), 2);
    let ram = bus.bus_mut().view_mut(0).expect("the RAM has a view");
    ram[SECOND as usize..][..2].copy_from_slice(&movs(6).to_le_bytes());
    assert_eq!(all.run(0, &mut a, &mut bus, SECOND), 6);
    assert_eq!(all.run(1, &mut b, &mut bus, SECOND), 6);
}

/// Cores in turns on one bus that nothing changes flush nothing, once each program is translated.
fn cores_in_turns_on_an_unchanged_bus_flush_nothing(count: usize) {
    let mut all = Translators::new(count);
    let (mut bus, mut a, mut b) = (bus(1, 2), core(), core());
    for _ in 0..2 {
        all.run(0, &mut a, &mut bus, FIRST);
        all.run(1, &mut b, &mut bus, SECOND);
    }
    let flushes = all.flushes();
    for _ in 0..3 {
        assert_eq!(all.run(0, &mut a, &mut bus, FIRST), 1);
        assert_eq!(all.run(1, &mut b, &mut bus, SECOND), 2);
    }
    assert_eq!(all.flushes(), flushes);
}

/// Runs `case` on `count` translators: one that all share, or one each.
fn check(case: fn(usize), count: usize) {
    case(count);
}

sim_test_support::test_each!(check; [
    a_core_s_store_reaches_the_other_core_s_code = super::a_core_s_store_reaches_the_other_core_s_code,
    a_write_from_rust_reaches_both_cores = super::a_write_from_rust_reaches_both_cores,
    a_core_on_two_buses_runs_each_one_s_code = super::a_core_on_two_buses_runs_each_one_s_code,
    cores_whose_buses_are_swapped_run_the_other_s_code = super::cores_whose_buses_are_swapped_run_the_other_s_code,
    a_clone_and_its_original_hold_their_own_code = super::a_clone_and_its_original_hold_their_own_code,
    a_host_s_write_reaches_both_cores = super::a_host_s_write_reaches_both_cores,
    cores_in_turns_on_an_unchanged_bus_flush_nothing = super::cores_in_turns_on_an_unchanged_bus_flush_nothing,
]; [
    on_one_shared = 1,
    on_one_each = 2,
]);

/// The target's shape is its model's (`shape-is-the-model-s`).
#[test]
fn the_target_s_shape_is_its_model_s() {
    assert_eq!(OneRam::TARGETS[0].shape, Shape::of::<Ram<0x400>>());
}

/// Two cores in turns on a bus with a master, no model, and no connection: the master's stores reach the one tracking.
mod with_a_master {
    use sim::memory::{Access, BusFault, CallbackRange, Master, MemoryView, Step, View};
    use sim::time::SimDuration;

    use super::{
        Armv8m, BKPT, Budget, Bus, Chip, Core, CoreClock, CycleAt, CycleCount, Exception,
        ExecutionState, FIRST, Instant, OneRam, Ram, Shape, Target, TrackedBus, Transfer,
        Translator, Width, clock, core, movs, stats,
    };

    /// The master's register: a write starts the master that many picoseconds after it.
    const START: u32 = 0x1000;

    struct Start;

    impl MemoryView for Start {
        const SIZE: u32 = 4;
        const BACKED: u32 = 0;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 4,
            read: false,
            write: true,
        }];

        fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
            Err(BusFault::new())
        }

        fn write(
            &mut self,
            view: &mut View<'_>,
            _: usize,
            access: Access,
            value: u32,
        ) -> Result<(), BusFault> {
            let delay = SimDuration::from_ps(u64::from(value));
            view.wake_at(Some(access.instant() + delay));
            Ok(())
        }
    }

    /// The RAM, and the master, which writes `MOVS r0, #7` over the first program's first instruction.
    struct Mastered;

    impl Chip for Mastered {
        type State = Ram<0x400>;
        const TARGETS: &'static [Target<Ram<0x400>>] = &[
            OneRam::TARGETS[0],
            Target {
                base: START,
                shape: Shape::of::<Start>(),
                read: |_, view, access| sim::memory::read(&mut Start, view, access),
                write: |_, view, access, value| sim::memory::write(&mut Start, view, access, value),
            },
        ];
        const MASTERS: &'static [Master<Ram<0x400>>] = &[Master {
            target: START,
            wake: |_, _, _| {
                Transfer::new(FIRST, Width::W16).map(|at| Step::Write(at, u32::from(movs(7))))
            },
            answer: |_, _, _, _| None,
        }];
    }

    /// Two cores with a translator each on one bus, whose first program gives 1 in r0.
    struct Pair {
        bus: TrackedBus<Mastered>,
        cores: [(Core<Armv8m>, Translator<Armv8m, Mastered>); 2],
    }

    impl Pair {
        fn new() -> Self {
            let mut bus = Bus::new(Ram);
            let ram = bus.view_mut(0).expect("the RAM has a view");
            let bytes = [movs(1), BKPT].map(u16::to_le_bytes).concat();
            ram[FIRST as usize..][..4].copy_from_slice(&bytes);
            let translator = || Translator::new().expect("the translator builds");
            Self {
                bus: TrackedBus::new(bus),
                cores: [(core(), translator()), (core(), translator())],
            }
        }

        /// Each core's r0 after it ran the first program, one after the other.
        fn round(&mut self) -> [u32; 2] {
            let Self { bus, cores } = self;
            cores.each_mut().map(|(core, translator)| {
                let state = core.arch_mut().state_mut();
                (state.pc, state.exception) = (FIRST, Exception::None.into());
                state.execution_state = ExecutionState::Running.into();
                let budget = Budget {
                    clock: CoreClock::new(clock()),
                    first: CycleAt::ZERO,
                    cycles: CycleCount::new(1_000),
                };
                translator.run(core, bus, budget);
                core.arch().state().r[0]
            })
        }

        /// The flushes of both translators.
        fn flushes(&self) -> u64 {
            let flushes = self.cores.iter().map(|core| stats(&core.1).flushes);
            flushes.sum()
        }

        /// Wakes what is due through `ps`.
        fn wake(&mut self, ps: u64) {
            self.bus
                .wake(Instant::from_ps(ps), Instant::from_ps(1_000_000));
        }
    }

    /// The word transfer of the start.
    fn start() -> Transfer {
        Transfer::new(START, Width::W32).expect("an aligned transfer")
    }

    /// The master's write into the code that both cores ran reaches both; a wake with nothing due flushes nothing.
    #[test]
    fn a_master_s_write_reaches_both_cores() {
        let mut pair = Pair::new();
        assert_eq!(pair.round(), [1, 1]);
        sim_engine::__private::write(&mut pair.bus, start(), 10, Instant::from_ps(0))
            .expect("the register takes the write");
        let flushes = pair.flushes();
        pair.wake(9);
        assert_eq!((pair.round(), pair.flushes()), ([1, 1], flushes));
        pair.wake(10);
        assert_eq!((pair.round(), pair.flushes()), ([7, 7], flushes + 2));
    }

    /// A master that host code starts between runs, for a later instant: the cores run the old code until it wakes, on
    /// the translation made since the host's write, and the new one after.
    #[test]
    fn a_master_that_the_host_starts_reaches_both_cores() {
        let mut pair = Pair::new();
        assert_eq!(pair.round(), [1, 1]);
        pair.bus
            .bus_mut()
            .write(start(), 10, || Instant::from_ps(0))
            .expect("the register takes the write");
        pair.wake(9);
        assert_eq!(pair.round(), [1, 1]);
        pair.wake(10);
        assert_eq!(pair.round(), [7, 7]);
    }
}
