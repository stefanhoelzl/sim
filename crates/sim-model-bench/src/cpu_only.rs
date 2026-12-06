//! The test machines: the U585's flash and SRAM as plain memory, a Cortex-M33 at 160 MHz with halting debug enabled,
//! run by the translator.
//!
//! [`CpuOnly`] is the CPU-only machine; a [`TestMachine`] is any machine built around its memories, such as the bench
//! machine (specs/planned/memory-access/bench-peripherals.md). The constructor parses the ELF file and copies each of
//! its segments into the memory that holds it (specs/planned/memory-access/code-tracking.md, "RAM, flash, and the
//! loader").

use std::io;

use sim::elf::{ElfError, Firmware, Image, parse};
use sim::memory::{Bus, Chip, MemoryMapped, Peek, Target};
use sim::time::Freq;
use sim_engine::Translator;
use sim_isa_armv8m::Armv8m;
use sim_model_cortex_m::{CortexM, CortexMConfig};

use crate::memory::{Flash, Ram};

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

/// A test machine: a chip whose state is the machine, with its state at reset and the flash and the SRAM in it, which
/// the constructor fills and a harness reads.
pub trait TestMachine: Chip<State = Self> {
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

impl CpuOnly {
    /// Copies each segment of `firmware` into the memory that holds all of its bytes, the flash or the SRAM, at its
    /// physical address.
    ///
    /// # Errors
    /// [`MachineError::OutsideMemories`] for the first segment that no memory holds whole. Every segment's place is
    /// checked before the first byte is written, so an error leaves the memories as they were.
    pub fn load(&mut self, firmware: &Firmware<'_>) -> Result<(), MachineError> {
        let (flash, sram) = (self.flash.bytes().len(), self.sram.bytes().len());
        let places = firmware
            .segments()
            .iter()
            .map(|segment| {
                let (addr, len) = (segment.addr(), segment.bytes().len());
                let held = |base: u32, size: usize| {
                    let offset = addr.checked_sub(base)? as usize;
                    (offset + len <= size).then_some(offset..offset + len)
                };
                held(FLASH, flash)
                    .map(|range| (Memory::Flash, range))
                    .or_else(|| held(SRAM, sram).map(|range| (Memory::Sram, range)))
                    .ok_or(MachineError::OutsideMemories {
                        index: segment.index(),
                        addr,
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        for ((memory, range), segment) in places.into_iter().zip(firmware.segments()) {
            let bytes = match memory {
                Memory::Flash => self.flash.bytes_mut(),
                Memory::Sram => self.sram.bytes_mut(),
            };
            bytes[range].copy_from_slice(segment.bytes());
        }
        Ok(())
    }
}

/// The memory of the CPU-only machine that a segment goes into.
#[derive(Clone, Copy, Debug)]
enum Memory {
    Flash,
    Sram,
}

/// The CPU-only machine's description: the flash at [`FLASH`] and the SRAM at [`SRAM`], both with `peek`.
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

impl Chip for CpuOnly {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CPU_ONLY;
}

impl TestMachine for CpuOnly {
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
    /// The ELF file can't be parsed.
    #[error("the ELF file: {0}")]
    Elf(#[from] ElfError),
    /// No memory holds all of the file bytes of the segment of the program header at `index`.
    #[error("the segment of program header {index} at {addr:#010x} isn't inside one memory")]
    OutsideMemories {
        /// The index of the program header.
        index: usize,
        /// The segment's physical address.
        addr: u32,
    },
    /// The host can't run the translator: no BMI2, or the mapping of its arena failed.
    #[error("the translator: {0}")]
    Host(#[from] io::Error),
}

/// The test machine `M` with the ELF executable `elf` loaded, after a reset, run by the translator, and the loaded
/// image.
///
/// # Errors
/// [`MachineError::Elf`] for an ELF file that can't be parsed, [`MachineError::OutsideMemories`] for one whose segment
/// no memory holds; [`MachineError::Host`] for a host the translator can't run on.
///
/// # Panics
/// Never: the period of 160 MHz is 6250 ps, whole (invariant-not-enforced: cpu-only-clock).
pub fn machine<M: TestMachine>(elf: &[u8]) -> Result<(CortexM<M>, Image), MachineError> {
    machine_on::<M>(elf, Translator::new())
}

/// The test machine `M` of `elf`, run by `translator` if the host gave one: [`machine`] with the translator's error,
/// which a host with BMI2 never gives: the test seam of the host's error.
///
/// # Errors
/// As [`machine`]'s, the host's that of `translator`.
///
/// # Panics
/// As [`machine`]'s.
pub fn machine_on<M: TestMachine>(
    elf: &[u8],
    translator: io::Result<Translator<Armv8m, M>>,
) -> Result<(CortexM<M>, Image), MachineError> {
    let translator = translator?;
    let firmware = parse(elf, EM_ARM)?;
    let mut machine = M::reset();
    machine.memories_mut().load(&firmware)?;
    let config = CortexMConfig {
        clock: CLOCK,
        vtor: FLASH,
        halting_debug: true,
    };
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: cpu-only-clock (160 MHz has a whole period, 6250 ps)"
    )]
    let core =
        CortexM::new(config, Bus::new(machine), translator).expect("160 MHz has a whole period");
    Ok((core, firmware.image().clone()))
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
