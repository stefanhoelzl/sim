//! The u585p map and its firmware (specs/architecture/benchmarks.md, "The test firmware of the u585p map"): a chip of
//! the U585's flash, its SRAM, and its 101 nonsecure peripheral windows, each a model of 12 word registers of which six
//! are plain bytes of its view (registers 1-2, 4-5, 7-8) and six callbacks (0, 3, 6, 9-11), the rest of the window a
//! reserved callback range; 303 small plain ranges beside two memories, so that its accesses take the routines. Each
//! ELF of `bench/firmware/plainregs/` runs on it through its triggers to its end, once on the translator and once with
//! the fast path off; the helper alone is the oracle: the same output, its checksum, the same core state, chip, and
//! cycles.

use std::io;

use sim::memory::{Access, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, View};
use sim::signal::{Digital, Input};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Fpu};
use sim_engine::__private::without_fast_path;
use sim_engine::Translator;
use sim_model_bench::cpu_only::{FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine, machine_on};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip};

use crate::harness::{PS_PER_CYCLE, elf_dir, halt_at, output};

/// The peripherals.
const N: usize = 101;

/// The bytes of each peripheral's view: its 12 registers.
const VIEW: u32 = 0x30;

/// More cycles than any of the ELFs runs: 101 rounds of 101 peripherals, under 300 000 instructions.
const LIMIT: u64 = 10_000_000;

/// The ELFs, of plain registers and of callback registers, loads and stores.
const ELFS: [&str; 4] = [
    "plainregs-reads",
    "plainregs-writes",
    "plainregs-callback-reads",
    "plainregs-callback-writes",
];

/// The chip's state: each peripheral's count of its callbacks' accesses and values, and the core's clock input.
#[derive(Clone, Debug, PartialEq, Eq)]
struct U585p {
    counts: [u32; N],
    clock: Input<Digital>,
}

impl TestMachine for U585p {
    fn reset(clock: Freq) -> Self {
        Self {
            counts: [0; N],
            clock: Input::new(Digital::clock(Clock::new(clock, Instant::from_ps(0)))),
        }
    }
}

/// A peripheral of 12 word registers in a window of `W` bytes, half of them plain; its callbacks count in `.0`.
struct Regs<'a, const W: u32>(&'a mut u32);

/// A callback range of both directions.
const fn both(start: u32, end: u32) -> CallbackRange {
    CallbackRange {
        start,
        end,
        read: true,
        write: true,
    }
}

/// Registers 0, 3, 6, and 9-11 callbacks, the rest of the window reserved: the plain ranges 4..12, 16..24, 28..36.
impl<const W: u32> MemoryView for Regs<'_, W> {
    const SIZE: u32 = W;
    const BACKED: u32 = VIEW;
    const RANGES: &'static [CallbackRange] = &[
        both(0x00, 0x04),
        both(0x0C, 0x10),
        both(0x18, 0x1C),
        both(0x24, 0x30),
        both(0x30, W),
    ];

    /// A register's read counts and gives the count and its range; the reserved range reads 0.
    fn read(&mut self, _: &mut View<'_>, range: usize, _: Access) -> Result<u32, BusFault> {
        if range == 4 {
            return Ok(0);
        }
        *self.0 = self.0.wrapping_add(1);
        Ok(*self.0 ^ u32::try_from(range).expect("a range's index fits a u32"))
    }

    /// A register's write adds its value to the count; the reserved range ignores it.
    fn write(
        &mut self,
        _: &mut View<'_>,
        range: usize,
        _: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if range != 4 {
            *self.0 = self.0.wrapping_add(value);
        }
        Ok(())
    }
}

/// The description: the flash, the SRAM, and the peripherals `(index, base, window size)`, sorted by base.
macro_rules! description {
    ($(($k:literal, $base:literal, $size:literal))*) => {
        /// The chip's targets.
        const TARGETS: [Target<U585p>; 2 + N] = [
            Target {
                base: FLASH,
                shape: Shape::of::<Flash<FLASH_SIZE>>(),
                read: |_, view, access| sim::memory::read(&mut Flash::<FLASH_SIZE>, view, access),
                write: |_, view, access, value| {
                    sim::memory::write(&mut Flash::<FLASH_SIZE>, view, access, value)
                },
            },
            Target {
                base: SRAM,
                shape: Shape::of::<Ram<SRAM_SIZE>>(),
                read: |_, view, access| sim::memory::read(&mut Ram::<SRAM_SIZE>, view, access),
                write: |_, view, access, value| {
                    sim::memory::write(&mut Ram::<SRAM_SIZE>, view, access, value)
                },
            },
            $(Target {
                base: $base,
                shape: Shape::of::<Regs<'_, $size>>(),
                read: |m: &mut U585p, view, access| {
                    sim::memory::read(&mut Regs::<$size>(&mut m.counts[$k]), view, access)
                },
                write: |m: &mut U585p, view, access, value| {
                    sim::memory::write(&mut Regs::<$size>(&mut m.counts[$k]), view, access, value)
                },
            }),*
        ];
    };
}

impl Chip for U585p {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &TARGETS;
}

impl CortexMChip for U585p {
    const CLOCK: fn(&Self) -> &Input<Digital> = |m| &m.clock;
    const FPU: Fpu = Fpu::NONE;
}

/// Runs the ELF `name` on the u585p chip through its triggers to its end on `translator`; its output and the core.
fn run_on(
    name: &str,
    translator: io::Result<Translator<Armv8m, U585p>>,
) -> (String, CortexM<U585p>) {
    let elf = std::fs::read(elf_dir().join(format!("{name}.elf")))
        .expect("the test firmware's ELF exists");
    let (mut core, image) =
        machine_on::<U585p>(&elf, translator).expect("the test firmware's ELF builds a machine");
    let end = Instant::from_ps(LIMIT * PS_PER_CYCLE);
    for imm in [1, 2] {
        halt_at(&mut core, end, imm, name);
        core.resume(core.state().pc + 2)
            .expect("the core resumes past the BKPT");
    }
    halt_at(&mut core, end, 0, name);
    let out = output::<U585p>(
        &core,
        image
            .symbol("bench_out")
            .expect("the image has the symbol bench_out"),
        image
            .symbol("bench_out_len")
            .expect("the image has the symbol bench_out_len"),
    );
    assert_eq!(core.state().r[0], 1, "{name}: r0; its output:\n{out}");
    (out, core)
}

/// Each u585p ELF gives, through the fast path, exactly what it gives with the fast path off, the helper alone: its
/// output (its checksum), the core's state, the chip (the peripherals' counts and every byte), and the cycles.
#[test]
fn each_u585p_elf_ends_as_with_the_helper_alone() {
    for name in ELFS {
        let (out, core) = run_on(name, Translator::new());
        let (helper, oracle) = run_on(name, without_fast_path());
        assert!(
            out.starts_with("sum "),
            "{name}: its checksum line, {out:?}"
        );
        assert_eq!(out, helper, "{name}: the output");
        assert_eq!(core.state(), oracle.state(), "{name}: the core's state");
        assert!(core.bus() == oracle.bus(), "{name}: the chip");
        assert_eq!(core.cycles(), oracle.cycles(), "{name}: the cycles");
    }
}

description! {
    (0, 0x40000000, 0x400) // TIM2
    (1, 0x40000400, 0x400) // TIM3
    (2, 0x40000800, 0x400) // TIM4
    (3, 0x40000C00, 0x400) // TIM5
    (4, 0x40001000, 0x400) // TIM6
    (5, 0x40001400, 0x400) // TIM7
    (6, 0x40002C00, 0x400) // WWDG
    (7, 0x40003000, 0x400) // IWDG
    (8, 0x40003800, 0x400) // SPI2
    (9, 0x40004400, 0x400) // USART2
    (10, 0x40004800, 0x400) // USART3
    (11, 0x40004C00, 0x400) // UART4
    (12, 0x40005000, 0x400) // UART5
    (13, 0x40005400, 0x400) // I2C1
    (14, 0x40005800, 0x400) // I2C2
    (15, 0x40006000, 0x400) // CRS
    (16, 0x40008400, 0x400) // I2C4
    (17, 0x40009400, 0x400) // LPTIM2
    (18, 0x4000A400, 0x400) // FDCAN1
    (19, 0x4000AC00, 0x400) // FDCAN1_RAM
    (20, 0x4000DC00, 0x400) // UCPD1
    (21, 0x40012C00, 0x400) // TIM1
    (22, 0x40013000, 0x400) // SPI1
    (23, 0x40013400, 0x400) // TIM8
    (24, 0x40013800, 0x400) // USART1
    (25, 0x40014000, 0x400) // TIM15
    (26, 0x40014400, 0x400) // TIM16
    (27, 0x40014800, 0x400) // TIM17
    (28, 0x40015400, 0x400) // SAI1
    (29, 0x40015800, 0x400) // SAI2
    (30, 0x40020000, 0x1000) // GPDMA1
    (31, 0x40021000, 0x400) // CORDIC
    (32, 0x40021400, 0x400) // FMAC
    (33, 0x40022000, 0x400) // FLASH
    (34, 0x40023000, 0x400) // CRC
    (35, 0x40024000, 0x400) // TSC
    (36, 0x40025000, 0x1000) // MDF1
    (37, 0x40026000, 0x1000) // RAMCFG
    (38, 0x4002B000, 0xC00) // DMA2D
    (39, 0x40030400, 0x400) // ICache
    (40, 0x40031400, 0x400) // DCACHE
    (41, 0x40032400, 0x400) // GTZC1_TZSC
    (42, 0x40032800, 0x400) // GTZC1_TZIC
    (43, 0x40032C00, 0x400) // GTZC1_MPCBB1
    (44, 0x40033000, 0x400) // GTZC1_MPCBB2
    (45, 0x40033400, 0x400) // GTZC1_MPCBB3
    (46, 0x40036400, 0x800) // BKPSRAM
    (47, 0x42020000, 0x400) // GPIOA
    (48, 0x42020400, 0x400) // GPIOB
    (49, 0x42020800, 0x400) // GPIOC
    (50, 0x42020C00, 0x400) // GPIOD
    (51, 0x42021000, 0x400) // GPIOE
    (52, 0x42021400, 0x400) // GPIOF
    (53, 0x42021800, 0x400) // GPIOG
    (54, 0x42021C00, 0x400) // GPIOH
    (55, 0x42022000, 0x400) // GPIOI
    (56, 0x42028000, 0x300) // ADC1
    (57, 0x42028300, 0x100) // ADC12
    (58, 0x4202C000, 0x400) // DCMI
    (59, 0x4202C400, 0x400) // PSSI
    (60, 0x42040000, 0x80000) // OTG_FS
    (61, 0x420C0000, 0x400) // AES
    (62, 0x420C0400, 0x400) // HASH
    (63, 0x420C0800, 0x400) // RNG
    (64, 0x420C0C00, 0x400) // SAES
    (65, 0x420C2000, 0x2000) // PKA
    (66, 0x420C4000, 0x400) // OCTOSPIM
    (67, 0x420C5000, 0x400) // OTFDEC1
    (68, 0x420C5400, 0x400) // OTFDEC2
    (69, 0x420C8000, 0x400) // SDMMC1
    (70, 0x420C8400, 0x400) // DLYBSD1
    (71, 0x420C8800, 0x400) // DLYBSD2
    (72, 0x420C8C00, 0x400) // SDMMC2
    (73, 0x420CF000, 0x400) // DLYBOS1
    (74, 0x420CF400, 0x400) // DLYBOS2
    (75, 0x420D0400, 0x400) // FMC
    (76, 0x420D1400, 0x400) // OCTOSPI1
    (77, 0x420D2400, 0x400) // OCTOSPI2
    (78, 0x46000400, 0x400) // SYSCFG
    (79, 0x46002000, 0x400) // SPI3
    (80, 0x46002400, 0x400) // LPUART1
    (81, 0x46002800, 0x400) // I2C3
    (82, 0x46004400, 0x400) // LPTIM1
    (83, 0x46004800, 0x400) // LPTIM3
    (84, 0x46004C00, 0x400) // LPTIM4
    (85, 0x46005000, 0x400) // OPAMP
    (86, 0x46005400, 0x400) // COMP
    (87, 0x46007400, 0x400) // VREFBUF
    (88, 0x46007800, 0x400) // RTC
    (89, 0x46007C00, 0x400) // TAMP
    (90, 0x46020000, 0x400) // LPGPIO1
    (91, 0x46020800, 0x400) // PWR
    (92, 0x46020C00, 0x400) // RCC
    (93, 0x46021000, 0x400) // ADC4
    (94, 0x46021800, 0x400) // DAC1
    (95, 0x46022000, 0x400) // EXTI
    (96, 0x46023000, 0x400) // GTZC2_TZSC
    (97, 0x46023400, 0x400) // GTZC2_TZIC
    (98, 0x46023800, 0x400) // GTZC2_MPCBB4
    (99, 0x46024000, 0x1000) // ADF1
    (100, 0x46025000, 0x1000) // LPDMA1
}
