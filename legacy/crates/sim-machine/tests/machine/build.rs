//! `Machine::build` checks the description: one core, non-overlapping placed windows and memories, register lists
//! that fit their windows, aliases checked like placements, no input of two drivers, memories the
//! JIT accepts. (Handles of another builder are refused by the builder itself; no description holds a handle:
//! `builder_tests.rs`.)

use sim_cortex_m::{CortexM, CortexMSpec};
use sim_machine::__private::{Flatten, Register};
use sim_machine::{BuildError, Component, Composite, Machine, Memory};
use sim_types::{Addr, Window};

use crate::desc::{Held, TestBoard};
use crate::models::clock_gate::ClockGate;
use crate::models::device::Device;

/// A description with a clocked core.
fn with_core() -> TestBoard {
    TestBoard::clocked(1_000_000).0
}

fn error(d: TestBoard) -> BuildError {
    match d.build() {
        Err(e) => e,
        Ok(_) => panic!("built"),
    }
}

fn device(d: &mut TestBoard, name: &str, base: u32, size: u32) -> Held<Device> {
    let dev = d.mapped(name, Device::default(), base, size);
    d.bus.input(dev.port(()));
    dev
}

/// A description without parts.
struct Nothing;

impl Component for Nothing {}

impl Register for Nothing {
    fn register(&self, _: &mut Flatten) {}
}

/// A second core, in a composite of its own (a description is a field of a composite).
#[derive(Composite)]
struct SecondCore {
    cpu: CortexM,
}

#[test]
fn a_machine_has_exactly_one_core() {
    match Machine::build(&Nothing) {
        Err(e) => assert_eq!(e, BuildError::MissingCore),
        Ok(_) => panic!("built"),
    }
    let mut d = with_core();
    let hclk = d.clock("second clock", 1);
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    hclk.clock().to(cpu.processor_clock());
    d.add("second core", SecondCore { cpu });
    assert_eq!(error(d), BuildError::DuplicateCore);
    assert_eq!(
        BuildError::MissingCore.to_string(),
        "the machine has no core"
    );
}

#[test]
fn memories_and_windows_must_not_overlap() {
    let mut d = with_core();
    d.memory("sram", 0x2000_0000, 0x2000, Memory::ram);
    d.memory("sram2", 0x2000_1000, 0x1000, Memory::ram);
    assert_eq!(
        error(d),
        // Both are outputs of the board's one interconnect, which refuses them first (memory-access.md
        // "Interconnects": overlapping outputs are a build error).
        BuildError::OutputOverlap(0x2000_0000..0x2000_2000, 0x2000_1000..0x2000_2000)
    );
    let mut d = with_core();
    device(&mut d, "dev", 0xE000_E000, 0x400);
    let e = error(d);
    assert_eq!(e.to_string(), "cpu and dev overlap at 0xe000e000");
    assert_eq!(
        e,
        BuildError::Overlap {
            first: "cpu".into(),
            second: "dev".into(),
            at: 0xE000_E000,
        },
        "the core's window"
    );
}

#[test]
fn windows_must_hold_their_registers_and_cover_a_byte() {
    let mut d = with_core();
    device(&mut d, "dev", 0x4000_0000, 0x10);
    let extent = BuildError::Extent {
        name: "dev".into(),
        extent: 0x30,
        size: 0x10,
    };
    assert_eq!(error(d), extent);
    let mut d = with_core();
    device(&mut d, "dev", 0x4000_0000, 0);
    assert_eq!(error(d), BuildError::Placement("dev".into()));
}

/// A device at `0x4000_0000` with an alias at `alias`, and a clock gate at `0x4000_0800`.
fn aliased(d: &mut TestBoard, alias: u32) {
    d.mapped("gate", ClockGate::default(), 0x4000_0800, 0x400);
    let dev = device(d, "dev", 0x4000_0000, 0x400);
    (d.bus.output(alias..alias + 0x400)).to(&*dev);
}

#[test]
fn every_alias_is_checked_like_a_placement() {
    let mut d = with_core();
    aliased(&mut d, 0x4000_0800);
    assert_eq!(
        error(d),
        BuildError::OutputOverlap(0x4000_0800..0x4000_0C00, 0x4000_0800..0x4000_0C00),
        "an alias on another window"
    );
    let mut d = with_core();
    aliased(&mut d, 0x5000_0000);
    assert!(d.build().is_ok());
}

#[test]
fn an_input_takes_one_output() {
    let mut d = with_core();
    let a = device(&mut d, "a", 0x4000_0000, 0x400);
    let c = device(&mut d, "c", 0x4000_0400, 0x400);
    a.irq().to(d.cpu.irq(3));
    c.irq().to(d.cpu.irq(3));
    let drivers = BuildError::MultipleDrivers {
        part: "cpu".into(),
        port: "irq",
        index: 3,
    };
    assert_eq!(error(d), drivers);
}

#[test]
fn memories_must_suit_the_jit() {
    let mut d = with_core();
    d.memory("odd", 0x2000_0000, 0x100, Memory::ram);
    let region = BuildError::Region("odd".into(), sim_machine::MapError::Unaligned);
    assert_eq!(error(d), region);
}

#[test]
fn a_window_places_a_model_like_at_and_size() {
    let usart1 = Window {
        base: Addr::new(0x4001_3800),
        size: 0x400,
    };
    let mut d = with_core();
    device(&mut d, "below", 0x4001_3400, 0x400);
    device(&mut d, "above", 0x4001_3C00, 0x400);
    d.mapped("usart1", Device::default(), usart1.base.get(), usart1.size);
    assert!(d.build().is_ok(), "fits between its neighbors");
    let mut d = with_core();
    device(&mut d, "last word", 0x4001_3BFC, 0x400);
    d.mapped("usart1", Device::default(), usart1.base.get(), usart1.size);
    assert_eq!(
        error(d),
        BuildError::OutputOverlap(0x4001_3BFC..0x4001_3FFC, 0x4001_3800..0x4001_3C00)
    );
    let mut d = with_core();
    d.mapped("small", Device::default(), 0x4000_0000, 0x20);
    let extent = BuildError::Extent {
        name: "small".into(),
        extent: 0x30,
        size: 0x20,
    };
    assert_eq!(error(d), extent, "the registers must fit the window");
}
