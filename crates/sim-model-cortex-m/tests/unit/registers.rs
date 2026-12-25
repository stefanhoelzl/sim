//! The author's tests of the two ends that an access's `Ended` exit tells apart
//! (specs/architecture/interrupts.md, "The core's own registers"): a store of one of the
//! core's own registers that makes an exception due goes on in the same run, on a chip with a model, whose access that
//! moves the model's slot still ends its run, also where the store before it asked. The tests drive the core and the
//! translator themselves, to count the runs. Every expected value is worked out by hand from DDI0553 rB.z and from the
//! cycles of `costs::m4` [100166 r0p1-04 Table 3-1], cited at its test, never taken from a run of the code.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, View,
};
use sim::time::{CoreClock, CycleAt, CycleCount, Instant};
use sim::{Budget, CoreState, Progress};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits, Stop};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::costs;

use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, STACK, clock, handler};

/// The alarm, in Device memory: a store to it arms its model 1 ps later.
const ALARM: u32 = 0x4000_0000;
/// ICSR and its PENDSVSET, and `PendSV`'s number [DDI0553 rB.z §D1.2.126 p.1675-1676, §B3.9 p.80].
const ICSR: u32 = 0xE000_ED04;
const PENDSVSET: u32 = 1 << 28;
const PEND_SV: u32 = 14;

/// STR r0, \[r1\], to ICSR, and STR r0, \[r3\], to the alarm (T1 [§C2.4.224 p.912]): Store 2. MOVS r2, #9 and MOVS r5,
/// #9 (T1): Alu 1.
const PEND: u16 = 0x6008;
const ARM: u16 = 0x6018;
const MOVS_R2_9: u16 = 0x2209;
const MOVS_R5_9: u16 = 0x2509;

/// The alarm's window: one word, a write callback, no bytes.
struct AlarmShape;

impl MemoryView for AlarmShape {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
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
        _: u32,
    ) -> Result<(), BusFault> {
        view.wake_at(Some(Instant::from_ps(access.instant().as_ps() + 1)));
        Ok(())
    }
}

/// The toy chip: the flash, the RAM, and the alarm.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
}

impl Chip for Toy {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |t, view, access| sim::memory::read(&mut t.flash, view, access),
            write: |t, view, access, value| sim::memory::write(&mut t.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |t, view, access| sim::memory::read(&mut t.ram, view, access),
            write: |t, view, access, value| sim::memory::write(&mut t.ram, view, access, value),
        },
        Target {
            base: ALARM,
            shape: Shape::of::<AlarmShape>(),
            read: |_, view, access| sim::memory::read(&mut AlarmShape, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut AlarmShape, view, access, value)
            },
        },
    ];
    const MODELS: &'static [Model<Self>] = &[Model {
        target: Some(ALARM),
        wake: |_, _, _| {},
    }];
}

/// A core of the toy chip after reset with `code` at [`ENTRY`] and `PendSV`'s handler `pend_sv`, r0 PENDSVSET, r1 ICSR,
/// and r3 the alarm; its translator; and the cycles it ran.
struct Machine {
    core: Core<Armv8m>,
    bus: TrackedBus<Toy>,
    translator: Translator<Armv8m, Toy>,
    cycles: u64,
}

impl Machine {
    fn new(code: &[u16], pend_sv: &[u16]) -> Self {
        let flash = Flash::table()
            .code(ENTRY, code)
            .code(handler(PEND_SV), pend_sv);
        let mut bus = Bus::new(Toy {
            flash: sim_model_bench::memory::Flash,
            ram: Ram,
        });
        bus.view_mut(FLASH)
            .expect("the flash has a view")
            .copy_from_slice(&flash.0);
        let config = Armv8mConfig {
            priority_bits: PriorityBits::Four,
            dsp: true,
        };
        let mut arch = Armv8m::new(config, costs::m4).expect("the configuration is valid");
        arch.reset(&bus, FLASH, true);
        let s = arch.state_mut();
        (s.r[0], s.r[1], s.r[3]) = (PENDSVSET, ICSR, ALARM);
        Self {
            core: Core::new(arch),
            bus: TrackedBus::new(bus),
            translator: Translator::new().expect("the translator builds"),
            cycles: 0,
        }
    }

    fn state(&self) -> &Armv8mState {
        self.core.arch().state()
    }

    /// The models due woken, then a run of at most `cycles` at 160 MHz from the cycles it ran, as `CortexM`'s loop
    /// does.
    fn run(&mut self, cycles: u64) -> CoreState<Stop> {
        let clock = clock().value().renumbered(CycleAt::new(self.cycles));
        let now = crate::at(self.cycles);
        self.bus.wake(now, crate::at(self.cycles + cycles));
        let budget = Budget {
            clock: CoreClock::new(clock),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(cycles),
        };
        let Progress { cycles, core } = self.translator.run(&mut self.core, &mut self.bus, budget);
        self.cycles += cycles.get();
        core
    }

    /// The stop of a halt at `pc`.
    const fn halted(pc: u32) -> CoreState<Stop> {
        CoreState::Stopped {
            stop: Stop::Halted,
            pc,
        }
    }
}

/// On a chip with a model, a store of PENDSVSET is followed by `PendSV`'s entry in the same run [§B3.13 p.93, §B3.18
/// p.105], which goes on to the handler's halt with budget left.
#[test]
fn a_store_that_pends_pendsv_goes_on_in_its_run_on_a_chip_with_a_model() {
    let mut m = Machine::new(&[PEND, MOVS_R2_9, BKPT], &[MOVS_R5_9, BKPT]);
    assert_eq!(m.run(1_000), Machine::halted(handler(PEND_SV) + 2));
    let s = m.state();
    assert_eq!((s.ipsr, s.r[2], s.r[5]), (PEND_SV, 0, 9));
    assert_eq!(s.sp, STACK - 0x20);
}

/// The alarm's store ends its run at the boundary after it, cycle 2, with budget left; the next run's store to ICSR
/// goes on, so the first end isn't seen twice.
#[test]
fn an_access_that_ends_the_run_still_ends_it_and_the_next_store_that_asks_goes_on() {
    let mut m = Machine::new(&[ARM, PEND, MOVS_R2_9, BKPT], &[BKPT]);
    assert_eq!(m.run(1_000), CoreState::Running);
    assert_eq!((m.cycles, m.state().pc), (2, ENTRY + 2));
    assert_eq!(m.run(1_000), Machine::halted(handler(PEND_SV)));
    assert_eq!(m.state().r[2], 0);
}

/// The two in the other order: the run goes on past the store to ICSR into the handler, whose store to the alarm ends
/// it, there. A run cut at every cycle ends in the same state and cycles.
#[test]
fn a_run_that_a_store_asked_in_is_ended_by_a_later_access() {
    let code = [PEND, MOVS_R2_9, BKPT];
    let pend_sv = [ARM, BKPT];
    let mut m = Machine::new(&code, &pend_sv);
    assert_eq!(m.run(1_000), CoreState::Running);
    assert_eq!(m.state().pc, handler(PEND_SV) + 2);
    assert_eq!((m.state().ipsr, m.state().r[2]), (PEND_SV, 0));
    assert_eq!(m.run(1_000), Machine::halted(handler(PEND_SV) + 2));
    let mut cut = Machine::new(&code, &pend_sv);
    let mut end = CoreState::Running;
    while end == CoreState::Running {
        assert!(cut.cycles < 1_000, "a halt");
        end = cut.run(1);
    }
    assert_eq!(end, Machine::halted(handler(PEND_SV) + 2));
    assert_eq!((cut.state(), cut.cycles), (m.state(), m.cycles));
}
