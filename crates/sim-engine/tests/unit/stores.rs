//! The stores of wake-ups between runs (specs/architecture/memory.md, "Code tracking"): the hull of each round of the
//! models and of each step of a master is tested against the translated code on its own, so stores on both sides of the
//! code discard nothing, and one into it discards it. A chip whose master writes the words that a test gives, all at
//! one instant, and whose model stores past the code at the same.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Master, MemoryView, Model, Shape, Step, Target,
    Transfer, View, Width,
};
use sim::time::{CoreClock, CycleAt, CycleCount, Instant};
use sim::{Budget, CoreState};
use sim_arch_armv8m::{Armv8m, Exception, ExecutionState};
use sim_engine::__private::stats;
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::Ram;

use crate::{BKPT, arch, bkpt, clock};

/// The code, `MOVS r0, #1` (T1, §C2.4.119) and `BKPT`, in the RAM at 0; the model's window below the RAM's end and the
/// master's.
const CODE: u32 = 0x100;
const MOVS_R0_1: u16 = 0x2001;
const MODEL: u32 = 0x1000;
const MASTER: u32 = 0x1100;

/// The instant of every wake-up.
const AT: u32 = 1_000;

/// The addresses that the master writes yet, the last first: `MOVS r0, #7`, `BKPT`, a word.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    ram: Ram<0x400>,
    left: Vec<u32>,
}

const WRITTEN: u32 = 0xBE00_2007;

/// A word whose write arms its slot at the instant it holds, in ps, and a word of bytes.
struct Arm;

impl MemoryView for Arm {
    const SIZE: u32 = 8;
    const BACKED: u32 = 8;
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
        _: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(Instant::from_ps(value.into())));
        Ok(())
    }
}

/// The target of [`Arm`] at `base`.
const fn arm(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Arm>(),
        read: |_, view, access| sim::memory::read(&mut Arm, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Arm, view, access, value),
    }
}

/// The write of the next address.
fn next(toy: &mut Toy) -> Option<Step> {
    let addr = toy.left.pop()?;
    Some(Step::Write(word(addr), WRITTEN))
}

impl Chip for Toy {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: 0,
            shape: Shape::of::<Ram<0x400>>(),
            read: |toy, view, access| sim::memory::read(&mut toy.ram, view, access),
            write: |toy, view, access, value| sim::memory::write(&mut toy.ram, view, access, value),
        },
        arm(MODEL),
        arm(MASTER),
    ];
    const MODELS: &'static [Model<Self>] = &[Model {
        target: MODEL,
        wake: |_, view, _| view.store(4, Width::W32, 1).expect("its word"),
    }];
    const MASTERS: &'static [Master<Self>] = &[Master {
        target: MASTER,
        wake: |toy, _, _| next(toy),
        answer: |toy, _, _, _| next(toy),
    }];
}

fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

/// The code's r0 before and after the wake-ups in which the model stores and the master writes `addresses`, and the
/// flushes that the second run made.
fn run(addresses: &[u32]) -> ([u32; 2], u64) {
    let mut bus = Bus::<Toy>::new(Toy {
        ram: Ram,
        left: addresses.iter().rev().copied().collect(),
    });
    let program = [MOVS_R0_1, BKPT].map(u16::to_le_bytes).concat();
    bus.view_mut(CODE).expect("the RAM")[CODE as usize..][..4].copy_from_slice(&program);
    for base in [MODEL, MASTER] {
        bus.write(word(base), AT, || Instant::from_ps(0))
            .expect("the slot");
    }
    let mut bus = TrackedBus::new(bus);
    let mut core = Core::new(arch(48));
    let mut translator = Translator::<Armv8m, Toy>::new().expect("the translator builds");
    let mut go = |bus: &mut TrackedBus<Toy>| {
        let state = core.arch_mut().state_mut();
        (state.t, state.halting_debug, state.pc) = (1, 1, CODE);
        (state.exception, state.execution_state) =
            (Exception::None.into(), ExecutionState::Running.into());
        let budget = Budget {
            clock: CoreClock::new(clock()),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(1_000),
        };
        let end: CoreState<_> = translator.run(&mut core, bus, budget).core;
        assert_eq!(end, bkpt(CODE + 2));
        (core.arch().state().r[0], stats(&translator).flushes)
    };
    let (before, made) = go(&mut bus);
    let (at, end) = (Instant::from_ps(AT.into()), Instant::from_ps(2_000));
    assert_eq!(bus.wake(at, end), end);
    assert_eq!(bus.bus().state().left, []);
    let (after, flushed) = go(&mut bus);
    ([before, after], flushed - made)
}

/// Words below and above the code, the nearest and the RAM's ends, with the model's past the RAM: no flush. One hull over
/// a wake-up, or over an instant, would hold the code.
#[test]
fn stores_on_both_sides_of_the_code_flush_nothing() {
    for addresses in [
        &[0, 0x3FC][..],
        &[CODE - 4, CODE + 4],
        &[CODE + 4, CODE - 4],
        &[],
    ] {
        assert_eq!(run(addresses), ([1, 1], 0), "{addresses:x?}");
    }
}

/// A word into the code, alone and among others: one flush, and the new code runs.
#[test]
fn a_store_into_the_code_flushes_it_once() {
    for addresses in [
        &[CODE][..],
        &[0, CODE, 0x3FC],
        &[CODE, 0x3FC],
        &[0, CODE],
        &[CODE, CODE],
    ] {
        assert_eq!(run(addresses), ([1, 7], 1), "{addresses:x?}");
    }
}
