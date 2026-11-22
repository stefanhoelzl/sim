//! A `#[model(core)]` core's effects in a machine (core-machine.md "The core boundary").
//!
//! A warning the core reports from `on_event` or from a helper call reaches `Machine::take_warnings` in order with the
//! models' warnings, and a change of a noted line into the core gives the core its `on_event` at its position.

use sim_machine::{BusMatrix, Composite, Machine, Memory, MemoryBlock};
use sim_periph::{Freq, SimDuration, Warning};
use sim_periph_generic::FixedClock;

use pulser::Pulser;
use warner::Warner;

/// The register list of `Pulser`: `CR`, a read-write word.
macro_rules! pulser_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A model that warns at a write of `CR` and whose `line` rises at 5 us.
#[sim_regs_macro::model(regs = pulser_regs)]
pub mod pulser {
    use sim_periph::model::Effects;
    use sim_periph::{FieldWrite, Instant, Step, Timeline};

    /// The pulser's description.
    pub struct Pulser {}

    struct Model {}

    impl Model {
        #[write(CR.V)]
        fn written(&mut self, fx: &mut Effects, req: FieldWrite<PulserCr, u32>) {
            *self.cr.v = req.written();
            fx.warn(crate::core_effects::WRITTEN);
        }

        /// Low, then high from 5 us on.
        #[must_use]
        pub fn line(&self) -> impl Timeline<Value = bool> {
            Step::now(false).then_at(Instant::from_ps(crate::core_effects::RISE_PS), true)
        }
    }
}

/// A Thumb core with no exceptions that warns: at its first event (it reads its stack pointer and its entry from the
/// vector table at 0 over the bus, then runs), at every helper call, and for every change of its noted line `irq`
/// its `on_event` takes. A wait instruction puts it to sleep until a change of `irq`.
#[sim_regs_macro::model(core)]
pub mod warner {
    use sim_cortex_m::{CortexM, CortexMRegisters};
    use sim_ir::{TrapId, WaitKind};
    use sim_isa_thumb::{Config, Helper, ItState, Thumb, Trap, costs};
    use sim_periph::middleware::MasterPorts;
    use sim_periph::model::Effects;
    use sim_periph::{Clock, Cpu, Halted, HelperCall, Polled, State};
    use sim_types::{
        AccessKind, ActiveSet, Addr, Attrs, CoreAccess, CoreBus, CoreEvent, CoreModel, Cycles,
        LayoutOf, RunMode, Size, WaitFor,
    };

    /// The core's description.
    pub struct Warner {}

    /// The core issues on one master port.
    impl MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        pub processor_clock: Polled<Clock>,
        #[noted]
        pub irq: Polled<bool>,
        started: State<bool>,
        asleep: State<bool>,
    }

    impl Model {
        /// A change of `irq`: the core's `on_event` takes it through its reaction.
        #[on_noted(irq)]
        fn line(&mut self, fx: &mut Effects) {
            *self.asleep = false;
            fx.warn(crate::core_effects::NOTED);
        }
    }

    /// The word at `addr`, a vector fetch over `bus` (0 if it faults).
    fn vector(bus: &mut dyn CoreBus, addr: u32) -> u32 {
        let access = CoreAccess {
            addr: Addr::new(addr),
            size: Size::Word,
            attrs: Attrs {
                kind: AccessKind::VectorFetch,
                ..Attrs::PRIVILEGED
            },
        };
        bus.read(access).unwrap_or(0)
    }

    impl CoreModel for Model {
        type Registers = CortexMRegisters;
        type Trap = Trap;
        const LAYOUT: &'static LayoutOf<CortexMRegisters> = CortexM::LAYOUT;

        fn run_mode(&self) -> RunMode {
            if *self.asleep {
                RunMode::Sleeping(WaitFor::Interrupt)
            } else {
                RunMode::Running
            }
        }
    }

    /// The instruction set of the core.
    static THUMB: Thumb = Thumb::new(&costs::CORTEX_M33);

    impl Cpu for Model {
        type Isa = Thumb;
        const WINDOW: (u32, u32) = (0xE000_0000, 0x10);

        fn instruction_set(&self) -> &Thumb {
            &THUMB
        }

        fn translation_config(&self, _: &CortexMRegisters) -> Config {
            Config::RESET
        }

        fn entry_state(&self, _: &CortexMRegisters) -> ItState {
            ItState::NONE
        }

        fn on_event(
            &mut self,
            fx: &mut Effects<'_>,
            regs: &mut CortexMRegisters,
            ev: CoreEvent<Trap>,
            bus: &mut dyn CoreBus,
        ) -> Cycles {
            *self.asleep |= matches!(ev, CoreEvent::Wait(_));
            if !*self.started {
                regs.r[13] = vector(bus, 0);
                regs.r[15] = vector(bus, 4);
                *self.started = true;
                fx.warn(crate::core_effects::STARTED);
            }
            while self.irq.pop().is_some() {
                self.line(fx);
            }
            Cycles::new(0)
        }

        fn helper(
            &mut self,
            fx: &mut Effects<'_>,
            _: &mut CortexMRegisters,
            _: HelperCall<'_, Helper>,
            _: &mut dyn CoreBus,
        ) -> Result<u64, TrapId> {
            fx.warn(crate::core_effects::HELPER);
            Ok(0)
        }

        fn debug_transfer(&mut self, _: Halted<'_, CortexMRegisters>) {}

        fn breakpoints(&self) -> impl Iterator<Item = u32> {
            core::iter::empty()
        }

        fn debug_restarts(&self) -> u32 {
            0
        }

        fn active_set(&self) -> ActiveSet {
            ActiveSet::default()
        }

        fn run_ended(&mut self, _: &mut Effects<'_>, _: u64, _: sim_periph::RunEnd) {}

        fn pc(registers: &CortexMRegisters) -> u32 {
            registers.r[15]
        }

        fn set_pc(registers: &mut CortexMRegisters, pc: u32) {
            registers.r[15] = pc;
        }

        fn privileged(&self, _: &CortexMRegisters) -> bool {
            true
        }

        fn port_of(_: u32) -> Option<()> {
            Some(())
        }

        fn is_exit_target(_: u32) -> bool {
            false
        }

        fn trap_resume(_: Trap, pc: u32) -> u32 {
            pc
        }

        fn wait_exit(_: WaitKind, pc: u32) -> (WaitFor, u32) {
            (WaitFor::Interrupt, pc.wrapping_add(2))
        }
    }
}

/// The core's first event.
const STARTED: Warning = Warning::Model {
    model: "Warner",
    name: "Started",
};
/// A helper call of the core.
const HELPER: Warning = Warning::Model {
    model: "Warner",
    name: "Helper",
};
/// A change of the core's noted line, taken by its `on_event`.
const NOTED: Warning = Warning::Model {
    model: "Warner",
    name: "Noted",
};
/// A write of the pulser's `CR`.
const WRITTEN: Warning = Warning::Model {
    model: "Pulser",
    name: "Written",
};

/// When the pulser's line rises: 5 us.
const RISE_PS: u64 = 5_000_000;
const PULSER: u32 = 0x4000_0000;
const SRAM: u32 = 0x2000_0000;

/// The vector table (stack pointer, entry 0x100) and at 0x100 a program that stores 5 to the pulser's `CR`, sends
/// an event (`SEV`, a helper call), waits for an interrupt (`WFI`), and loops.
fn image() -> Vec<u8> {
    let mut image = vec![0; 0x110];
    image[0..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
    image[4..8].copy_from_slice(&0x100_u32.to_le_bytes());
    let code: [u16; 6] = [
        0x4902, // ldr r1, [pc, #8]: PULSER
        0x2005, // movs r0, #5
        0x6008, // str r0, [r1]
        0xBF40, // sev
        0xBF30, // wfi
        0xE7FE, // b .
    ];
    for (i, half) in code.iter().enumerate() {
        image[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&half.to_le_bytes());
    }
    image[0x10C..0x110].copy_from_slice(&PULSER.to_le_bytes());
    image
}

/// A board with the warning core, its clock, and the pulser, whose line reaches the core's noted `irq`.
#[derive(Composite)]
struct Board {
    cpu: Warner,
    hclk: FixedClock,
    pulser: Pulser,
    sys: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
}

/// The board, wired: the core's port is on `sys`, and it runs at 10 MHz.
fn board() -> Board {
    let cpu = Warner::default();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(10_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let sys = BusMatrix::new();
    sys.input(cpu.port(()));
    let pulser = Pulser::default();
    sys.output(PULSER..PULSER + 4).to(&pulser);
    pulser.line().to(cpu.irq());
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let sram = MemoryBlock::new(Memory::ram(0x2000));
    sys.output(0..0x1000).to(&flash);
    sys.output(SRAM..SRAM + 0x2000).to(&sram);
    Board {
        cpu,
        hclk,
        pulser,
        sys,
        flash,
        sram,
    }
}

/// The warnings of a run of the board for 10 us: each with its time in ps, its slot, and the pulser's slot.
fn warnings() -> (Vec<(u64, u32, Warning)>, u32) {
    let mut m = Machine::build(&board()).expect("the board builds");
    assert!(m.write_memory(0, &image()), "the image");
    m.run_for(SimDuration::from_ns(10_000).expect("10 us"))
        .expect("the run");
    let pulser = m.find::<Pulser>("pulser").expect("the pulser").slot();
    let taken = m.take_warnings();
    assert_eq!(taken.dropped, 0);
    let kept = taken.kept.into_iter();
    let warned = kept.map(|w| (w.time.as_ps(), w.slot.index(), w.warning));
    (warned.collect(), pulser.index())
}

/// The core's processor clock cycle: 100 ns at 10 MHz.
const CYCLE_PS: u64 = 100_000;

/// The order of the machine's warnings: by instant, and in one instant by slot, the core (slot 0) first. The store to
/// the pulser and `SEV` are slow paths of one run, at the instant of the run's slow paths.
#[test]
fn a_cores_warnings_reach_the_machine_in_order_with_the_models() {
    let (warned, pulser) = warnings();
    let run = 5 * CYCLE_PS;
    assert_eq!(
        warned[..3],
        [(0, 0, STARTED), (run, 0, HELPER), (run, pulser, WRITTEN)],
        "the first event, then the program's SEV and its store in one instant"
    );
}

/// core-machine.md "The run loop": the line's change at 5 us is noted in the core, which sleeps since its `WFI`; the
/// note touches nothing but asks for the core's `on_event`, which joins the instant of the change at the core's
/// position and wakes it. Without that call the core would sleep to the end of the run and take no change.
#[test]
fn a_noted_line_into_the_core_gives_it_its_on_event_at_its_position() {
    let (warned, _) = warnings();
    assert_eq!(
        warned[3..],
        [(RISE_PS, 0, NOTED)],
        "one change, taken at 5 us"
    );
}
