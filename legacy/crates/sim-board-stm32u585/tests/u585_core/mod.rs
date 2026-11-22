//! What the tests that wire their own machine around the U585's core (`tim2en_gating.rs`,
//! `tim_same_instant_write.rs`, `usart_traffic.rs`) share: the core itself, and a small interconnect for it.
//!
//! The library builds the same core and interconnect in its private `core()` and `Matrices`, and keeps them private:
//! the crate's interface is its boards (`CpuOnly`, `Bench`, `Full`) and the constants of the chip, not the steps that
//! wire them, and an item made `pub` for these tests alone would widen that interface. These tests wire a machine of
//! their own (a core, the RCC, and the peripheral under test, without the board's other models), so they build the
//! core here from the same values: 126 interrupt lines, 4 priority bits, the vector table at the flash's base; and
//! the part of the interconnect they need from the same rows: the core's C-AHB reaches the flash, its S-AHB the
//! system windows and an APB bus behind its AHB-to-APB bridge [RM0456 r7 Figure 1 p.131, §2.1.12 p.133].

use std::ops::Range;

use sim_board::CortexM33;
use sim_cortex_m::{CorePort, IrqLines, PriorityBits, VectorTable};
use sim_machine::{Bus, BusInput, BusMatrix, Composite, MemoryBlock};
use sim_periph_stm32::bus::ApbBridge;
use sim_types::Window;

/// The flash's base: the core's vector table.
const FLASH: u32 = 0x0800_0000;

/// The U585's Cortex-M33: the board's interrupt lines and priority bits, the vector table at the flash's base
/// (`0x0800_0000`).
pub(crate) fn core() -> CortexM33 {
    CortexM33::builder()
        .irq_lines(IrqLines::of::<126>())
        .priority_bits(PriorityBits::of::<4>())
        .boot(VectorTable::of::<0x0800_0000>())
        .build()
}

/// The addresses of `window`.
pub(crate) const fn range(window: Window) -> Range<u32> {
    window.base.get()..window.base.get() + window.size
}

/// The interconnect of these tests: a bus matrix with the core's C-AHB and S-AHB ports as its inputs, the flash at
/// `0x0800_0000` behind C-AHB, and an APB bus behind its AHB-to-APB bridge (the bridge on the matrix's output to it)
/// behind S-AHB.
#[derive(Composite)]
pub(crate) struct Fabric {
    matrix: BusMatrix,
    bridge: ApbBridge,
    /// The APB bus: the tests place their peripheral on its outputs.
    pub(crate) apb: Bus,
}

impl Fabric {
    /// The interconnect of `core` with `flash` of `size` bytes and the APB bus over `apb`; `system` places the windows
    /// the S-AHB port reaches besides the APB bus, given the matrix and that port.
    pub(crate) fn new(
        core: &CortexM33,
        (flash, size): (&MemoryBlock, u32),
        apb: Range<u32>,
        system: impl FnOnce(&BusMatrix, BusInput<'_>),
    ) -> Self {
        let (matrix, bridge, bus) = (BusMatrix::new(), ApbBridge::default(), Bus::new());
        let c_ahb = matrix.input(core.cpu.port(CorePort::CAhb));
        let s_ahb = matrix.input(core.cpu.port(CorePort::SAhb));
        matrix.output(FLASH..FLASH + size).to(flash).from([c_ahb]);
        (matrix.output(apb).with(bridge.middleware()))
            .to(&bus)
            .from([s_ahb]);
        system(&matrix, s_ahb);
        Self {
            matrix,
            bridge,
            apb: bus,
        }
    }
}
