//! The CPU-only test machine: the U585's flash and SRAM as plain memory, a Cortex-M33 at 160 MHz with halting debug
//! enabled, run by an executor: the interpreter (`cpu_only`) or any other (`cpu_only_on`).

use sim::Executor;
use sim::elf::{ElfError, Image, load};
use sim::memory::{Access, AddressSpaceBuilder};
use sim::time::Freq;
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::Armv8m;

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

/// The CPU-only machine with the ELF executable `elf` loaded, after a reset, run by the interpreter, and the loaded
/// image: [`cpu_only_on`] with the interpreter.
///
/// # Errors
/// The [`ElfError`] of an ELF file that doesn't load into the flash and the SRAM.
pub fn cpu_only(elf: &[u8]) -> Result<(CortexM<Interpreter<Armv8m>>, Image), ElfError> {
    cpu_only_on(elf, Interpreter::new())
}

/// The CPU-only machine with the ELF executable `elf` loaded, after a reset, run by `executor`, and the loaded image.
///
/// # Errors
/// The [`ElfError`] of an ELF file that doesn't load into the flash and the SRAM.
///
/// # Panics
/// Never: the flash and the SRAM don't overlap and end below 4 GiB (invariant-not-enforced: cpu-only-map).
pub fn cpu_only_on<E: Executor<Armv8m>>(
    elf: &[u8],
    executor: E,
) -> Result<(CortexM<E>, Image), ElfError> {
    let mut builder = AddressSpaceBuilder::new();
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: cpu-only-map (two fixed regions that neither overlap nor pass 4 GiB)"
    )]
    builder
        .region(FLASH, Access::ReadOnly, vec![0; FLASH_SIZE as usize])
        .and_then(|b| b.region(SRAM, Access::ReadWrite, vec![0; SRAM_SIZE as usize]))
        .expect("the flash and the SRAM fit the address space");
    let image = load(elf, EM_ARM, &mut builder)?;
    let config = CortexMConfig {
        clock: CLOCK,
        vtor: FLASH,
        halting_debug: true,
    };
    Ok((CortexM::new(config, builder.build(), executor), image))
}
