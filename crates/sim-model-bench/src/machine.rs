//! The bench machine: the CPU-only machine plus the bench peripherals.

use sim::memory::{Chip, ExecutableMemory, MemoryMapped, Target};
use sim_model_cortex_m::testing::{CpuOnly, FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};

use crate::peripherals::{BENCH_PERIPHERALS, BenchPeripherals, SIZE};

/// The bench machine's state: the CPU-only machine's flash and SRAM, and the bench peripherals with their count.
///
/// ```
/// use sim_model_bench::BenchMachine;
/// use sim::memory::Chip;
/// use sim_model_cortex_m::testing::{TestMachine, machine};
///
/// // Three windows: the flash, the SRAM, and the bench peripherals at 0x4040_0000.
/// let bases: Vec<u32> = BenchMachine::TARGETS.iter().map(|t| t.base).collect();
/// assert_eq!(bases, [0x0800_0000, 0x2000_0000, 0x4040_0000]);
/// assert!(BenchMachine::reset().memories().sram.bytes().iter().all(|&b| b == 0));
/// // An ELF file builds the machine as it builds the CPU-only one.
/// assert!(machine::<BenchMachine>(&[]).is_err());
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchMachine {
    memories: CpuOnly,
    peripherals: BenchPeripherals,
}

impl Chip for BenchMachine {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            size: FLASH_SIZE,
            peek: Some(|m, offset, width| m.memories.flash.peek(offset, width)),
            read: |m, access| m.memories.flash.read(access),
            write: |m, access, value| m.memories.flash.write(access, value),
        },
        Target {
            base: SRAM,
            size: SRAM_SIZE,
            peek: Some(|m, offset, width| m.memories.sram.peek(offset, width)),
            read: |m, access| m.memories.sram.read(access),
            write: |m, access, value| m.memories.sram.write(access, value),
        },
        Target {
            base: BENCH_PERIPHERALS,
            size: SIZE,
            peek: None,
            read: |m, access| m.peripherals.read(access),
            write: |m, access, value| m.peripherals.write(access, value),
        },
    ];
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
