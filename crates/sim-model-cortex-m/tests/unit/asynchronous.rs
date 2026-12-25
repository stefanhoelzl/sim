//! The author's tests of an exception that pends where a refused access ended the run
//! (specs/architecture/interrupts.md, "Taking an asynchronous exception"): after a load that faults, before
//! its fault's entry, and inside an entry whose frame's store faults. Only an access whose target ends the run and
//! refuses it leaves a run there, so a toy chip holds such a target; the tests drive the core and the translator
//! themselves, for the state's seam between two runs. Each scenario runs whole and cut at every cycle, and ends alike.
//! Every expected value is worked out by hand from the pseudocode of DDI0553 rB.z, cited at its test, never taken from
//! a run of the code.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Model, Shape, Target, View,
};
use sim::time::{CoreClock, CycleAt, CycleCount, Instant};
use sim::{Budget, CoreState};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits, Stop};
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::costs;

use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, STACK, SV_CALL, clock, handler};

/// The refusing target, in Device memory [DDI0553 rB.z §B7.1.2 p.211, the default memory map].
const REFUSING: u32 = 0x4000_0000;
/// The process stack at the refusing target's end: its frame lies inside the target.
const PROCESS_STACK: u32 = REFUSING + 0x100;

/// `BusFault` and `PendSV` [§B3.9 p.80].
const BUS_FAULT: u32 = 5;
const PEND_SV: u32 = 14;
/// SHCSR's BUSFAULTENA [§D1.2.233 p.1836].
const BUSFAULTENA: u32 = 1 << 17;
/// BFSR's PRECISERR, STKERR, and BFARVALID, CFSR bits 9, 12, and 15 [§D1.2.7 p.1467-1469].
const PRECISERR: u32 = 1 << 9;
const STKERR: u32 = 1 << 12;
const BFARVALID: u32 = 1 << 15;
/// The xPSR's T bit [§D1.2.221 p.1817-1818].
const T: u32 = 1 << 24;
/// MOVS r0, #1 (T1 [§C2.4.119 p.741]), LDR r1, \[r3\] (T1 [§C2.4.78 p.666]), SVC #0, and BX LR.
const MOVS_R0_1: u16 = 0x2001;
const LDR_R1_R3: u16 = 0x6819;
const SVC: u16 = 0xDF00;
const BX_LR: u16 = 0x4770;

/// The refusing target's window: 256 bytes, one callback range both ways, no bytes.
struct RefusingShape;

impl MemoryView for RefusingShape {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x100,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        refuse(view, access)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        _: u32,
    ) -> Result<(), BusFault> {
        refuse(view, access)
    }
}

/// Moves the model's slot to 1 ps after `access`, which ends the run, and refuses the access.
fn refuse<V>(view: &mut View<'_>, access: Access) -> Result<V, BusFault> {
    view.wake_at(Some(Instant::from_ps(access.instant().as_ps() + 1)));
    Err(BusFault::new())
}

/// The toy chip: the flash, the RAM, and the refusing target.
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
            base: REFUSING,
            shape: Shape::of::<RefusingShape>(),
            read: |_, view, access| sim::memory::read(&mut RefusingShape, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut RefusingShape, view, access, value)
            },
        },
    ];
    const MODELS: &'static [Model<Self>] = &[Model {
        target: Some(REFUSING),
        wake: |_, _, _| {},
    }];
}

/// A core of the toy chip, its translator, and the cycles it ran.
struct Machine {
    core: Core<Armv8m>,
    bus: TrackedBus<Toy>,
    translator: Translator<Armv8m, Toy>,
    cycles: u64,
}

impl Machine {
    /// After reset: `flash`'s vector table and code, the main stack at `STACK`, the state then as `setup` leaves it.
    fn new(flash: &Flash, setup: impl Fn(&mut Armv8mState)) -> Self {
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
        setup(arch.state_mut());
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

    /// Runs the core for `cycles` at 160 MHz from the cycles it ran.
    fn run(&mut self, cycles: u64) -> CoreState<Stop> {
        let budget = Budget {
            clock: CoreClock::new(clock().value().renumbered(CycleAt::new(self.cycles))),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(cycles),
        };
        let progress = self.translator.run(&mut self.core, &mut self.bus, budget);
        self.cycles += progress.cycles.get();
        progress.core
    }

    /// The return address and RETPSR of the frame at `at` in the RAM [DDI0553 rB.z §E2.1.335 p.2061 lines 32-41].
    fn returns_to(&self, at: u32) -> [u32; 2] {
        let ram = self.bus.bus().view(RAM).expect("the RAM has a view");
        let word = |addr: u32| {
            let at = (addr - RAM) as usize;
            u32::from_le_bytes([ram[at], ram[at + 1], ram[at + 2], ram[at + 3]])
        };
        [word(at + 0x18), word(at + 0x1C)]
    }

    /// The exception state: IPSR, the active bits, the pending bits, CFSR, and HFSR.
    fn taken(&self) -> (u32, u32, u32, u32, u32) {
        let s = self.state();
        (s.ipsr, s.active, s.pending, s.cfsr, s.hfsr)
    }
}

/// The machine of `build`, by runs of `step` cycles at most: to the end of the run at which `at` holds of the state,
/// the refused access's, where `PendSV` pends, and on until it halts.
fn stepped(step: u64, build: &impl Fn() -> Machine, at: fn(&Armv8mState) -> bool) -> Machine {
    const END: u64 = 1_000;
    let mut m = build();
    while !at(m.state()) {
        assert_eq!(m.run(step), CoreState::Running, "before the seam");
        assert!(m.cycles < END, "the refused access ends a run");
    }
    m.core.arch_mut().state_mut().pending |= 1 << PEND_SV;
    let mut end = CoreState::Running;
    while end == CoreState::Running {
        assert!(m.cycles < END, "a halt");
        end = m.run(step);
    }
    let pc = m.state().pc;
    let halt = CoreState::Stopped {
        stop: Stop::Halted,
        pc,
    };
    assert_eq!(end, halt);
    m
}

/// The machine of `build` once it halts, `PendSV` pended where the refused access ended the run: a run cut at every
/// cycle besides ends the same, the whole state, the cycles, and the memory.
fn halted(build: impl Fn() -> Machine, at: fn(&Armv8mState) -> bool) -> Machine {
    let whole = stepped(500, &build, at);
    let cut = stepped(1, &build, at);
    assert_eq!((cut.state(), cut.cycles), (whole.state(), whole.cycles));
    assert!(
        cut.bus.bus() == whole.bus.bus(),
        "the memory of the cut run"
    );
    whole
}

/// SHPR1 to SHPR3 of `BusFault` at 0x40, `SVCall` at 0x60, and `PendSV` at 0x20: bytes 1, 7, and 10 [§D1.2.234 p.1844,
/// §D1.2.235 p.1846, §D1.2.236 p.1847].
const PRIORITIES: [u32; 3] = [0x40 << 8, 0x60 << 24, 0x20 << 16];

/// MOVS; LDR r1, \[r3\] of the refusing target; BKPT.
fn a_load_that_faults() -> Machine {
    let flash = Flash::table().code(ENTRY, &[MOVS_R0_1, LDR_R1_R3, BKPT]);
    Machine::new(&flash, |s| {
        (s.r[3], s.shcsr, s.shpr) = (REFUSING, BUSFAULTENA, PRIORITIES);
    })
}

/// A load faults, PRECISERR with BFAR [§E2.1.294 p.2041], and ends the run before `BusFault`'s entry. `PendSV`, of
/// higher priority, pends there: `BusFault` pends (`HandleException` [§E2.1.195 p.2011]) and `PendSV` is entered
/// [§E2.1.196 p.2012 lines 69-92, §B3.13 p.95], with the fault's return address, the load's own [§B3.18 p.105].
#[test]
fn an_exception_pended_after_a_faulting_load_is_entered_before_its_bus_fault() {
    let m = halted(a_load_that_faults, |s| s.exception != 0);
    assert_eq!(m.state().pc, handler(PEND_SV));
    let cfsr = PRECISERR | BFARVALID;
    assert_eq!(m.taken(), (PEND_SV, 1 << PEND_SV, 1 << BUS_FAULT, cfsr, 0));
    assert_eq!(m.returns_to(STACK - 0x20), [ENTRY + 2, T]);
    assert_eq!((m.state().bfar, m.state().sp), (REFUSING, STACK - 0x20));
}

/// MOVS; SVC on the process stack, in the refusing target, the main stack in the RAM; `PendSV`'s handler `pend_sv`.
fn an_entry_that_faults(pend_sv: u16) -> Machine {
    let flash = Flash::table()
        .code(ENTRY, &[MOVS_R0_1, SVC, BKPT])
        .code(handler(PEND_SV), &[pend_sv]);
    Machine::new(&flash, |s| {
        (s.control, s.sp, s.other_sp) = (0b10, PROCESS_STACK, STACK);
        (s.shcsr, s.shpr) = (BUSFAULTENA, PRIORITIES);
    })
}

/// The first store of `SVCall`'s frame faults, STKERR, and ends the run inside the entry. `PendSV`, of higher priority
/// than both, pends there. `DerivedLateArrival` compares the derived `BusFault` with `SVCall` alone and enters
/// `BusFault` [§E2.1.103 p.1962 lines 32-64]; then `PendSV` preempts it [§B3.13 p.93] before its handler's first
/// instruction: `PendSV`'s frame, on the main stack, has the handler's address and `BusFault`'s xPSR. `SVCall` waits.
/// The stack where SVC's frame faulted keeps the frame's address.
#[test]
fn an_exception_pended_inside_an_entry_that_faulted_is_taken_before_the_handler_s_first_instruction()
 {
    let m = halted(|| an_entry_that_faults(BKPT), |s| s.derived != 0);
    assert_eq!(m.state().pc, handler(PEND_SV));
    let both = 1 << PEND_SV | 1 << BUS_FAULT;
    assert_eq!(m.taken(), (PEND_SV, both, 1 << SV_CALL, STKERR, 0));
    assert_eq!(
        m.returns_to(STACK - 0x20),
        [handler(BUS_FAULT), T | BUS_FAULT]
    );
    let s = m.state();
    // EXC_RETURN to Handler mode [§E2.1.335 p.2062 lines 98-102].
    assert_eq!((s.sp, s.lr), (STACK - 0x20, 0xFFFF_FFB0));
    assert_eq!(s.other_sp, PROCESS_STACK - 0x20);
}

/// `PendSV`'s return then goes to `BusFault`'s handler, which halts at its first instruction, `EXC_RETURN` of the entry
/// from Thread mode on the process stack in LR [§E2.1.103 p.1962, §E2.1.122 p.1973 lines 29-36].
#[test]
fn the_derived_exception_s_handler_runs_after_the_exception_before_it() {
    let m = halted(|| an_entry_that_faults(BX_LR), |s| s.derived != 0);
    assert_eq!(m.state().pc, handler(BUS_FAULT));
    let taken = (BUS_FAULT, 1 << BUS_FAULT, 1 << SV_CALL, STKERR, 0);
    assert_eq!(m.taken(), taken);
    assert_eq!((m.state().sp, m.state().lr), (STACK, 0xFFFF_FFBC));
}
