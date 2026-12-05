//! Unit tests of sim-model-cortex-m (specs/architecture/testing.md "Concepts"): one binary, counted for coverage.
//! Every expected value is worked out by hand from DDI0553 rB.z, the Cortex-M4 TRM (100166 r0p1-04) Table 3-1 and
//! 3-2, and the note's stated choices, cited at its test, never taken from a run of the code. The instruction
//! encodings were checked with the pinned `arm-none-eabi-as` (`./x env`).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

mod allocations;
mod costs;
mod debug;
mod end_to_end;
mod reset;
mod run;

use sim::memory::{Access, AddressSpace, AddressSpaceBuilder};
use sim::time::{Freq, Instant};
use sim_engine::Translator;
use sim_model_cortex_m::{CortexM, CortexMConfig};

/// The read-only region of the vector table and the code, 4 KiB.
const FLASH: u32 = 0x0800_0000;
const FLASH_SIZE: usize = 0x1000;
/// The read-write region, 64 KiB.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: usize = 0x1_0000;
/// The stack pointer at reset: the middle of the RAM.
const STACK: u32 = RAM + 0x8000;
/// The reset handler: right after the two words of the vector table the tests use.
const ENTRY: u32 = FLASH + 8;
/// `BKPT #0` [DDI0553 rB.z §C2.4.25 p.579].
const BKPT: u16 = 0xBE00;

/// The picoseconds of a cycle at 160 MHz: 10^12 / (160 * 10^6) = 6 250, exact.
const PS_PER_CYCLE: u64 = 6_250;

/// The instant of the edge of cycle `n` at 160 MHz.
fn at(n: u64) -> Instant {
    Instant::from_ps(n * PS_PER_CYCLE)
}

/// 160 MHz, the vector table at `vtor`.
fn config(vtor: u32, halting_debug: bool) -> CortexMConfig {
    CortexMConfig {
        clock: Freq::from_hz(160_000_000).unwrap(),
        vtor,
        halting_debug,
    }
}

/// The flash's bytes: zero, with `words` and `code` at their addresses.
struct Flash(Vec<u8>);

impl Flash {
    fn new() -> Self {
        Self(vec![0; FLASH_SIZE])
    }

    fn word(mut self, addr: u32, value: u32) -> Self {
        let at = (addr - FLASH) as usize;
        self.0[at..at + 4].copy_from_slice(&value.to_le_bytes());
        self
    }

    fn code(mut self, addr: u32, halfwords: &[u16]) -> Self {
        let at = (addr - FLASH) as usize;
        for (i, h) in halfwords.iter().enumerate() {
            self.0[at + 2 * i..at + 2 * i + 2].copy_from_slice(&h.to_le_bytes());
        }
        self
    }

    /// The vector table at `FLASH`: the stack at `STACK`, the reset handler at `ENTRY`, Thumb.
    fn table() -> Self {
        Self::new().word(FLASH, STACK).word(FLASH + 4, ENTRY | 1)
    }

    /// The address space of the flash and a zeroed RAM.
    fn space(self) -> AddressSpace {
        let mut builder = AddressSpaceBuilder::new();
        builder
            .region(FLASH, Access::ReadOnly, self.0)
            .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0; RAM_SIZE]))
            .unwrap();
        builder.build()
    }
}

/// A core whose flash holds `flash`, after a reset.
fn core_on(flash: Flash, config: CortexMConfig) -> CortexM {
    CortexM::new(config, flash.space(), Translator::new().unwrap())
}

/// A core with `code` at `ENTRY`, the vector table at `FLASH`, halting debug as given.
fn core_with(code: &[u16], halting_debug: bool) -> CortexM {
    core_on(
        Flash::table().code(ENTRY, code),
        config(FLASH, halting_debug),
    )
}

/// A core with `code` at `ENTRY`, halting debug enabled.
fn core(code: &[u16]) -> CortexM {
    core_with(code, true)
}
