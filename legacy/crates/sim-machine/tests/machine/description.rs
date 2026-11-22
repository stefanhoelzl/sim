//! Machine descriptions (machine-description.md "Concepts", "Describe", "Run"): composites
//! (`#[derive(Composite)]`) of parts named by their field paths, wired through their ports and placed at the outputs
//! of the bus matrix the core's ports are on; core-only and chip descriptions, the build errors of a description,
//! build options, run-time lookup by name, and the core's executor running firmware.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::{
    BuildError, BuildOptions, BusMatrix, Component, Composite, EngineConfig, Exit, Handle, Machine,
    Memory, MemoryBlock, Recorder,
};
use sim_periph::{Freq, Power, SimDuration, SlotId};
use sim_periph_generic::{FixedClock, ResetController, Supply};
use sim_types::{CoreModel, DebugAccess, DebugEvent, Probe, ProbeAction, RunMode};

use crate::firmware::{IDLE, IMAGE};
use crate::models::SEV as SEV_EVENT;
use crate::models::device::Device;
use crate::support::*;

fn hclk() -> FixedClock {
    FixedClock::builder()
        .freq(Freq::hz(100_000_000).unwrap())
        .build()
}

fn cortex_m33() -> CortexM {
    CortexM::builder().spec(CortexMSpec::CORTEX_M33).build()
}

fn reset_controller() -> ResetController {
    ResetController::builder().hold(ns(500)).build()
}

fn supply() -> Supply {
    Supply::builder().initial(Power::On).build()
}

/// A bus matrix with the three ports of `cpu` on it.
fn matrix_of(cpu: &CortexM) -> BusMatrix {
    let matrix = BusMatrix::new();
    matrix.input(cpu.port(CorePort::CAhb));
    matrix.input(cpu.port(CorePort::SAhb));
    matrix.input(cpu.port(CorePort::Eppb));
    matrix
}

/// The size of the device's window, as `support::testbed_with` maps it.
const DEV_SIZE: u32 = 0x400;

/// A chip of the test machine: the core with its clock, flash, SRAM, the device, the reset controller and the
/// supply, wired as `support::testbed_with` wires them.
#[derive(Composite)]
struct Chip {
    hclk: FixedClock,
    cpu: CortexM,
    sysbus: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
    dev: Device,
    rc: ResetController,
    vdd: Supply,
}

impl Chip {
    fn new() -> Self {
        let hclk = hclk();
        let cpu = cortex_m33();
        let sysbus = matrix_of(&cpu);
        let flash = MemoryBlock::new(Memory::flash(0x4_0000));
        let sram = MemoryBlock::new(Memory::ram(SRAM_SIZE));
        let dev = Device::default();
        let rc = reset_controller();
        let vdd = supply();

        sysbus.output(FLASH..FLASH + 0x4_0000).to(&flash);
        sysbus.output(SRAM..SRAM + SRAM_SIZE).to(&sram);
        sysbus.output(DEV..DEV + DEV_SIZE).to(&dev);

        hclk.clock().to(cpu.processor_clock());
        dev.irq().to(cpu.irq(0));
        cpu.txev().to(dev.sev());
        cpu.sysresetreq().to(rc.request());
        cpu.sysresetreq().to(dev.reset_request());
        rc.sys_rst().to(cpu.reset());
        rc.sys_rst().to(dev.reset());
        dev.power_enable().to(vdd.enable());
        vdd.power().to(cpu.power());

        Self {
            hclk,
            cpu,
            sysbus,
            flash,
            sram,
            dev,
            rc,
            vdd,
        }
    }
}

/// A board: the chip as its only part.
#[derive(Composite)]
struct Board {
    soc: Chip,
}

/// `m` after running `program` from the firmware for `d`.
fn run_program(mut m: Machine, program: u32, d: SimDuration) -> Machine {
    assert!(m.write_memory(FLASH, IMAGE));
    assert!(m.write_memory(SRAM + MODE, &program.to_le_bytes()));
    assert_eq!(m.run_for(d).unwrap(), Exit::TimeReached);
    m
}

fn error<C: Component>(desc: &C) -> BuildError {
    match Machine::build(desc) {
        Err(e) => e,
        Ok(_) => panic!("built"),
    }
}

#[test]
fn a_chip_description_builds_a_machine_whose_wires_work() {
    let desc = Board { soc: Chip::new() };
    let m = run_program(Machine::build(&desc).unwrap(), SEV, us(30));
    let dev: Handle<Device> = m.find("soc.dev").unwrap();
    assert!(
        m.model(dev).log().iter().any(|&(_, e)| e == SEV_EVENT),
        "the core's SEV reached the device through its wire"
    );
    assert_eq!(
        m.core::<CortexM>().unwrap().model().run_mode(),
        RunMode::Running,
        "rebooted after the system reset request"
    );
}

#[test]
fn parts_are_named_by_their_field_paths_in_field_order() {
    let m = Machine::build(&Board { soc: Chip::new() }).unwrap();
    let hclk: Handle<FixedClock> = m.find("soc.hclk").unwrap();
    let dev: Handle<Device> = m.find("soc.dev").unwrap();
    let vdd: Handle<Supply> = m.find("soc.vdd").unwrap();
    let cpu: Handle<CortexM> = m.find("soc.cpu").unwrap();
    let slots = [hclk.slot(), dev.slot(), vdd.slot(), cpu.slot()].map(SlotId::index);
    assert_eq!(slots, [1, 2, 4, 0], "field order; the core is slot 0");
    assert!(m.find::<Device>("soc.hclk").is_none(), "another model");
    assert!(m.find::<Device>("dev").is_none(), "names are full paths");
    assert!(
        m.find::<Device>("soc.sram").is_none(),
        "memories are no slots"
    );
}

/// A core with its clock and memory: no peripheral models.
#[derive(Composite)]
struct CoreOnly {
    hclk: FixedClock,
    vdd: Supply,
    cpu: CortexM,
    sysbus: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
}

impl CoreOnly {
    fn new() -> Self {
        let hclk = hclk();
        let vdd = supply();
        let cpu = cortex_m33();
        let sysbus = matrix_of(&cpu);
        let flash = MemoryBlock::new(Memory::flash(0x4_0000));
        let sram = MemoryBlock::new(Memory::ram(SRAM_SIZE));
        sysbus.output(FLASH..FLASH + 0x4_0000).to(&flash);
        sysbus.output(SRAM..SRAM + SRAM_SIZE).to(&sram);
        hclk.clock().to(cpu.processor_clock());
        vdd.power().to(cpu.power());
        Self {
            hclk,
            vdd,
            cpu,
            sysbus,
            flash,
            sram,
        }
    }
}

#[test]
fn a_core_only_description_runs_firmware_on_the_cores_executor() {
    let mut options = BuildOptions::new();
    options.profiler(Recorder::counting());
    let built = Machine::build_with(&CoreOnly::new(), options).unwrap();
    let mut m = run_program(built, 0, us(1));
    let blocks = m.profiler().counts()[sim_profile::Counter::Blocks];
    let core = m.core::<CortexM>().unwrap();
    assert_eq!(
        core.registers().r[15],
        IDLE,
        "the reset handler ran the idle program"
    );
    let mut boots = [0; 4];
    assert!(m.read_memory(SRAM + BOOTS, &mut boots));
    assert_eq!(u32::from_le_bytes(boots), 1);
    assert!(
        m.cpu_cycles().get() >= 100,
        "1 µs at 100 MHz (the core may be one instruction ahead)"
    );
    assert!(blocks > 0, "translated blocks ran");
    assert_eq!(
        m.unconnected(),
        [
            ("cpu", "reference_clock"),
            ("cpu", "reset"),
            ("cpu", "irq"),
            ("cpu", "rxev"),
            ("vdd", "enable")
        ]
        .map(|(m, p)| (m.to_owned(), p)),
        "the open inputs keep their reset values"
    );
}

/// `cpu` with its clock in an otherwise empty description.
#[derive(Composite)]
struct Clocked {
    hclk: FixedClock,
    cpu: CortexM,
}

impl Clocked {
    fn new() -> Self {
        let hclk = hclk();
        let cpu = cortex_m33();
        hclk.clock().to(cpu.processor_clock());
        Self { hclk, cpu }
    }
}

/// [`Clocked`] and `dev`, each wired to a `#[model]` part that no field holds: the core's `SYSRESETREQ` to a reset
/// controller, and a second core's `TXEV` to `dev`'s event input.
#[derive(Composite)]
struct Dropped {
    c: Clocked,
    dev: Device,
}

impl Dropped {
    /// The description with the wire from the core (`from_core`) or the one to `dev`.
    fn new(from_core: bool) -> Self {
        let (c, dev) = (Clocked::new(), Device::default());
        if from_core {
            let rc = ResetController::builder()
                .hold(SimDuration::from_ps(1))
                .build();
            c.cpu.sysresetreq().to(rc.request());
        } else {
            cortex_m33().txev().to(dev.sev());
        }
        Self { c, dev }
    }
}

/// A `#[model]` part wired to a part of the description but moved into no field is unreachable, from either end of
/// the wire.
#[test]
fn a_component_reachable_only_through_a_connection_is_a_build_error() {
    assert_eq!(
        error(&Dropped::new(true)),
        BuildError::Unreachable {
            from: "c.cpu".to_owned(),
            part: std::any::type_name::<ResetController>(),
        }
    );
    assert_eq!(
        error(&Dropped::new(false)),
        BuildError::Unreachable {
            from: "dev".to_owned(),
            part: std::any::type_name::<CortexM>(),
        }
    );
}

/// Only the core.
#[derive(Composite)]
struct Bare {
    cpu: CortexM,
}

/// A `#[model]` source outside the description wired to an input of a `#[model]` part inside is unreachable, seen
/// from the receiving part: a fixed clock that no field holds drives the core's processor clock.
#[test]
fn a_source_outside_the_description_wired_to_an_input_inside_is_a_build_error() {
    let cpu = cortex_m33();
    let hclk = FixedClock::builder()
        .freq(Freq::hz(100_000_000).unwrap())
        .build();
    hclk.clock().to(cpu.processor_clock());
    assert_eq!(
        error(&Bare { cpu }),
        BuildError::Unreachable {
            from: "cpu".to_owned(),
            part: std::any::type_name::<FixedClock>(),
        }
    );
}

/// `Clocked` with its S-AHB port on the bus matrix `sysbus` and its C-AHB port on `code`, and the placements `place`
/// makes at their outputs.
#[derive(Composite)]
struct Spaces {
    c: Clocked,
    sysbus: BusMatrix,
    code: BusMatrix,
    ram: MemoryBlock,
    dev: Device,
}

fn spaces(place: impl FnOnce(&Spaces)) -> Spaces {
    let c = Clocked::new();
    let (sysbus, code) = (BusMatrix::new(), BusMatrix::new());
    code.input(c.cpu.port(CorePort::CAhb));
    sysbus.input(c.cpu.port(CorePort::SAhb));
    let s = Spaces {
        c,
        sysbus,
        code,
        ram: MemoryBlock::new(Memory::ram(SRAM_SIZE)),
        dev: Device::default(),
    };
    place(&s);
    s
}

#[test]
fn components_are_placed_at_the_outputs_of_the_cores_bus() {
    let ok = spaces(|s| {
        s.sysbus.output(SRAM..SRAM + SRAM_SIZE).to(&s.ram);
        s.sysbus.output(DEV..DEV + DEV_SIZE).to(&s.dev);
        s.sysbus.output(DEV2..DEV2 + DEV_SIZE).to(&s.dev);
    });
    let m = Machine::build(&ok).unwrap();
    assert!(m.read_memory(SRAM, &mut [0; 4]), "the RAM is guest memory");
    assert!(!m.read_memory(FLASH, &mut [0; 4]));

    let e = error(&spaces(|s| {
        s.sysbus.output(SRAM..SRAM + SRAM_SIZE).to(&s.ram);
        s.code.output(FLASH..FLASH + SRAM_SIZE).to(&s.ram);
    }));
    assert_eq!(e, BuildError::MemoryAlias("ram".to_owned()));
    assert_eq!(e.to_string(), "memory ram is placed more than once");
}

/// An alias of the device at the RAM's address, on the matrix of the other port, is a window that overlaps the RAM.
#[test]
fn an_alias_is_a_further_placement_of_the_same_window() {
    let e = error(&spaces(|s| {
        s.sysbus.output(SRAM..SRAM + SRAM_SIZE).to(&s.ram);
        s.sysbus.output(DEV..DEV + DEV_SIZE).to(&s.dev);
        s.code.output(SRAM..SRAM + DEV_SIZE).to(&s.dev);
    }));
    assert_eq!(
        e,
        BuildError::Overlap {
            first: "ram".to_owned(),
            second: "dev".to_owned(),
            at: SRAM,
        }
    );
}

/// Outputs of both matrices at the same address place the device's window once: the second is the same placement,
/// no alias, so it overlaps nothing.
#[test]
fn outputs_at_one_address_are_one_placement_of_a_window() {
    let one = spaces(|s| {
        s.sysbus.output(DEV..DEV + DEV_SIZE).to(&s.dev);
        s.code.output(DEV..DEV + DEV_SIZE).to(&s.dev);
    });
    let m = Machine::build(&one).expect("one placement builds");
    let dev = m.parts().find(|p| p.name == "dev").expect("the device");
    let windows: Vec<_> = dev.windows().map(|w| (w.base, w.size)).collect();
    assert_eq!(windows, [(DEV, DEV_SIZE)], "one window, not one per output");
}

#[test]
fn a_part_alone_at_the_root_has_no_core() {
    /// A clock, the root's only part.
    #[derive(Composite)]
    struct Alone {
        hclk: FixedClock,
    }
    assert_eq!(error(&Alone { hclk: hclk() }), BuildError::MissingCore);
}

#[test]
fn a_description_is_built_once() {
    let desc = Board { soc: Chip::new() };
    assert!(Machine::build(&desc).is_ok());
    let e = error(&desc);
    assert_eq!(e, BuildError::AlreadyBuilt("soc.hclk".to_owned()));
    assert_eq!(
        e.to_string(),
        "soc.hclk is built a second time: a description is built once, each part at one path"
    );
    let failed = spaces(|s| {
        s.sysbus.output(SRAM..SRAM + SRAM_SIZE).to(&s.ram);
        s.code.output(FLASH..FLASH + SRAM_SIZE).to(&s.ram);
    });
    assert_eq!(error(&failed), BuildError::MemoryAlias("ram".to_owned()));
    assert_eq!(
        error(&failed),
        BuildError::AlreadyBuilt("c.hclk".to_owned()),
        "also after a failed build"
    );
}

/// A probe that records its place in the order in which the probes saw `Attached` (`order` counts them).
struct Attached {
    order: Arc<AtomicUsize>,
    place: Option<usize>,
}

impl Attached {
    fn new(order: &Arc<AtomicUsize>) -> Self {
        Self {
            order: Arc::clone(order),
            place: None,
        }
    }
}

impl Probe for Attached {
    fn on_event(&mut self, ev: DebugEvent<'_>, _: &mut dyn DebugAccess) -> ProbeAction {
        if ev == DebugEvent::Attached {
            self.place = Some(self.order.fetch_add(1, Ordering::SeqCst));
        }
        ProbeAction::Pass
    }
}

#[test]
fn build_options_plug_in_the_probes_in_attach_order() {
    let mut options = BuildOptions::new();
    options.jit(EngineConfig::default());
    options.warning_limit(10_000);
    let order = Arc::new(AtomicUsize::new(0));
    let probes = [
        options.probe(Attached::new(&order)),
        options.probe(Attached::new(&order)),
    ];
    let m = Machine::build_with(&Board { soc: Chip::new() }, options).unwrap();
    assert_ne!(probes[0], probes[1], "one id per probe");
    let places = probes.map(|id| m.probe::<Attached>(id).unwrap().place);
    assert_eq!(
        places,
        [Some(0), Some(1)],
        "attached in the order plugged in"
    );
}

#[test]
fn a_windows_placements_give_one_size() {
    let e = error(&spaces(|s| {
        s.sysbus.output(DEV..DEV + 0x400).to(&s.dev);
        s.sysbus.output(DEV2..DEV2 + 0x800).to(&s.dev);
    }));
    assert_eq!(e, BuildError::Placement("dev".to_owned()));
    assert_eq!(
        e.to_string(),
        "dev: the window is empty, leaves the address space or, in a harness, reaches its last byte, has \
         interconnect outputs of different sizes, is a placed core, is joined to a harness instead \
         of placed, or doesn't fit a harness's middleware range"
    );
    let e = error(&spaces(|s| {
        s.sysbus.output(SRAM..SRAM + 0x400).to(&s.ram);
    }));
    assert_eq!(
        e,
        BuildError::Placement("ram".to_owned()),
        "a memory's size"
    );
    let ok = spaces(|s| {
        s.sysbus.output(DEV..DEV + 0x400).to(&s.dev);
        s.sysbus.output(DEV2..DEV2 + 0x400).to(&s.dev);
        s.sysbus.output(SRAM..SRAM + SRAM_SIZE).to(&s.ram);
    });
    assert!(Machine::build(&ok).is_ok());
}

/// A machine is `Send` (a host may run it on any one thread).
#[test]
fn a_machine_is_send() {
    fn send<T: Send>(t: T) -> T {
        t
    }
    let m = run_program(send(Machine::build(&CoreOnly::new()).unwrap()), 0, us(1));
    assert_eq!(m.core::<CortexM>().unwrap().registers().r[15], IDLE);
}
