//! A minimal assembly for the unit tests of the board-independent code: the Cortex-M33 in the U585's configuration
//! on a fixed 4 MHz clock, its two ports on a bus matrix with flash at `0x0800_0000` and SRAM at `0x2000_0000`, no
//! peripherals.

use sim_cortex_m::{CorePort, IrqLines, PriorityBits, VectorTable};
use sim_machine::{BusMatrix, Composite, Memory, MemoryBlock};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;

use crate::{Assembly, CortexM33};

const CLOCK: Freq = match Freq::hz(4_000_000) {
    Ok(f) => f,
    Err(_) => panic!("4 MHz is a valid frequency"),
};

/// The test machine.
#[derive(Composite, Debug)]
pub(crate) struct Tiny {
    clock: FixedClock,
    core: CortexM33,
    flash: MemoryBlock,
    ram: MemoryBlock,
    matrix: BusMatrix,
}

impl Default for Tiny {
    fn default() -> Self {
        let clock = FixedClock::builder().freq(CLOCK).build();
        let core = CortexM33::builder()
            .irq_lines(IrqLines::of::<126>())
            .priority_bits(PriorityBits::of::<4>())
            .boot(VectorTable::of::<0x0800_0000>())
            .build();
        clock.clock().to(core.cpu.processor_clock());
        clock.clock().to(core.cpu.reference_clock());
        let matrix = BusMatrix::new();
        let c_ahb = matrix.input(core.cpu.port(CorePort::CAhb));
        let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
        let flash = MemoryBlock::new(Memory::flash(0x20_0000));
        let ram = MemoryBlock::new(Memory::ram(0x1_0000));
        // The core's port rule: C-AHB below 0x2000_0000, S-AHB from it on.
        (matrix.output(0x0800_0000..0x0820_0000))
            .to(&flash)
            .from([c_ahb]);
        (matrix.output(0x2000_0000..0x2001_0000))
            .to(&ram)
            .from([s_ahb]);
        Self {
            clock,
            core,
            flash,
            ram,
            matrix,
        }
    }
}

impl Assembly for Tiny {
    const PROGRAM: &'static str = "tiny";
    const ABOUT: &'static str = "Run firmware on the test machine until it exits.";

    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self> {
        clocks.is_none().then(Self::default)
    }
}
