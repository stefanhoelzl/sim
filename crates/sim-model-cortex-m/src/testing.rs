//! The test machines: the U585's flash and SRAM as plain memory, a Cortex-M33 at 160 MHz with halting debug enabled,
//! run by the translator.
//!
//! [`CpuOnly`] is the CPU-only machine; a [`TestMachine`] is any machine built around its memories, such as the bench
//! machine of `sim-model-bench` (specs/planned/memory-access/bench-peripherals.md).

use core::fmt::Debug;
use std::io;

use sim::elf::{ElfError, Image, Region, load};
use sim::memory::{ExecutableMemory, Flash, MemoryMapped, Ram, Soc, Target};
use sim::time::Freq;
use sim_engine::Translator;

use sim_isa_armv8m::Armv8m;

use crate::{CortexM, CortexMConfig};

/// The flash: 2 MB at `0x0800_0000`; the vector table at reset.
pub const FLASH: u32 = 0x0800_0000;
/// The flash's size.
pub const FLASH_SIZE: u32 = 2 * 1024 * 1024;
/// The SRAM: 768 KB at `0x2000_0000`.
pub const SRAM: u32 = 0x2000_0000;
/// The SRAM's size.
pub const SRAM_SIZE: u32 = 768 * 1024;

/// `e_machine` of an Arm file, `EM_ARM` (the System V ABI's machine numbers).
const EM_ARM: u16 = 40;

/// The core clock of every test machine, 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// A test machine's state: its description, its state at reset, and the flash and the SRAM in it, which the loader
/// fills and a harness reads.
pub trait TestMachine: Clone + Debug + PartialEq + 'static {
    /// The machine's targets, sorted by base, the windows apart, each base and size a multiple of 4.
    const DESCRIPTION: &'static [Target<Self>];

    /// The state at reset, the memories zero.
    fn reset() -> Self;

    /// The flash and the SRAM.
    fn memories(&self) -> &CpuOnly;

    /// The flash and the SRAM, to load them.
    fn memories_mut(&mut self) -> &mut CpuOnly;
}

/// The CPU-only machine's state: its flash and its SRAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuOnly {
    /// The flash, [`FLASH_SIZE`] bytes.
    pub flash: Flash,
    /// The SRAM, [`SRAM_SIZE`] bytes.
    pub sram: Ram,
}

/// The CPU-only machine's description: the flash at [`FLASH`] and the SRAM at [`SRAM`], both executable.
pub const CPU_ONLY: &[Target<CpuOnly>] = &[
    Target {
        base: FLASH,
        size: FLASH_SIZE,
        peek: Some(|m, offset, width| m.flash.peek(offset, width)),
        read: |m, access| m.flash.read(access),
        write: |m, access, value| m.flash.write(access, value),
    },
    Target {
        base: SRAM,
        size: SRAM_SIZE,
        peek: Some(|m, offset, width| m.sram.peek(offset, width)),
        read: |m, access| m.sram.read(access),
        write: |m, access, value| m.sram.write(access, value),
    },
];

impl TestMachine for CpuOnly {
    const DESCRIPTION: &'static [Target<Self>] = CPU_ONLY;

    fn reset() -> Self {
        Self {
            flash: Flash::new(vec![0; FLASH_SIZE as usize]),
            sram: Ram::new(vec![0; SRAM_SIZE as usize]),
        }
    }

    fn memories(&self) -> &CpuOnly {
        self
    }

    fn memories_mut(&mut self) -> &mut CpuOnly {
        self
    }
}

/// Why a test machine can't be made.
#[derive(Debug, thiserror::Error)]
pub enum MachineError {
    /// The ELF file doesn't load into the flash and the SRAM.
    #[error("the ELF file: {0}")]
    Elf(#[from] ElfError),
    /// The host can't run the translator: no BMI2, or the mapping of its arena failed.
    #[error("the translator: {0}")]
    Host(#[from] io::Error),
}

/// The test machine `M` with the ELF executable `elf` loaded, after a reset, run by the translator, and the loaded
/// image.
///
/// # Errors
/// [`MachineError::Elf`] for an ELF file that doesn't load into the flash and the SRAM; [`MachineError::Host`] for a
/// host the translator can't run on.
///
/// # Panics
/// Never: the period of 160 MHz is 6250 ps, whole (invariant-not-enforced: cpu-only-clock).
pub fn machine<M: TestMachine>(elf: &[u8]) -> Result<(CortexM, Image), MachineError> {
    machine_on::<M>(elf, Translator::new())
}

/// The test machine `M` of `elf`, run by `translator` if the host gave one: [`machine`] with the translator's error,
/// which a host with BMI2 never gives, reachable by a test through `__private::cpu_only_on`.
pub(crate) fn machine_on<M: TestMachine>(
    elf: &[u8],
    translator: io::Result<Translator<Armv8m>>,
) -> Result<(CortexM, Image), MachineError> {
    let translator = translator?;
    let mut machine = M::reset();
    let memories = machine.memories_mut();
    let image = load(
        elf,
        EM_ARM,
        &mut [
            Region {
                base: FLASH,
                bytes: memories.flash.bytes_mut(),
            },
            Region {
                base: SRAM,
                bytes: memories.sram.bytes_mut(),
            },
        ],
    )?;
    let config = CortexMConfig {
        clock: CLOCK,
        vtor: FLASH,
        halting_debug: true,
    };
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: cpu-only-clock (160 MHz has a whole period, 6250 ps)"
    )]
    let core = CortexM::new(config, Soc::new(M::DESCRIPTION, machine), translator)
        .expect("160 MHz has a whole period");
    Ok((core, image))
}

#[cfg(test)]
mod tests {
    use super::{CpuOnly, FLASH_SIZE, SRAM_SIZE, TestMachine};

    /// The CPU-only machine is its own memories, zero at reset.
    #[test]
    fn the_cpu_only_machine_is_its_own_memories() {
        let mut machine = CpuOnly::reset();
        assert_eq!(machine.memories().flash.bytes().len(), FLASH_SIZE as usize);
        assert!(machine.memories().sram.bytes().iter().all(|&b| b == 0));
        machine.memories_mut().sram.bytes_mut()[0] = 7;
        assert_eq!(machine.sram.bytes()[0], 7);
        assert_eq!(machine.memories().sram.bytes().len(), SRAM_SIZE as usize);
    }
}
