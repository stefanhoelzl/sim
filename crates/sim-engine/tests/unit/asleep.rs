//! What a core's loop asks while its core sleeps (specs/architecture/agenda.md, "The run loop"): whether it sleeps and
//! until when (`Core::asleep`), and the wake-ups beside it (`TrackedBus::wake_asleep`), which stop after the first
//! instant that changed an input of the core, discard the translated code that they changed and no other, and set the
//! run's end to the instant they reached.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Change, Chip, Connection, Consumer, Master, MemoryView,
    ModelId, Producer, Shape, Step, Target, Transfer, View, Width,
};
use sim::signal::{Digital, Input, Outputs};
use sim::time::{CycleCount, Instant, SimDuration};
use sim::{CoreState, Execution, Translate as _};
use sim_arch_armv8m::{Armv8m, Armv8mState, ExecutionState};
use sim_engine::__private::stats;
use sim_engine::{Asleep, Translator};
use sim_model_bench::memory::Ram;

use crate::{B_SELF, RAM, Timed, arch, run, timed};

/// `WFI` (T1, §C2.4.304).
const WFI: u16 = 0xBF30;
/// `PendSV`'s number [DDI0553 rB.z §B3.9 p.80].
const PEND_SV: u32 = 14;

/// A running core doesn't sleep. One asleep by `WFI` does, with no event of its own, or, with `SysTick` on, its wrap: a
/// count of 0 with a reload of 99 wraps 100 cycles from now. Where its wake-up holds, `PendSV` pending, it is awake
/// after the question, and the run's own ask finds it so.
#[test]
fn a_core_sleeps_until_its_own_event_or_an_input() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[WFI, B_SELF], &[]);
    assert_eq!(core.asleep(), None);
    // The Wait's cost is 50: the run ends with it, asleep.
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    assert_eq!(core.asleep(), Some(Asleep { event: None }));
    // SYST_RVR, and SYST_CSR's ENABLE, TICKINT, and CLKSOURCE [DDI0553 rB.z §D1.2.243 p.1859, §D1.2.241 p.1855].
    for (addr, value) in [(0xE000_E014, 99), (0xE000_E010, 0b111)] {
        let word = Transfer::new(addr, Width::W32).expect("an aligned word");
        Armv8m::write_own(core.state_mut(), word, value, CycleCount::ZERO)
            .expect("a built register");
    }
    let event = Some(CycleCount::new(100));
    assert_eq!(core.asleep(), Some(Asleep { event }));
    core.state_mut().pending = 1 << PEND_SV;
    assert_eq!(core.asleep(), None);
    let running = u32::from(ExecutionState::Running);
    assert_eq!(core.state().execution_state, running);
    assert_eq!(core.arch_mut().execution(), Execution::Running);
}

/// The master's register: a write starts it that many picoseconds later.
const START: u32 = 0x4000_0000;

/// The state: the master's wake-ups, the one at which its line rises, and where it writes.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    ram: Ram<0x400>,
    wakes: u32,
    rises: u32,
    to: u32,
    line: Outputs<Digital, 1>,
    core: Input<Digital>,
}

struct Regs;

impl MemoryView for Regs {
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
        let after = SimDuration::from_ps(u64::from(value));
        view.wake_at(Some(access.instant() + after));
        Ok(())
    }
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        Target {
            base: RAM,
            shape: Shape::of::<Ram<0x400>>(),
            read: |toy, view, access| sim::memory::read(&mut toy.ram, view, access),
            write: |toy, view, access, value| sim::memory::write(&mut toy.ram, view, access, value),
        },
        Target {
            base: START,
            shape: Shape::of::<Regs>(),
            read: |_, view, access| sim::memory::read(&mut Regs, view, access),
            write: |_, view, access, value| sim::memory::write(&mut Regs, view, access, value),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromStart, 0, ToCore>()];
    // Each 100 ps: a halfword written, and the line at its wake-up.
    const MASTERS: &'static [Master<Toy>] = &[Master {
        target: START,
        wake: |toy, view, at| {
            toy.wakes += 1;
            view.wake_at(Some(at + SimDuration::from_ps(100)));
            if toy.wakes == toy.rises {
                toy.line.set(0, Digital::HIGH);
            }
            Transfer::new(toy.to, Width::W16).map(|to| Step::Write(to, 0x2007))
        },
        answer: |_, _, _, _| None,
    }];
}

/// The start register's output, its line.
struct FromStart;

impl Producer<Board> for FromStart {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(START));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

struct ToCore;

impl Consumer<Board> for ToCore {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.core;
}

/// Where the master writes: the program's first instruction, or beside it.
const FIRST: u32 = RAM + 0x100;
const BESIDE: u32 = RAM + 0x300;

const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// The word transfer of the master's register.
fn start() -> Transfer {
    Transfer::new(START, Width::W32).expect("an aligned transfer")
}

/// The core at `MOVS r0, #1; B .` (T1, §C2.4.119) at [`FIRST`], and the master, due at 100 ps and each 100 ps after,
/// which writes `MOVS r0, #7` at `to` and raises the line at its wake-up `rises`.
fn machine(to: u32, rises: u32) -> Timed<Board> {
    let mut bus = Bus::<Board>::new(Toy {
        ram: Ram,
        wakes: 0,
        rises,
        to,
        line: Outputs::new([Digital::LOW]),
        core: Input::new(Digital::LOW),
    });
    let code = [0x2001, B_SELF].map(u16::to_le_bytes).concat();
    bus.view_mut(RAM).expect("the RAM has a view")[0x100..0x104].copy_from_slice(&code);
    bus.write(start(), 100, || ps(0)).expect("started");
    let state = Armv8mState {
        t: 1,
        pc: FIRST,
        sp: RAM + 0x400,
        ..Armv8mState::default()
    };
    crate::timed_of(arch(48), state, bus)
}

/// The wake-ups go on to the one that raises the line, the third, at 300 ps, or, where none does, to their bound.
#[test]
fn the_wake_ups_beside_a_sleep_stop_at_a_change_of_the_core_s_input() {
    for (rises, reached, wakes) in [(3, 300, 3), (0, 1_000, 10)] {
        let mut core = machine(BESIDE, rises);
        assert_eq!(core.bus.wake_asleep(ps(1_000)), ps(reached));
        assert_eq!(core.bus().state().wakes, wakes);
    }
}

/// The code that a wake-up changed is discarded, and no other: the core that ran the program runs the new one, or keeps
/// its translation.
#[test]
fn the_wake_ups_beside_a_sleep_discard_the_code_that_they_change() {
    for (to, r0, flushed) in [(FIRST, 7, 1), (BESIDE, 1, 0)] {
        let mut translator = Translator::<Armv8m, Board>::new().expect("the translator builds");
        let mut core = machine(to, 0);
        run(&mut translator, &mut core, 10);
        assert_eq!(core.state().r[0], 1);
        let flushes = stats(&translator).flushes;
        core.bus.wake_asleep(ps(500));
        core.jump(FIRST);
        run(&mut translator, &mut core, 1_000);
        assert_eq!(
            (core.state().r[0], stats(&translator).flushes),
            (r0, flushes + flushed)
        );
    }
}

/// The run's end is the instant that the wake-ups reached, not the head that the wake-ups before them had left: an
/// access that sets a slot before it ends the run, and one that sets a slot at or after it doesn't.
#[test]
fn the_wake_ups_beside_a_sleep_set_the_run_s_end() {
    for (rises, end) in [(0, 1_000), (3, 300)] {
        for (at, ends) in [(end - 1, true), (end, false), (end + 1, false)] {
            let mut core = machine(BESIDE, rises);
            // Nothing is due yet: the run's end is the head, 100.
            assert_eq!(core.bus.wake(ps(0), ps(5_000)), ps(100));
            assert_eq!(core.bus.wake_asleep(ps(1_000)), ps(end));
            let slot = u32::try_from(at).expect("a short delay");
            let change = core.bus_mut().write(start(), slot, || ps(0));
            let ended = change.map(|change| change.is_some_and(Change::ends_run));
            assert_eq!(ended, Ok(ends), "the end {end}, a slot at {at}");
        }
    }
}
