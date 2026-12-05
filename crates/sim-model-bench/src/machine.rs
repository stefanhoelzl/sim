//! The bench machine: the CPU-only machine plus the bench peripherals, among the peripheral windows of a real chip.
//!
//! Each of the five bench blocks is a target of its own, at its address, among dummy windows laid out as the
//! STM32U585's nonsecure peripherals in the 16 MB at `0x4000_0000` (APB1, APB2, and AHB1; RM0456 Rev 7 §2.3.2 Table 6,
//! the SVD's windows), so that an access to a block finds its route through a crowded 16 MB, as on a real chip
//! (specs/planned/memory-access/route.md, "The bench machine"). A dummy answers every access with a bus fault.

use sim::memory::{Access, BusFault, Chip, ExecutableMemory, MemoryMapped, Target};
use sim_model_cortex_m::testing::{CpuOnly, FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};

use crate::peripherals::{
    BENCH_PERIPHERALS, BLOCK, BenchPeripherals, Block, COUNTER, FIFO, FLAG, PORT, PORT2,
};

/// The bench machine's state: the CPU-only machine's flash and SRAM, and the bench peripherals with their count.
///
/// ```
/// use sim_model_bench::BenchMachine;
/// use sim::memory::Chip;
/// use sim_model_cortex_m::testing::{TestMachine, machine};
///
/// let bases: Vec<u32> = BenchMachine::TARGETS.iter().map(|t| t.base).collect();
/// assert_eq!(bases[..2], [0x0800_0000, 0x2000_0000]);
/// assert!(BenchMachine::reset().memories().sram.bytes().iter().all(|&b| b == 0));
/// // An ELF file builds the machine as it builds the CPU-only one.
/// assert!(machine::<BenchMachine>(&[]).is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchMachine {
    memories: CpuOnly,
    peripherals: BenchPeripherals,
}

/// The nonsecure peripheral windows of the STM32U585 in the 16 MB at `0x4000_0000`, `(base, size)` (SVD STM32U585,
/// RM0456 Rev 7 §2.3.2 Table 6): APB1 from TIM2, APB2 from TIM1, and AHB1 from GPDMA1 to `GTZC1_MPCBB3`.
const U585: [(u32, u32); 46] = [
    (0x4000_0000, 0x400),  // TIM2
    (0x4000_0400, 0x400),  // TIM3
    (0x4000_0800, 0x400),  // TIM4
    (0x4000_0C00, 0x400),  // TIM5
    (0x4000_1000, 0x400),  // TIM6
    (0x4000_1400, 0x400),  // TIM7
    (0x4000_2C00, 0x400),  // WWDG
    (0x4000_3000, 0x400),  // IWDG
    (0x4000_3800, 0x400),  // SPI2
    (0x4000_4400, 0x400),  // USART2
    (0x4000_4800, 0x400),  // USART3
    (0x4000_4C00, 0x400),  // UART4
    (0x4000_5000, 0x400),  // UART5
    (0x4000_5400, 0x400),  // I2C1
    (0x4000_5800, 0x400),  // I2C2
    (0x4000_6000, 0x400),  // CRS
    (0x4000_8400, 0x400),  // I2C4
    (0x4000_9400, 0x400),  // LPTIM2
    (0x4000_A400, 0x400),  // FDCAN1
    (0x4000_AC00, 0x400),  // FDCAN1_RAM
    (0x4000_DC00, 0x400),  // UCPD1
    (0x4001_2C00, 0x400),  // TIM1
    (0x4001_3000, 0x400),  // SPI1
    (0x4001_3400, 0x400),  // TIM8
    (0x4001_3800, 0x400),  // USART1
    (0x4001_4000, 0x400),  // TIM15
    (0x4001_4400, 0x400),  // TIM16
    (0x4001_4800, 0x400),  // TIM17
    (0x4001_5400, 0x400),  // SAI1
    (0x4001_5800, 0x400),  // SAI2
    (0x4002_0000, 0x1000), // GPDMA1
    (0x4002_1000, 0x400),  // CORDIC
    (0x4002_1400, 0x400),  // FMAC
    (0x4002_2000, 0x400),  // FLASH
    (0x4002_3000, 0x400),  // CRC
    (0x4002_4000, 0x400),  // TSC
    (0x4002_5000, 0x1000), // MDF1
    (0x4002_6000, 0x1000), // RAMCFG
    (0x4002_B000, 0xC00),  // DMA2D
    (0x4003_0400, 0x400),  // ICACHE
    (0x4003_1400, 0x400),  // DCACHE
    (0x4003_2400, 0x400),  // GTZC1_TZSC
    (0x4003_2800, 0x400),  // GTZC1_TZIC
    (0x4003_2C00, 0x400),  // GTZC1_MPCBB1
    (0x4003_3000, 0x400),  // GTZC1_MPCBB2
    (0x4003_3400, 0x400),  // GTZC1_MPCBB3
];

/// A dummy window: every access a bus fault.
const DUMMY: Target<BenchMachine> = Target {
    base: 0,
    size: 0,
    peek: None,
    read: |_, _| Err(BusFault::new()),
    write: |_, _, _| Err(BusFault::new()),
};

/// The target of the bench block `$block` at its offset `$at` from the base: its functions reach the block's
/// peripheral with no decode of the offset.
macro_rules! block {
    ($block:expr, $at:expr) => {
        Target {
            base: BENCH_PERIPHERALS + $at,
            size: BLOCK,
            peek: None,
            read: |m: &mut BenchMachine, access: Access| m.peripherals.read_block($block, access),
            write: |m: &mut BenchMachine, access: Access, value| {
                m.peripherals.write_block($block, access, value)
            },
        }
    };
}

/// The description, sorted by base: the flash, the SRAM, the dummies, and the five blocks.
const DESCRIPTION: [Target<BenchMachine>; 2 + U585.len() + 5] = {
    let mut targets = [DUMMY; 2 + U585.len() + 5];
    targets[0] = Target {
        base: FLASH,
        size: FLASH_SIZE,
        peek: Some(|m, offset, width| m.memories.flash.peek(offset, width)),
        read: |m, access| m.memories.flash.read(access),
        write: |m, access, value| m.memories.flash.write(access, value),
    };
    targets[1] = Target {
        base: SRAM,
        size: SRAM_SIZE,
        peek: Some(|m, offset, width| m.memories.sram.peek(offset, width)),
        read: |m, access| m.memories.sram.read(access),
        write: |m, access, value| m.memories.sram.write(access, value),
    };
    let mut k = 0;
    while k < U585.len() {
        (targets[2 + k].base, targets[2 + k].size) = U585[k];
        k += 1;
    }
    let blocks = [
        block!(Block::Flag, FLAG),
        block!(Block::Counter, COUNTER),
        block!(Block::Fifo, FIFO),
        block!(Block::Port, PORT),
        block!(Block::Port2, PORT2),
    ];
    let mut k = 0;
    while k < blocks.len() {
        targets[2 + U585.len() + k] = blocks[k];
        k += 1;
    }
    targets
};

impl Chip for BenchMachine {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &DESCRIPTION;
}

impl TestMachine for BenchMachine {
    fn reset() -> Self {
        Self {
            memories: CpuOnly::reset(),
            peripherals: BenchPeripherals::default(),
        }
    }

    fn memories(&self) -> &CpuOnly {
        &self.memories
    }

    fn memories_mut(&mut self) -> &mut CpuOnly {
        &mut self.memories
    }
}
