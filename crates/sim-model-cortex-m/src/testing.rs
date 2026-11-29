//! The CPU-only test machine: the U585's flash and SRAM as plain memory, a Cortex-M33 at 160 MHz with halting debug
//! enabled, run by the translator.

use std::io;

use sim::elf::{ElfError, Image, load};
use sim::memory::{Access, AddressSpaceBuilder};
use sim::time::Freq;
use sim_engine::Translator;

use crate::{CortexM, CortexMConfig};

/// The flash: 2 MB at `0x0800_0000`, read-only; the vector table at reset.
pub const FLASH: u32 = 0x0800_0000;
/// The flash's size.
pub const FLASH_SIZE: u32 = 2 * 1024 * 1024;
/// The SRAM: 768 KB at `0x2000_0000`, read-write.
pub const SRAM: u32 = 0x2000_0000;
/// The SRAM's size.
pub const SRAM_SIZE: u32 = 768 * 1024;

/// `e_machine` of an Arm file, `EM_ARM` (the System V ABI's machine numbers).
const EM_ARM: u16 = 40;

/// The core clock, 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// Why the CPU-only machine can't be made.
#[derive(Debug, thiserror::Error)]
pub enum CpuOnlyError {
    /// The ELF file doesn't load into the flash and the SRAM.
    #[error("the ELF file: {0}")]
    Elf(#[from] ElfError),
    /// The host can't run the translator: no BMI2, or the mapping of its arena failed.
    #[error("the translator: {0}")]
    Host(#[from] io::Error),
}

/// The CPU-only machine with the ELF executable `elf` loaded, after a reset, run by the translator, and the loaded
/// image.
///
/// # Errors
/// [`CpuOnlyError::Elf`] for an ELF file that doesn't load into the flash and the SRAM; [`CpuOnlyError::Host`] for a
/// host the translator can't run on.
///
/// # Panics
/// Never: the flash and the SRAM don't overlap and end below 4 GiB (invariant-not-enforced: cpu-only-map).
pub fn cpu_only(elf: &[u8]) -> Result<(CortexM, Image), CpuOnlyError> {
    let mut builder = AddressSpaceBuilder::new();
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: cpu-only-map (two fixed regions that neither overlap nor pass 4 GiB)"
    )]
    builder
        .region(FLASH, Access::ReadOnly, vec![0; FLASH_SIZE as usize])
        .and_then(|b| b.region(SRAM, Access::ReadWrite, vec![0; SRAM_SIZE as usize]))
        .expect("the flash and the SRAM fit the address space");
    let config = CortexMConfig {
        clock: CLOCK,
        vtor: FLASH,
        halting_debug: true,
    };
    load(elf, EM_ARM, &mut builder)
        .map_err(CpuOnlyError::Elf)
        .and_then(|image| {
            Translator::new()
                .map_err(CpuOnlyError::Host)
                .map(|translator| (CortexM::new(config, builder.build(), translator), image))
        })
}
