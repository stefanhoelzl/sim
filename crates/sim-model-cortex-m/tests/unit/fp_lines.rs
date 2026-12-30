//! The author's test of an interrupt line that a store of the FP context's lazy save moves
//! (specs/architecture/floating-point.md), on a toy chip whose device raises the line at any store. The expected values
//! are worked out by hand from the rules of DDI0553 rB.z, cited at the test, never taken from a run of the code. The
//! encodings were checked with the pinned `arm-none-eabi-as`.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, MemoryView, Model, Producer, Shape,
    Target, View,
};
use sim::signal::{Digital, Input, Outputs};
use sim_arch_armv8m::{Fpu, Stop};
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, Interrupt, Line, Lines};

use crate::agenda::{mov32, str};
use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, STACK, at, clock, config, handler};

/// The device, whose stores the save makes.
const DEVICE: u32 = 0x4000_0000;
/// The exception number of the device's interrupt, 0.
const IRQ: u32 = 16;
/// `NVIC_ISER0`, CPACR, FPCCR, and FPCAR [DDI0553 rB.z §D1.2.186 p.1770, §D1.2.14 p.1483, §D1.2.100 p.1633, §D1.2.99
/// p.1632]; FPCCR's ASPEN, LSPEN, HFRDY, and LSPACT.
const ISER: u32 = 0xE000_E100;
const CPACR: u32 = 0xE000_ED88;
const FPCCR: u32 = 0xE000_EF34;
const FPCAR: u32 = 0xE000_EF38;
const TO_SAVE: u32 = 0xC000_0011;

/// The device's window: a callback at every store, which counts it and raises the line.
struct DeviceShape;

impl MemoryView for DeviceShape {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x100,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The toy chip: its memories, the device's line and the stores it saw, the core's lines, and its clock.
#[derive(Clone, Debug, PartialEq)]
struct Wired {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    line: Outputs<Digital, 1>,
    stores: Vec<(u32, u32)>,
    lines: Lines,
    clock: Input<Digital>,
}

struct FromDevice;

impl Producer<Wired> for FromDevice {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(DEVICE);
    const OUTPUTS: fn(&mut Wired) -> &mut Self::Outputs = |w| &mut w.line;
}

struct DeviceLine;
impl Interrupt<Wired> for DeviceLine {
    const NUMBER: u16 = 0;
    type From = FromDevice;
    const LINE: usize = 0;
}

impl Chip for Wired {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |w, view, access| sim::memory::read(&mut w.flash, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.ram, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.ram, view, access, value),
        },
        Target {
            base: DEVICE,
            shape: Shape::of::<DeviceShape>(),
            read: |_, view, access| sim::memory::read(&mut DeviceShape, view, access),
            write: |w, _, access, value| {
                w.stores.push((access.offset(), value));
                w.line.set(0, Digital::HIGH);
                Ok(())
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line<DeviceLine>>()];
    const MODELS: &'static [Model<Self>] = &[Model {
        target: DEVICE,
        wake: |_, _, _| {},
    }];
}

impl CortexMChip for Wired {
    const CLOCK: fn(&Self) -> &Input<Digital> = |w| &w.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
    const INTERRUPTS: u16 = 1;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|w| &mut w.lines);
}

/// The store of `value` at `addr`: MOVW and MOVT of each, and STR.
fn poke(addr: u32, value: u32) -> Vec<u16> {
    [&mov32(2, addr)[..], &mov32(3, value), &[str(3, 2, 0)]].concat()
}

/// The toy chip's core with a program that enables the interrupt and CP10, writes S0, and makes FPCCR ask for a save at
/// the device; then VMOV.F32 s1, #2.0; BKPT; and the address of that VMOV.
fn machine() -> (CortexM<Wired>, u32) {
    let mut code = [poke(ISER, 1), poke(CPACR, 0xF << 20)].concat();
    // VMOV.F32 s0, #1.0.
    code.extend([0xEEB7, 0x0A00]);
    code.extend([poke(FPCAR, DEVICE), poke(FPCCR, TO_SAVE)].concat());
    let needs = ENTRY + 2 * u32::try_from(code.len()).expect("a short program");
    code.extend([0xEEF0, 0x0A00, BKPT]);
    let flash = Flash::table()
        .word(FLASH + 4 * IRQ, handler(IRQ) | 1)
        .code(handler(IRQ), &[BKPT])
        .code(ENTRY, &code);
    let mut bus = Bus::<Wired>::new(Wired {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        line: Outputs::new([Digital::LOW]),
        stores: Vec::new(),
        lines: Lines::new(),
        clock: clock(),
    });
    let own = bus.view_mut(FLASH).expect("the flash has a view");
    own.copy_from_slice(&flash.0);
    let translator = Translator::new().expect("the translator builds");
    (CortexM::new(config(FLASH, true), bus, translator), needs)
}

/// The save's first store raises the line of an enabled interrupt. The save completes, each store made once, and the
/// interrupt is taken at the boundary after it, before the FP instruction that needed the save [§B12.2 p.294, RGYCN,
/// §E2.1.127 p.1977]: its return address is that instruction, and FPCAR is of its own entry's frame.
#[test]
fn a_store_of_the_save_that_raises_a_line_is_followed_by_its_interrupt() {
    let (mut whole, needs) = machine();
    whole.run_until(at(1_000));
    let stop = whole.stop().expect("a halt");
    let halted = (stop.reason, whole.state().pc, whole.state().ipsr);
    assert_eq!(halted, (Stop::Halted, handler(IRQ), IRQ));
    let expected: Vec<(u32, u32)> = (0..17)
        .map(|k| (4 * k, if k == 0 { 0x3F80_0000 } else { 0 }))
        .collect();
    assert_eq!(whole.bus().state().stores, expected);
    let frame = STACK - 0x68;
    let ram = whole.bus().view(RAM).expect("the RAM has a view");
    let ret = (frame + 0x18 - RAM) as usize;
    assert_eq!(ram[ret..ret + 4], needs.to_le_bytes());
    let s = whole.state();
    assert_eq!((s.sp, s.lr, s.fp.s()[1]), (frame, 0xFFFF_FFA8, 0));
    assert_eq!(s.fp.fpcar(), frame + 0x20);
    let (mut cut, _) = machine();
    let mut n = 0;
    while cut.stop().is_none() {
        n += 1;
        cut.run_until(at(n));
    }
    assert_eq!((cut.stop(), cut.cycles()), (whole.stop(), whole.cycles()));
    assert_eq!(cut.state(), whole.state());
    assert!(cut.bus() == whole.bus(), "the chip of the cut run");
}
