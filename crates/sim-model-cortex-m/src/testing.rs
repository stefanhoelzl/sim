//! The CPU-only test machine: the U585's flash and SRAM as plain memory, a Cortex-M33 at 160 MHz with halting debug
//! enabled, run by the translator.

use std::io;

use sim::RegionAccess;
use sim::elf::{ElfError, Image, Region, load};
use sim::memory::{ExecutableMemory, Flash, Inline, MemoryMapped, Ram, Soc, Target};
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

/// The core clock, 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// The CPU-only machine's state: its flash and its SRAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuOnly {
    /// The flash, [`FLASH_SIZE`] bytes.
    pub flash: Flash,
    /// The SRAM, [`SRAM_SIZE`] bytes.
    pub sram: Ram,
}

/// The CPU-only machine's description: the flash at [`FLASH`], executable and inline read-only, and the SRAM at
/// [`SRAM`], inline read-write.
pub const CPU_ONLY: &[Target<CpuOnly>] = &[
    Target {
        base: FLASH,
        size: FLASH_SIZE,
        peek: Some(|m, offset, width| m.flash.peek(offset, width)),
        read: |m, access| m.flash.read(access),
        write: |m, access, value| m.flash.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadOnly,
            bytes: |m| m.flash.bytes_mut(),
        }),
    },
    Target {
        base: SRAM,
        size: SRAM_SIZE,
        peek: None,
        read: |m, access| m.sram.read(access),
        write: |m, access, value| m.sram.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadWrite,
            bytes: |m| m.sram.bytes_mut(),
        }),
    },
];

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
/// Never: the period of 160 MHz is 6250 ps, whole (invariant-not-enforced: cpu-only-clock).
pub fn cpu_only(elf: &[u8]) -> Result<(CortexM, Image), CpuOnlyError> {
    machine(elf, Translator::new())
}

/// The CPU-only machine of `elf`, run by `translator` if the host gave one: [`cpu_only`] with the translator's
/// error, which a host with BMI2 never gives, reachable by a test through `__private::cpu_only_on`.
pub(crate) fn machine(
    elf: &[u8],
    translator: io::Result<Translator<Armv8m>>,
) -> Result<(CortexM, Image), CpuOnlyError> {
    let translator = translator?;
    let mut machine = CpuOnly {
        flash: Flash::new(vec![0; FLASH_SIZE as usize]),
        sram: Ram::new(vec![0; SRAM_SIZE as usize]),
    };
    let image = load(
        elf,
        EM_ARM,
        &mut [
            Region {
                base: FLASH,
                bytes: machine.flash.bytes_mut(),
            },
            Region {
                base: SRAM,
                bytes: machine.sram.bytes_mut(),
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
    let core = CortexM::new(config, Soc::new(CPU_ONLY, machine), translator)
        .expect("160 MHz has a whole period");
    Ok((core, image))
}
