//! The bench machine: the CPU-only machine plus the bench peripherals, among the peripheral windows of a real chip.
//!
//! Each of the five bench blocks is a target of its own, at its address, among dummy windows laid out as the
//! STM32U585's nonsecure peripherals in the 16 MB at `0x4000_0000` (APB1, APB2, and AHB1; RM0456 Rev 7 §2.3.2 Table 6,
//! the SVD's windows), so that an access to a block finds its route through a crowded 16 MB, as on a real chip
//! (specs/planned/memory-access/route.md, "The bench machine"). A dummy answers every access with a bus fault.

use sim::memory::{Access, BusFault, Chip, Shape, Target, View};
use sim::signal::Input;
use sim::time::{Clock, Freq};
use sim_model_cortex_m::CortexMChip;

use crate::cpu_only::{CpuOnly, FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};
use crate::memory::{Absent, Flash, Ram};
use crate::peripherals::{
    BENCH_PERIPHERALS, BenchPeripherals, Block, BlockView, COUNTER, FIFO, FLAG, PORT, PORT2,
};

/// The bench machine's state: the CPU-only machine's flash and SRAM, and the bench peripherals with their count.
///
/// ```
/// use sim_model_bench::BenchMachine;
/// use sim::memory::{Bus, Chip};
/// use sim::time::Freq;
/// use sim_model_bench::cpu_only::{TestMachine, machine};
///
/// let bases: Vec<u32> = BenchMachine::TARGETS.iter().map(|t| t.base).collect();
/// assert_eq!(bases[..2], [0x0800_0000, 0x2000_0000]);
/// let bus = Bus::<BenchMachine>::new(BenchMachine::reset(Freq::from_hz(160_000_000)?));
/// assert!(bus.view(0x2000_0000).expect("SRAM has a view").iter().all(|&b| b == 0));
/// // An ELF file builds the machine as it builds the CPU-only one.
/// assert!(machine::<BenchMachine>(&[]).is_err());
/// # Ok::<(), sim::time::FreqOutOfRange>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchMachine {
    memories: CpuOnly,
    peripherals: BenchPeripherals,
}

/// The nonsecure peripheral windows of the STM32U585 in the 16 MB at `0x4000_0000`, each a dummy of its size (SVD
/// STM32U585, RM0456 Rev 7 §2.3.2 Table 6): APB1 from TIM2, APB2 from TIM1, and AHB1 from GPDMA1 to `GTZC1_MPCBB3`.
const U585: [Target<BenchMachine>; 46] = [
    Target {
        base: 0x4000_0000,
        ..Dummy::<0x400>::TARGET
    }, // TIM2
    Target {
        base: 0x4000_0400,
        ..Dummy::<0x400>::TARGET
    }, // TIM3
    Target {
        base: 0x4000_0800,
        ..Dummy::<0x400>::TARGET
    }, // TIM4
    Target {
        base: 0x4000_0C00,
        ..Dummy::<0x400>::TARGET
    }, // TIM5
    Target {
        base: 0x4000_1000,
        ..Dummy::<0x400>::TARGET
    }, // TIM6
    Target {
        base: 0x4000_1400,
        ..Dummy::<0x400>::TARGET
    }, // TIM7
    Target {
        base: 0x4000_2C00,
        ..Dummy::<0x400>::TARGET
    }, // WWDG
    Target {
        base: 0x4000_3000,
        ..Dummy::<0x400>::TARGET
    }, // IWDG
    Target {
        base: 0x4000_3800,
        ..Dummy::<0x400>::TARGET
    }, // SPI2
    Target {
        base: 0x4000_4400,
        ..Dummy::<0x400>::TARGET
    }, // USART2
    Target {
        base: 0x4000_4800,
        ..Dummy::<0x400>::TARGET
    }, // USART3
    Target {
        base: 0x4000_4C00,
        ..Dummy::<0x400>::TARGET
    }, // UART4
    Target {
        base: 0x4000_5000,
        ..Dummy::<0x400>::TARGET
    }, // UART5
    Target {
        base: 0x4000_5400,
        ..Dummy::<0x400>::TARGET
    }, // I2C1
    Target {
        base: 0x4000_5800,
        ..Dummy::<0x400>::TARGET
    }, // I2C2
    Target {
        base: 0x4000_6000,
        ..Dummy::<0x400>::TARGET
    }, // CRS
    Target {
        base: 0x4000_8400,
        ..Dummy::<0x400>::TARGET
    }, // I2C4
    Target {
        base: 0x4000_9400,
        ..Dummy::<0x400>::TARGET
    }, // LPTIM2
    Target {
        base: 0x4000_A400,
        ..Dummy::<0x400>::TARGET
    }, // FDCAN1
    Target {
        base: 0x4000_AC00,
        ..Dummy::<0x400>::TARGET
    }, // FDCAN1_RAM
    Target {
        base: 0x4000_DC00,
        ..Dummy::<0x400>::TARGET
    }, // UCPD1
    Target {
        base: 0x4001_2C00,
        ..Dummy::<0x400>::TARGET
    }, // TIM1
    Target {
        base: 0x4001_3000,
        ..Dummy::<0x400>::TARGET
    }, // SPI1
    Target {
        base: 0x4001_3400,
        ..Dummy::<0x400>::TARGET
    }, // TIM8
    Target {
        base: 0x4001_3800,
        ..Dummy::<0x400>::TARGET
    }, // USART1
    Target {
        base: 0x4001_4000,
        ..Dummy::<0x400>::TARGET
    }, // TIM15
    Target {
        base: 0x4001_4400,
        ..Dummy::<0x400>::TARGET
    }, // TIM16
    Target {
        base: 0x4001_4800,
        ..Dummy::<0x400>::TARGET
    }, // TIM17
    Target {
        base: 0x4001_5400,
        ..Dummy::<0x400>::TARGET
    }, // SAI1
    Target {
        base: 0x4001_5800,
        ..Dummy::<0x400>::TARGET
    }, // SAI2
    Target {
        base: 0x4002_0000,
        ..Dummy::<0x1000>::TARGET
    }, // GPDMA1
    Target {
        base: 0x4002_1000,
        ..Dummy::<0x400>::TARGET
    }, // CORDIC
    Target {
        base: 0x4002_1400,
        ..Dummy::<0x400>::TARGET
    }, // FMAC
    Target {
        base: 0x4002_2000,
        ..Dummy::<0x400>::TARGET
    }, // FLASH
    Target {
        base: 0x4002_3000,
        ..Dummy::<0x400>::TARGET
    }, // CRC
    Target {
        base: 0x4002_4000,
        ..Dummy::<0x400>::TARGET
    }, // TSC
    Target {
        base: 0x4002_5000,
        ..Dummy::<0x1000>::TARGET
    }, // MDF1
    Target {
        base: 0x4002_6000,
        ..Dummy::<0x1000>::TARGET
    }, // RAMCFG
    Target {
        base: 0x4002_B000,
        ..Dummy::<0xC00>::TARGET
    }, // DMA2D
    Target {
        base: 0x4003_0400,
        ..Dummy::<0x400>::TARGET
    }, // ICACHE
    Target {
        base: 0x4003_1400,
        ..Dummy::<0x400>::TARGET
    }, // DCACHE
    Target {
        base: 0x4003_2400,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_TZSC
    Target {
        base: 0x4003_2800,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_TZIC
    Target {
        base: 0x4003_2C00,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_MPCBB1
    Target {
        base: 0x4003_3000,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_MPCBB2
    Target {
        base: 0x4003_3400,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_MPCBB3
];

/// The blocks, by their index in the description's last five targets.
const BLOCKS: [(Block, u32); 5] = [
    (Block::Flag, FLAG),
    (Block::Counter, COUNTER),
    (Block::Fifo, FIFO),
    (Block::Port, PORT),
    (Block::Port2, PORT2),
];

/// The read of the block `B` of [`BLOCKS`]: its target's function, built into each access.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as a closure, the compiler calls two blocks' reads, whose word reads then keep a frame of 2 \
              pushes and a view on the stack (membench-registers, ./x bench)"
)]
fn read_block<const B: usize>(
    m: &mut BenchMachine,
    view: &mut View<'_>,
    access: Access,
) -> Result<u32, BusFault> {
    sim::memory::read(&mut m.peripherals.block(BLOCKS[B].0), view, access)
}

/// The write of the block `B` of [`BLOCKS`], as [`read_block`]'s.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as read_block's (membench-registers, ./x bench)"
)]
fn write_block<const B: usize>(
    m: &mut BenchMachine,
    view: &mut View<'_>,
    access: Access,
    value: u32,
) -> Result<(), BusFault> {
    sim::memory::write(&mut m.peripherals.block(BLOCKS[B].0), view, access, value)
}

/// The target of the block `B` of [`BLOCKS`]: one callback range over its 4 KB, its functions the block's view, with
/// no decode of the offset. A constant, which only the compiler evaluates.
struct BlockTarget<const B: usize>;

impl<const B: usize> BlockTarget<B> {
    const TARGET: Target<BenchMachine> = Target {
        base: BENCH_PERIPHERALS + BLOCKS[B].1,
        shape: Shape::of::<BlockView<'_>>(),
        read: read_block::<B>,
        write: write_block::<B>,
    };
}

/// The dummy window of `N` bytes at 0, which the description moves to its base: an absent model, every access a bus
/// fault. A constant, which only the compiler evaluates.
struct Dummy<const N: u32>;

impl<const N: u32> Dummy<N> {
    const TARGET: Target<BenchMachine> = Target {
        base: 0,
        shape: Shape::of::<Absent<N>>(),
        read: |_, view, access| sim::memory::read(&mut Absent::<N>, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Absent::<N>, view, access, value),
    };
}

/// The description, sorted by base: the flash, the SRAM, the dummies, and the five blocks.
const DESCRIPTION: [Target<BenchMachine>; 2 + U585.len() + 5] = {
    let mut targets = [Dummy::<0x400>::TARGET; 2 + U585.len() + 5];
    targets[0] = Target {
        base: FLASH,
        shape: Shape::of::<Flash<FLASH_SIZE>>(),
        read: |m: &mut BenchMachine, view, access| {
            sim::memory::read(&mut m.memories.flash, view, access)
        },
        write: |m: &mut BenchMachine, view, access, value| {
            sim::memory::write(&mut m.memories.flash, view, access, value)
        },
    };
    targets[1] = Target {
        base: SRAM,
        shape: Shape::of::<Ram<SRAM_SIZE>>(),
        read: |m: &mut BenchMachine, view, access| {
            sim::memory::read(&mut m.memories.sram, view, access)
        },
        write: |m: &mut BenchMachine, view, access, value| {
            sim::memory::write(&mut m.memories.sram, view, access, value)
        },
    };
    let mut k = 0;
    while k < U585.len() {
        targets[2 + k] = U585[k];
        k += 1;
    }
    let blocks = [
        BlockTarget::<0>::TARGET,
        BlockTarget::<1>::TARGET,
        BlockTarget::<2>::TARGET,
        BlockTarget::<3>::TARGET,
        BlockTarget::<4>::TARGET,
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

impl CortexMChip for BenchMachine {
    const CLOCK: fn(&Self) -> &Input<Clock> = |m| &m.memories.clock;
}

impl TestMachine for BenchMachine {
    fn reset(clock: Freq) -> Self {
        Self {
            memories: CpuOnly::reset(clock),
            peripherals: BenchPeripherals::default(),
        }
    }
}
