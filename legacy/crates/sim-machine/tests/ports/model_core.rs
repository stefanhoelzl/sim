//! A core of the `#[model(core)]` form in a machine (core-model.md).
//!
//! The core is a composite's field that the build puts in slot 0 with its executor, wired to its processor clock
//! through its generated handle, its master port on a bus matrix; it fetches its vectors over the bus, runs a
//! Thumb program that reaches a `#[model]` part and its own window, and comes back from a snapshot. The build's
//! errors of a core description, an interconnect output to the core among them.

use sim_cortex_m::{CortexM, CortexMRegisters, CortexMSpec};
use sim_machine::{BuildError, BusMatrix, Composite, Machine, Memory, MemoryBlock};
use sim_periph::{CoreType, Freq, SimDuration};
use sim_periph_generic::FixedClock;

use super::placement::latch::Latch;
use tiny::Tiny;

/// The register list of `Tiny`: `CTRL`, a read-write word in the core's own window.
macro_rules! tiny_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CTRL @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A Thumb core with no exceptions: at its first event it reads its stack pointer and its entry from the vector
/// table at 0 over the bus, then runs.
#[sim_regs_macro::model(core, regs = tiny_regs)]
pub mod tiny {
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
    pub struct Tiny {}

    /// The core issues on one master port.
    impl MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        pub processor_clock: Polled<Clock>,
        started: State<bool>,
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
            RunMode::Running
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
            _: &mut Effects<'_>,
            regs: &mut CortexMRegisters,
            _: CoreEvent<Trap>,
            bus: &mut dyn CoreBus,
        ) -> Cycles {
            if !*self.started {
                regs.r[13] = vector(bus, 0);
                regs.r[15] = vector(bus, 4);
                *self.started = true;
            }
            Cycles::new(0)
        }

        fn helper(
            &mut self,
            _: &mut Effects<'_>,
            _: &mut CortexMRegisters,
            _: HelperCall<'_, Helper>,
            _: &mut dyn CoreBus,
        ) -> Result<u64, TrapId> {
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

        /// Its window is its private part, on no port.
        fn port_of(addr: u32) -> Option<()> {
            let (base, size) = Self::WINDOW;
            (!(base..base + size).contains(&addr)).then_some(())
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

const LATCH: u32 = 0x4000_0000;
const SRAM: u32 = 0x2000_0000;
const OWN: u32 = 0xE000_0000;

/// The vector table (stack pointer, entry 0x100) and at 0x100 a program that stores 5 to the core's own `CTRL` and
/// to the latch, then copies both back to the start of the SRAM.
fn image() -> Vec<u8> {
    let mut image = vec![0; 0x124];
    image[0..4].copy_from_slice(&(SRAM + 0x1000).to_le_bytes());
    image[4..8].copy_from_slice(&0x100_u32.to_le_bytes());
    let code: [u16; 12] = [
        0x4905, // ldr r1, [pc, #20]: OWN
        0x4A06, // ldr r2, [pc, #24]: LATCH
        0x4C06, // ldr r4, [pc, #24]: SRAM
        0x2005, // movs r0, #5
        0x6008, // str r0, [r1]
        0x6010, // str r0, [r2]
        0x680B, // ldr r3, [r1]
        0x6023, // str r3, [r4]
        0x6813, // ldr r3, [r2]
        0x6063, // str r3, [r4, #4]
        0xE7FE, // b .
        0xBF00, // nop
    ];
    for (i, half) in code.iter().enumerate() {
        image[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&half.to_le_bytes());
    }
    for (i, word) in [OWN, LATCH, SRAM].iter().enumerate() {
        image[0x118 + 4 * i..0x11C + 4 * i].copy_from_slice(&word.to_le_bytes());
    }
    image
}

/// A board whose core field is not the first: the build puts it in slot 0 all the same.
#[derive(Composite)]
struct Board {
    latch: Latch,
    cpu: Tiny,
    hclk: FixedClock,
    sys: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
}

/// The parts of a board, wired: the core's port is on `sys`, and the latch at an output of it.
fn parts() -> (Tiny, FixedClock, BusMatrix, Latch) {
    let cpu = Tiny::default();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(10_000_000).expect("a rate"))
        .build();
    hclk.clock().to(cpu.processor_clock());
    let sys = BusMatrix::new();
    sys.input(cpu.port(()));
    let latch = Latch::default();
    sys.output(LATCH..LATCH + 0xC).to(&latch);
    (cpu, hclk, sys, latch)
}

/// The board with its memories at outputs of `sys`.
fn board() -> Board {
    let (cpu, hclk, sys, latch) = parts();
    let flash = MemoryBlock::new(Memory::flash(0x1000));
    let sram = MemoryBlock::new(Memory::ram(0x2000));
    sys.output(0..0x1000).to(&flash);
    sys.output(SRAM..SRAM + 0x2000).to(&sram);
    Board {
        latch,
        cpu,
        hclk,
        sys,
        flash,
        sram,
    }
}

/// The word at `addr`.
fn word(m: &Machine, addr: u32) -> u32 {
    let mut b = [0; 4];
    assert!(m.read_memory(addr, &mut b), "memory");
    u32::from_le_bytes(b)
}

/// The machine of [`board`], its image loaded, run for 100 µs.
fn ran() -> Machine {
    let mut m = Machine::build(&board()).expect("the board builds");
    assert!(m.write_memory(0, &image()), "the image");
    m.run_for(SimDuration::from_ns(100_000).expect("100 us"))
        .expect("the run");
    m
}

#[test]
fn a_model_core_runs_in_slot_0_and_masters_the_bus() {
    let m = ran();
    let first = m.parts().next().expect("a part");
    assert_eq!(first.name, "cpu", "slot 0");
    let windows: Vec<_> = first.windows().map(|w| (w.base, w.size)).collect();
    assert_eq!(
        windows,
        [(OWN, 0x10)],
        "its window where `Cpu::WINDOW` says"
    );
    assert_eq!(
        (word(&m, SRAM), word(&m, SRAM + 4)),
        (5, 5),
        "its own window and the latch, through its program"
    );
    let core = m.core::<Tiny>().expect("a `Tiny` core");
    assert_eq!(
        core.registers().r[13],
        SRAM + 0x1000,
        "the vector it fetched"
    );
    assert!(m.core::<CortexM>().is_none(), "no Cortex-M core");
}

#[test]
fn a_model_core_comes_back_from_a_snapshot() {
    let registers =
        |m: &Machine| -> CortexMRegisters { *m.core::<Tiny>().expect("the core").registers() };
    let mut m = Machine::build(&board()).expect("the board builds");
    assert!(m.write_memory(0, &image()), "the image");
    let snapshot = m.snapshot().expect("a snapshot");
    let at_start = registers(&m);
    let run = SimDuration::from_ns(100_000).expect("100 us");
    m.run_for(run).expect("the run");
    let after_run = registers(&m);
    assert_eq!(
        (at_start.r[0], after_run.r[0]),
        (0, 5),
        "the program changed the core's registers"
    );
    m.restore(&snapshot).expect("the snapshot reads back");
    assert_eq!(registers(&m), at_start, "the registers of the snapshot");
    m.run_for(run).expect("the run");
    assert_eq!(registers(&m), after_run, "the same run again");
    let json = serde_json::to_string(m.core::<Tiny>().expect("the core")).expect("serde");
    assert!(
        json.starts_with(r#"{"core":["#),
        "the instance's bytes: {json}"
    );
}

/// The error of building `desc`.
fn error<C: sim_machine::Component>(desc: &C) -> BuildError {
    Machine::build(desc).expect_err("a build error")
}

/// A board whose core's port is on its bus matrix but that is no field of it.
#[derive(Composite)]
struct Headless {
    sys: BusMatrix,
}

#[test]
fn a_core_outside_the_description_is_unreachable() {
    let cpu = Tiny::default();
    let sys = BusMatrix::new();
    sys.input(cpu.port(()));
    let BuildError::Unreachable { from, part } = error(&Headless { sys }) else {
        panic!("unreachable");
    };
    assert_eq!(from, "sys");
    assert!(part.ends_with("tiny::Tiny"), "{part}");
}

/// A board with a Cortex-M core beside the test core.
#[derive(Composite)]
struct TwoCores {
    m33: CortexM,
    cpu: Tiny,
    hclk: FixedClock,
    sys: BusMatrix,
    latch: Latch,
}

#[test]
fn a_machine_has_one_core() {
    let m33 = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let (cpu, hclk, sys, latch) = parts();
    let two = TwoCores {
        m33,
        cpu,
        hclk,
        sys,
        latch,
    };
    assert!(matches!(error(&two), BuildError::DuplicateCore));
}

#[test]
fn a_core_type_names_the_model_of_its_description() {
    fn named<C: CoreType>() -> &'static str {
        std::any::type_name::<C::Model>()
    }
    assert!(named::<Tiny>().ends_with("tiny::__model::Model"));
    assert!(named::<CortexM>().ends_with("cortex_m::__model::Model"));
}

/// A master with one port, for the outputs that lead to a core.
#[sim_regs_macro::model]
pub mod dev {
    use sim_periph::middleware::MasterPorts;

    /// The master.
    pub struct Dev {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = ();
    }
}

/// A board of the core `$core` and a master, both on a bus matrix with an output to the core.
macro_rules! output_to_core {
    ($name:ident, $core:ty) => {
        #[derive(Composite)]
        struct $name {
            cpu: $core,
            hclk: FixedClock,
            dev: dev::Dev,
            matrix: BusMatrix,
        }

        impl $name {
            /// The board, the matrix's output over `0x5000_0000` leading to the core.
            fn new() -> Self {
                let cpu = <$core>::default();
                let hclk = FixedClock::builder()
                    .freq(Freq::hz(10_000_000).expect("a rate"))
                    .build();
                hclk.clock().to(cpu.processor_clock());
                let (dev, matrix) = (dev::Dev::default(), BusMatrix::new());
                matrix.input(cpu.port(()));
                matrix.input(dev.port(()));
                matrix.output(0x5000_0000..0x5000_0010).to(&cpu);
                Self {
                    cpu,
                    hclk,
                    dev,
                    matrix,
                }
            }
        }
    };
}

output_to_core!(OutputToTiny, Tiny);
output_to_core!(OutputToWarner, super::core_effects::warner::Warner);

/// An interconnect output to a core with registers places the core, which a core's description refuses; to a core
/// without registers it leads to a part that answers no access.
#[test]
fn an_output_to_a_core_is_a_build_error() {
    let placed = error(&OutputToTiny::new());
    assert!(
        matches!(&placed, BuildError::Placement(name) if name == "cpu"),
        "{placed:?}"
    );
    let unmapped = error(&OutputToWarner::new());
    assert!(
        matches!(&unmapped, BuildError::Unmapped(name) if name == "cpu"),
        "{unmapped:?}"
    );
}
