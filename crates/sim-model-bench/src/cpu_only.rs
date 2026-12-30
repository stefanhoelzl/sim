//! The test machines: the U585's flash and SRAM as plain memory, a Cortex-M33 at 160 MHz or at a clock of the caller's
//! with halting debug enabled, run by the translator.
//!
//! [`CpuOnly`] is the CPU-only machine; a [`TestMachine`] is any machine built around its memories, such as the bench
//! machine, [`BenchMachine`](crate::BenchMachine). The constructor parses the ELF file and copies each of
//! its segments into the memory that holds it (specs/architecture/memory.md, "The memory models and the loader").

use std::io;

use sim::elf::{ElfError, Firmware, Image, parse};
use sim::memory::{Bus, Chip, Shape, Target};
use sim::signal::{Digital, Input};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Fpu};
use sim_engine::Translator;
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};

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

/// The core clock of the test machines of [`machine`] and [`machine_on`], 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
pub(crate) const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// A test machine: a chip whose state is the machine, with its state at reset, the core's clock input among it.
///
/// The flash at [`FLASH`] and the SRAM at [`SRAM`] are among its targets, whose bytes the constructor fills and a
/// harness reads through its bus.
pub trait TestMachine: CortexMChip<State = Self> {
    /// The state at reset, its core's clock input holding `clock` with its edge 0 at instant 0.
    fn reset(clock: Freq) -> Self;
}

/// The CPU-only machine's state: its flash and its SRAM, whose bytes the bus holds, and the core's clock input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuOnly {
    /// The flash, [`FLASH_SIZE`] bytes.
    pub flash: Flash<FLASH_SIZE>,
    /// The SRAM, [`SRAM_SIZE`] bytes.
    pub sram: Ram<SRAM_SIZE>,
    /// The core's clock input.
    pub clock: Input<Digital>,
}

/// Copies each segment of `firmware` into the bytes of `bus`'s memory that holds all of them, the flash or the SRAM,
/// at its physical address.
///
/// # Errors
/// [`MachineError::OutsideMemories`] for the first segment that no memory holds whole. Every segment's place is
/// checked before the first byte is written, so an error leaves the memories as they were.
pub fn load<M: TestMachine>(bus: &mut Bus<M>, firmware: &Firmware<'_>) -> Result<(), MachineError> {
    let places = firmware
        .segments()
        .iter()
        .map(|segment| {
            let (addr, len) = (segment.addr(), segment.bytes().len());
            let held = |base: u32, size: u32| {
                let offset = addr.checked_sub(base)? as usize;
                (offset + len <= size as usize).then_some((base, offset..offset + len))
            };
            held(FLASH, FLASH_SIZE)
                .or_else(|| held(SRAM, SRAM_SIZE))
                .ok_or(MachineError::OutsideMemories {
                    index: segment.index(),
                    addr,
                })
        })
        .collect::<Result<Vec<_>, _>>()?;
    for ((base, range), segment) in places.into_iter().zip(firmware.segments()) {
        let bytes = bus.view_mut(base).unwrap_or_default();
        bytes[range].copy_from_slice(segment.bytes());
    }
    Ok(())
}

/// The CPU-only machine's description: the flash at [`FLASH`] and the SRAM at [`SRAM`].
pub const CPU_ONLY: &[Target<CpuOnly>] = &[
    Target {
        base: FLASH,
        shape: Shape::of::<Flash<FLASH_SIZE>>(),
        read: |m: &mut CpuOnly, view, access| sim::memory::read(&mut m.flash, view, access),
        write: |m: &mut CpuOnly, view, access, value| {
            sim::memory::write(&mut m.flash, view, access, value)
        },
    },
    Target {
        base: SRAM,
        shape: Shape::of::<Ram<SRAM_SIZE>>(),
        read: |m: &mut CpuOnly, view, access| sim::memory::read(&mut m.sram, view, access),
        write: |m: &mut CpuOnly, view, access, value| {
            sim::memory::write(&mut m.sram, view, access, value)
        },
    },
];

impl Chip for CpuOnly {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CPU_ONLY;
}

impl CortexMChip for CpuOnly {
    const CLOCK: fn(&Self) -> &Input<Digital> = |m| &m.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
}

impl TestMachine for CpuOnly {
    fn reset(clock: Freq) -> Self {
        Self {
            flash: Flash,
            sram: Ram,
            clock: Input::new(Digital::clock(Clock::new(clock, Instant::from_ps(0)))),
        }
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
pub fn machine<M: TestMachine>(elf: &[u8]) -> Result<(CortexM<M>, Image), MachineError> {
    machine_on::<M>(elf, Translator::new())
}

/// The test machine `M` of `elf`, run by `translator` if the host gave one: [`machine`] with the translator's error,
/// which a host with BMI2 never gives: the test seam of the host's error.
///
/// # Errors
/// As [`machine`]'s, the host's that of `translator`.
pub fn machine_on<M: TestMachine>(
    elf: &[u8],
    translator: io::Result<Translator<Armv8m, M>>,
) -> Result<(CortexM<M>, Image), MachineError> {
    machine_with_clock(elf, translator, CLOCK)
}

/// The test machine `M` of `elf`, run by `translator` if the host gave one, its core clock `clock`: [`machine_on`] at
/// another frequency.
///
/// # Errors
/// As [`machine_on`]'s.
pub fn machine_with_clock<M: TestMachine>(
    elf: &[u8],
    translator: io::Result<Translator<Armv8m, M>>,
    clock: Freq,
) -> Result<(CortexM<M>, Image), MachineError> {
    let translator = translator?;
    let firmware = parse(elf, EM_ARM)?;
    let mut bus = Bus::new(M::reset(clock));
    load(&mut bus, &firmware)?;
    let config = CortexMConfig {
        vtor: FLASH,
        halting_debug: true,
    };
    let core = CortexM::new(config, bus, translator);
    Ok((core, firmware.image().clone()))
}

#[cfg(test)]
mod tests {
    use sim::memory::Bus;

    use super::{CLOCK, CpuOnly, FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};

    /// The CPU-only machine's memories are its bus's bytes, zero at reset, of their sizes.
    #[test]
    fn the_cpu_only_machine_s_memories_are_its_bus_s_bytes() {
        let mut bus = Bus::<CpuOnly>::new(CpuOnly::reset(CLOCK));
        assert_eq!(bus.view(FLASH).map(<[u8]>::len), Some(FLASH_SIZE as usize));
        assert!(
            bus.view(SRAM)
                .expect("SRAM has a view")
                .iter()
                .all(|&b| b == 0)
        );
        bus.view_mut(SRAM).expect("SRAM has a view")[0] = 7;
        assert_eq!(bus.view(SRAM).expect("SRAM has a view")[0], 7);
        assert_eq!(bus.view(SRAM).map(<[u8]>::len), Some(SRAM_SIZE as usize));
    }

    /// The memories are the U585's: 2 MB of flash at `0x0800_0000` to `0x081F_FFFF` and 768 KB of SRAM at
    /// `0x2000_0000` to `0x200B_FFFF`, SRAM1 to SRAM3 [RM0456 Rev 7 §2.3.2 Figure 4 p.142, §2.3.3 Table 7 p.149]
    /// (specs/hardware/stm32u585/ref/memory-map.md, "Memories"), the values themselves, not the constants.
    #[test]
    fn the_memories_are_the_u585_s_2_mb_of_flash_and_768_kb_of_sram() {
        let bus = Bus::<CpuOnly>::new(CpuOnly::reset(CLOCK));
        assert_eq!(bus.view(0x0800_0000).map(<[u8]>::len), Some(0x20_0000));
        assert_eq!(bus.view(0x2000_0000).map(<[u8]>::len), Some(0xC_0000));
        assert_eq!(
            (FLASH, FLASH_SIZE, SRAM, SRAM_SIZE),
            (0x0800_0000, 0x20_0000, 0x2000_0000, 0xC_0000)
        );
    }
}
