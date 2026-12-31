//! Unit tests of sim-model-cortex-m (specs/architecture/testing.md "Concepts"): one binary, counted for coverage.
//! Every expected value is worked out by hand from DDI0553 rB.z, the Cortex-M4 TRM (100166 r0p1-04) Table 3-1 and
//! 3-2, and the note's stated choices, cited at its test, never taken from a run of the code. The instruction
//! encodings were checked with the pinned `arm-none-eabi-as` (`./x env`).

#![expect(
    clippy::expect_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

mod agenda;
mod allocations;
mod asleep;
mod asynchronous;
mod board;
mod chip;
mod clock_input;
mod coded;
mod costs;
mod counts;
mod debug;
mod end_to_end;
mod fp_lines;
mod instants;
mod interceptors;
mod lazy_master;
mod lines;
mod loads;
mod machine;
mod masters;
mod plain_counts;
mod random_sleeps;
mod registers;
mod reset;
mod run;
mod seam;
mod systick;
mod transfers;

use sim::memory::{Bus, Shape, Target};
use sim::signal::{Digital, Input};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};

/// The read-only region of the vector table and the code, 4 KiB.
const FLASH: u32 = 0x0800_0000;
const FLASH_SIZE: usize = 0x1000;
/// The read-write region, 64 KiB.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1_0000;
/// The stack pointer at reset: the middle of the RAM.
const STACK: u32 = RAM + 0x8000;
/// The reset handler: after the vector table of 16 words and the handlers' words.
const ENTRY: u32 = FLASH + 0x100;
/// The exception numbers of `HardFault` and `SVCall` [DDI0553 rB.z §B3.9 p.80].
const HARD_FAULT: u32 = 3;
const SV_CALL: u32 = 11;

/// The handler of exception `n`, a BKPT: a word each after the vector table.
const fn handler(n: u32) -> u32 {
    FLASH + 0x40 + 4 * n
}

/// The word at `addr` of the test chip's RAM, from the bus's bytes.
fn ram_word(core: &CortexM<Chip>, addr: u32) -> u32 {
    let view = core.bus().view(RAM).expect("the RAM has a view");
    let at = (addr - RAM) as usize;
    u32::from_le_bytes([view[at], view[at + 1], view[at + 2], view[at + 3]])
}

/// The return address of the frame `PushStack` put below `sp`, 8-byte aligned: word 6 of the 8 at (sp - 0x20) AND NOT 4
/// [DDI0553 rB.z §E2.1.335 p.2061 lines 21-41].
fn return_address(core: &CortexM<Chip>, sp: u32) -> u32 {
    ram_word(core, ((sp - 0x20) & !4) + 0x18)
}
/// `BKPT #0` [DDI0553 rB.z §C2.4.25 p.579].
const BKPT: u16 = 0xBE00;

/// The picoseconds of a cycle at 160 MHz: 10^12 / (160 * 10^6) = 6 250, exact.
const PS_PER_CYCLE: u64 = 6_250;

/// The instant of the edge of cycle `n` at 160 MHz.
fn at(n: u64) -> Instant {
    Instant::from_ps(n * PS_PER_CYCLE)
}

/// The vector table at `vtor`.
fn config(vtor: u32, halting_debug: bool) -> CortexMConfig {
    CortexMConfig {
        vtor,
        halting_debug,
    }
}

/// The 160 MHz clock, edge 0 at instant 0.
fn grid() -> Clock {
    let freq = Freq::from_hz(160_000_000).expect("160 MHz is a frequency");
    Clock::new(freq, Instant::from_ps(0))
}

/// The core's clock input at 160 MHz.
fn clock() -> Input<Digital> {
    Input::new(Digital::clock(grid()))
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

    /// The vector table at `FLASH`: the stack at `STACK`, the reset handler at `ENTRY`, Thumb; each exception `n` from 2
    /// to 15 at `handler(n)`, Thumb, a BKPT.
    fn table() -> Self {
        (2..16).fold(
            Self::new().word(FLASH, STACK).word(FLASH + 4, ENTRY | 1),
            |flash, n| {
                flash
                    .word(FLASH + 4 * n, handler(n) | 1)
                    .code(handler(n), &[BKPT])
            },
        )
    }

    /// The chip of the flash and a zeroed RAM.
    fn space(self) -> Bus<Chip> {
        let chip = Chip {
            flash: sim_model_bench::memory::Flash,
            ram: Ram,
            clock: clock(),
        };
        let mut bus = Bus::new(chip);
        bus.view_mut(FLASH)
            .expect("the flash has a view")
            .copy_from_slice(&self.0);
        bus
    }
}

/// The test chip's state: its flash, its RAM, and the core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    clock: Input<Digital>,
}

/// The test chip: the flash at [`FLASH`] and the RAM at [`RAM`], both executable.
const CHIP: &[Target<Chip>] = &[
    Target {
        base: FLASH,
        shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
        read: |c: &mut Chip, view, access| sim::memory::read(&mut c.flash, view, access),
        write: |c: &mut Chip, view, access, value| {
            sim::memory::write(&mut c.flash, view, access, value)
        },
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<RAM_SIZE>>(),
        read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
    },
];

/// Sorted and apart, checked at compile time, of the test chip: each base and size a multiple of 4, and its
/// bytes of even lengths.
#[test]
fn the_test_chip_s_description_is_sorted_and_its_ends_are_even() {
    assert!(CHIP[0].base + CHIP[0].shape.size() <= CHIP[1].base);
    let soc = Flash::new().space();
    for target in CHIP {
        assert_eq!((target.base % 4, target.shape.size() % 4), (0, 0));
    }
    let lengths = [FLASH, RAM].map(|base| soc.view(base).expect("each memory has a view").len());
    assert_eq!(lengths.map(|n| n % 2), [0, 0]);
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's and the RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes = [
        Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
        Shape::of::<Ram<RAM_SIZE>>(),
    ];
    let described: Vec<Shape> = CHIP.iter().map(|target| target.shape).collect();
    assert_eq!(described, shapes);
}

impl sim::memory::Chip for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

impl CortexMChip for Chip {
    const CLOCK: fn(&Self) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// The word at `addr` of the CPU-only machine's flash or SRAM, from the bus's bytes: no access, no time; `None`
/// outside them.
fn word(core: &CortexM<sim_model_bench::cpu_only::CpuOnly>, addr: u32) -> Option<u32> {
    use sim_model_bench::cpu_only::{FLASH as CPU_FLASH, SRAM};
    let base = if addr >= SRAM { SRAM } else { CPU_FLASH };
    let bytes = core.bus().view(base)?;
    let at = usize::try_from(addr.checked_sub(base)?).ok()?;
    let word = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(word.try_into().ok()?))
}

/// A core whose flash holds `flash`, after a reset.
fn core_on(flash: Flash, config: CortexMConfig) -> CortexM<Chip> {
    CortexM::new(
        config,
        flash.space(),
        Translator::new().expect("the translator builds"),
    )
}

/// A core with `code` at `ENTRY`, the vector table at `FLASH`, halting debug as given.
fn core_with(code: &[u16], halting_debug: bool) -> CortexM<Chip> {
    core_on(
        Flash::table().code(ENTRY, code),
        config(FLASH, halting_debug),
    )
}

/// A core with `code` at `ENTRY`, halting debug enabled.
fn core(code: &[u16]) -> CortexM<Chip> {
    core_with(code, true)
}
