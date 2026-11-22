//! STM32U585 machines (crates/sim-board-stm32u585/spec/ref/memory-map.md).
//!
//! Three board descriptions (composites of descriptions, machine-description.md "Describe"), each an [`Assembly`], run
//! on a [`Board`]. Each has the Cortex-M33 of the U585 with its supply and the system reset controller
//! ([`sim_board::CortexM33`]: 126 interrupt lines, 4 priority bits, the vector table at the flash), the U585's flash
//! and SRAM, and the U585's interconnect: the bus matrix with the masters' ports as its inputs, the SRD matrix
//! behind it, and on a board with peripherals the AHB buses ([`AHB`]) and the APB buses ([`APB`]) behind their
//! AHB-to-APB bridges (`ApbBridge`). The RCC's gate sits in front of each peripheral its enable bits gate and
//! answers by the STM32 off-rule while the enable bit is off. The [`Board`] adds semihosting as the debug probe.
//! - [`CpuOnly`]: no peripheral models, the core clocked at the reset clock by fixed clocks. It runs firmware that
//!   touches no peripheral, such as benchmark S1 (`CoreMark`, tools/bench/README.md).
//! - [`Bench`]: adds the peripherals the benchmark firmware's S2 and S3 scenarios touch (RCC, GPIOA, USART1,
//!   TIM2..TIM4, GPDMA1) at their SVD windows (`sim_periph_stm32::u585`), and the RCC clocks the core.
//!
//! - [`Full`]: adds FLASH, ICACHE, PWR, GPIOA..GPIOI, USART3 and UART4 and Default Stubs for the DBGMCU and all other SVD peripherals: the
//!   board the Zephyr `hello_world` boot needs.
//!
//! [`listing`] lists the peripheral instances of each assembly for the hardware page of the docs.
//!
//! An access to an address without memory or model is a bus fault.
//!
//! ```no_run
//! use sim_board_stm32u585::{Bench, Board};
//! use sim_loader::Image;
//! use sim_machine::Exit;
//! use sim_semihost::MemConsole;
//! use sim_types::SimDuration;
//!
//! fn run(elf: &[u8]) -> Result<i32, Box<dyn std::error::Error>> {
//!     let mut board = Board::new(Bench::new(), MemConsole::new());
//!     board.load(&Image::from_elf(elf)?)?;
//!     loop {
//!         match board.machine().run_for(SimDuration::from_ps(100_000_000_000))? {
//!             Exit::ProbeExit(code) => return Ok(code),
//!             Exit::TimeReached => {}
//!             other => return Err(format!("stopped: {other:?}").into()),
//!         }
//!     }
//! }
//! ```
#![forbid(unsafe_code)]

mod full;
mod interconnect;
pub mod listing;
mod stubs_generated;

pub use full::Full;
pub use sim_board::{
    Assembly, Board, GdbSocket, Interrupt, Outcome, Replies, cli, cli_signaled, cli_until,
    main_with,
};

use sim_board::CortexM33;

use std::iter;
use std::ops::Range;

use sim_armv8m_bus::Armv8mAhb5;
use sim_cortex_m::{IrqLines, PriorityBits, VectorTable};
use sim_machine::{BusTarget, Composite, MemoryBlock};
use sim_periph::model::PortIndex;
use sim_periph::{Clock, Freq, MiddlewareHandle, OutputHandle, Reset};
use sim_periph_generic::{FixedClock, ResetController};
use sim_periph_stm32::flash::Flash;
use sim_periph_stm32::gpdma::{Channel, Gpdma};
use sim_periph_stm32::gpio::{Gpio, Port};
use sim_periph_stm32::pwr::Pwr;
use sim_periph_stm32::rcc::Rcc;
use sim_periph_stm32::tim::{Event, Tim};
use sim_periph_stm32::u585;
use sim_periph_stm32::usart::Usart;
use sim_types::Window;

use interconnect::{Matrices, Peripherals};

/// The address ranges of the APB1, APB2 and APB3 buses (reserved gaps included), nonsecure and secure aliases.
///
/// Their accesses pass the AHB-to-APB bridges (crates/sim-board-stm32u585/spec/ref/memory-map.md §4).
pub const APB: [Range<u32>; 6] = [
    0x4000_0000..0x4001_2C00,
    0x4001_2C00..0x4002_0000,
    0x4600_0400..0x4602_0000,
    0x5000_0000..0x5001_2C00,
    0x5001_2C00..0x5002_0000,
    0x5600_0400..0x5602_0000,
];

/// The address ranges of the AHB1, AHB2 and AHB3 peripheral buses (reserved gaps included), nonsecure and secure
/// aliases.
///
/// Accesses reach the windows unchanged (crates/sim-board-stm32u585/spec/ref/memory-map.md §4).
pub const AHB: [Range<u32>; 6] = [
    0x4002_0000..0x4202_0000,
    0x4202_0000..0x4600_0400,
    0x4602_0000..0x5000_0000,
    0x5002_0000..0x5202_0000,
    0x5202_0000..0x5600_0400,
    0x5602_0000..0x6000_0000,
];

/// HCLK after reset: SYSCLK is MSIS at 4 MHz, the AHB prescaler divides by 1
/// (crates/sim-board-stm32u585/spec/ref/memory-map.md §2).
pub const RESET_HCLK: Freq = match Freq::hz(4_000_000) {
    Ok(f) => f,
    // compile-time: Rust has no non-zero integer literal, so `Freq::hz` checks the literal when the constant is
    // evaluated
    Err(_) => panic!("4 MHz is a valid frequency"),
};

/// The LSE crystal of the U585 boards, 32.768 kHz (RCC-071-usartsel-decode, RCC-092-lserdy-set; DS13086 r10 Table 83 p.221 "PLL mode, XTAL = 32.768 kHz";
/// RM0456 r7 §11.4.3 p.491).
const LSE: Freq = match Freq::hz(32_768) {
    Ok(f) => f,
    // compile-time: Rust has no non-zero integer literal, so `Freq::hz` checks the literal when the constant is
    // evaluated
    Err(_) => panic!("32.768 kHz is a valid frequency"),
};

/// The `SysTick` reference clock after reset: HCLK / 8 (`RCC_CCIPR1.SYSTICKSEL` = 00, crates/sim-periph-stm32/spec/rcc RCC-044-systick-ref-clock).
const RESET_SYSTICK_REF: Freq = match Freq::hz(500_000) {
    Ok(f) => f,
    // compile-time: Rust has no non-zero integer literal, so `Freq::hz` checks the literal when the constant is
    // evaluated
    Err(_) => panic!("500 kHz is a valid frequency"),
};

/// The NVIC line of the RCC interrupt (crates/sim-periph-stm32/spec/rcc RCC-076-ready-interrupts, a stub: the line stays low in v1).
pub const RCC_IRQ: usize = 9;

/// The NVIC line of the USART1 interrupt (crates/sim-periph-stm32/spec/usart USART-002-interrupt-lines).
pub const USART1_IRQ: usize = 61;

/// The NVIC line of the USART3 interrupt (crates/sim-periph-stm32/spec/usart USART-002-interrupt-lines).
pub const USART3_IRQ: usize = 63;

/// The NVIC line of the UART4 interrupt (USART-002-interrupt-lines).
pub const UART4_IRQ: usize = 64;

/// The NVIC line of the ICACHE interrupt (crates/sim-periph-stm32/spec/icache ICACHE-019-bsyend-interrupt).
pub const ICACHE_IRQ: usize = 107;

/// The NVIC lines of the TIM2, TIM3 and TIM4 interrupts (crates/sim-periph-stm32/spec/tim TIM-002-interrupt-lines).
const TIM_IRQ: [usize; 3] = [45, 46, 47];

/// The NVIC lines of the GPDMA1 channel interrupts, index = channel: channels 0..7 on 29..36, 8..15 on 80..87
/// (crates/sim-periph-stm32/spec/gpdma GPDMA-002-channel-interrupts).
const GPDMA1_IRQ: [usize; Channel::COUNT] = [
    29, 30, 31, 32, 33, 34, 35, 36, 80, 81, 82, 83, 84, 85, 86, 87,
];

/// The GPDMA1 request lines (`CxTR2.REQSEL`) of the TIM2, TIM3 and TIM4 update DMA requests (crates/sim-periph-stm32/spec/tim TIM-003-update-dma-requests).
const TIM_UPD_DMA_REQUEST: [usize; 3] = [60, 65, 71];

/// The GPDMA1 request line of the USART1 receive DMA request (crates/sim-periph-stm32/spec/gpdma GPDMA-120-board-mapping).
const USART1_RX_DMA_REQUEST: usize = 24;

/// The GPDMA1 request line of the USART1 transmit DMA request (crates/sim-periph-stm32/spec/gpdma GPDMA-120-board-mapping).
const USART1_TX_DMA_REQUEST: usize = 25;

/// The GPDMA1 request lines of the USART3 and UART4 receive and transmit DMA requests (crates/sim-periph-stm32/spec/usart
/// USART-003-dma-request-inputs).
const USART3_DMA_REQUESTS: (usize, usize) = (28, 29);
const UART4_DMA_REQUESTS: (usize, usize) = (30, 31);

/// The U585 board without peripheral models.
///
/// HCLK and the `SysTick` reference clock come from fixed clocks, at
/// their reset frequencies ([`RESET_HCLK`] and HCLK / 8) unless [`CpuOnly::at`] sets others, so firmware cannot
/// change them.
#[derive(Composite, Debug)]
pub struct CpuOnly {
    hclk: FixedClock,
    systick_ref: FixedClock,
    core: CortexM33,
    flash: MemoryBlock,
    sram1_3: MemoryBlock,
    sram4: MemoryBlock,
    matrices: Matrices,
}

impl CpuOnly {
    /// The description at the reset clocks.
    #[must_use]
    pub fn new() -> Self {
        Self::at((RESET_HCLK, RESET_SYSTICK_REF))
    }

    /// The description with the fixed clocks `(hclk, systick_ref)` instead of the reset values (`systick_ref`
    /// should be `hclk / 8`). The guest does the same work; only simulated time changes.
    #[must_use]
    pub fn at((hclk, systick_ref): (Freq, Freq)) -> Self {
        let hclk = FixedClock::builder().freq(hclk).build();
        let systick_ref = FixedClock::builder().freq(systick_ref).build();
        let core = core();
        hclk.clock().to(core.cpu.processor_clock());
        systick_ref.clock().to(core.cpu.reference_clock());
        let (matrices, [flash, sram1_3, sram4]) = Matrices::new(&core, None, None);
        Self {
            hclk,
            systick_ref,
            core,
            flash,
            sram1_3,
            sram4,
            matrices,
        }
    }
}

impl Default for CpuOnly {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembly for CpuOnly {
    const PROGRAM: &'static str = "u585-cpu-only";
    const ABOUT: &'static str = "Run firmware on the CPU-only STM32U585 machine until it exits.";

    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self> {
        Some(clocks.map_or_else(Self::new, Self::at))
    }
}

/// The U585 board with the RCC, GPIOA, USART1, TIM2..TIM4 and GPDMA1.
///
/// Each at its nonsecure SVD window and at its IDAU secure alias
/// (memory-access.md "Aliases": the same model, attributes unchanged) with the clock, reset, interrupt and DMA
/// request wiring of its spec; the RCC's `hclk` clocks the core.
///
/// Wiring per crates/sim-periph-stm32/spec/rcc/decisions.md "Ports", the "Ports" of
/// crates/sim-periph-stm32/spec/usart/spec.md, crates/sim-periph-stm32/spec/tim/spec.md and
/// crates/sim-periph-stm32/spec/gpdma/spec.md, GPIO-006-clock-timing, GPIO-015-reset-input, TIM-070-board-mapping
/// and GPDMA-120-board-mapping: the RCC's `hclk` is the core's processor clock and `systick_ref_ck` its `SysTick`
/// reference; `gpioa_hclk` is GPIOA's clock; `usart1_ker_ck` is USART1's kernel clock; `timN_ker_ck` is the kernel
/// clock of `TIMN`; `gpdma1_hclk` is the clock of GPDMA1. The interrupts are NVIC lines [`RCC_IRQ`], [`USART1_IRQ`],
/// `TIM_IRQ` and `GPDMA1_IRQ`. The timers' update DMA requests are the GPDMA1 handshakes `TIM_UPD_DMA_REQUEST`,
/// USART1's DMA requests the handshakes `USART1_RX_DMA_REQUEST` and `USART1_TX_DMA_REQUEST`: one wire each carries
/// the request and its acknowledges (ESC-1). GPDMA1's two master ports are inputs of the bus matrix beside the core's.
/// The RCC's gate of each model's enable bit sits in front of the model, at each window the board places it at:
/// GPIOA, GPDMA1, the timers and USART1 at their nonsecure and secure windows, the FLASH registers and the PWR at
/// their nonsecure window (RCC-119-gated-access-answer). The system reset line resets the core, the RCC, the FLASH
/// registers and the PWR; the RCC's peripheral reset outputs `gpioa_rst`, `gpdma1_rst`, `timN_rst` and `usart1_rst`
/// reset the other models (RCC-077-rstr-assert, RCC-088-system-reset-or, RCC-089-reset-wiring).
#[derive(Composite, Debug)]
pub struct Bench {
    rcc: Rcc,
    core: CortexM33,
    gpioa: Gpio,
    usart1: Usart,
    gpdma1: Gpdma,
    tim2: Tim,
    tim3: Tim,
    tim4: Tim,
    flash_regs: Flash,
    pwr: Pwr,
    flash: MemoryBlock,
    sram1_3: MemoryBlock,
    sram4: MemoryBlock,
    matrices: Matrices,
    buses: Peripherals,
}

impl Bench {
    /// The description.
    #[must_use]
    pub fn new() -> Self {
        let (rcc, core) = rcc_and_core();
        let gpdma1 = gpdma1(&rcc, &core);
        let buses = Peripherals::new();
        let (matrices, [flash, sram1_3, sram4]) = Matrices::new(&core, Some(&gpdma1), Some(&buses));
        let on = &buses;
        place_rcc(on, &rcc);
        gated(
            on,
            [u585::GPDMA1, u585::SEC_GPDMA1],
            (&rcc, Rcc::gpdma1_bus),
            &gpdma1,
        );
        let gpioa = gpio(
            (Port::A, [u585::GPIOA, u585::SEC_GPIOA], Rcc::gpioa_bus),
            (on, &rcc),
            (rcc.gpioa_hclk(), rcc.gpioa_rst()),
        );
        let usart1 = usart(
            (
                Usart::usart().build(),
                [u585::USART1, u585::SEC_USART1],
                Rcc::usart1_bus,
            ),
            (on, &rcc),
            Lines {
                irq: USART1_IRQ,
                dma: (USART1_RX_DMA_REQUEST, USART1_TX_DMA_REQUEST),
            },
            (rcc.usart1_ker_ck(), rcc.usart1_rst()),
            (&core, &gpdma1),
        );
        let [tim2, tim3, tim4] = timers(on, &rcc, &core, &gpdma1);
        let (flash_regs, pwr) = flash_and_pwr(on, (&rcc, &core.reset.sys_rst()), [None, None]);
        Self {
            rcc,
            core,
            gpioa,
            usart1,
            gpdma1,
            tim2,
            tim3,
            tim4,
            flash_regs,
            pwr,
            flash,
            sram1_3,
            sram4,
            matrices,
            buses,
        }
    }
}

impl Default for Bench {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembly for Bench {
    const PROGRAM: &'static str = "u585-bench";
    const ABOUT: &'static str = "Run firmware on the STM32U585 benchmark board until it exits.";

    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self> {
        clocks.is_none().then(Self::new)
    }
}

/// The FLASH registers and the PWR of [`Bench`] and [`Full`] at their nonsecure SVD windows and at the secure aliases
/// the caller gives (`Full` places them, `Bench` doesn't), each behind the RCC's gate of its enable bit: the system
/// reset line resets both (neither has an `RSTR` bit), and the PWR's bus clock is the RCC's `pwr_hclk`
/// (PWR-003-bus-clock-gate, RCC-054-board-clock-wiring). The PWR's `dbp` output is left to the caller: [`Full`]
/// wires it to the RCC, [`Bench`] does not (the benchmark firmware never writes `BDCR`).
fn flash_and_pwr(
    on: &Peripherals,
    (rcc, sys_rst): (&Rcc, &SysReset),
    [flash_secure, pwr_secure]: [Option<Window>; 2],
) -> (Flash, Pwr) {
    let flash = Flash::default();
    let windows = iter::once(u585::FLASH).chain(flash_secure);
    gated(on, windows, (rcc, Rcc::flash_bus), &flash);
    sys_rst.clone().to(flash.reset());
    let pwr = Pwr::default();
    let windows = iter::once(u585::PWR).chain(pwr_secure);
    gated(on, windows, (rcc, Rcc::pwr_bus), &pwr);
    sys_rst.clone().to(pwr.reset());
    rcc.pwr_hclk().to(pwr.bus_clock());
    (flash, pwr)
}

/// The system reset line of the core's reset controller (`core.reset.sys_rst()`).
type SysReset = OutputHandle<ResetController, Reset>;

/// A position of the RCC's gate, named by its handle's method (`Rcc::usart1_bus`): the RCC gates the bus of the
/// U585's masters ([`Armv8mAhb5`]).
type Gate = fn(&Rcc) -> MiddlewareHandle<Rcc, Armv8mAhb5>;

/// Places `target` at each of `windows`, its nonsecure window and its secure aliases, each behind the RCC's gate
/// `gate` (RCC-119-gated-access-answer; memory-access.md "Aliases": the same model and gate at the secure alias).
fn gated<T: BusTarget>(
    on: &Peripherals,
    windows: impl IntoIterator<Item = Window>,
    (rcc, gate): (&Rcc, Gate),
    target: &T,
) {
    for window in windows {
        on.output(window).with(gate(rcc)).to(target);
    }
}

/// The RCC at its nonsecure SVD window and its secure alias; no enable bit gates it.
fn place_rcc(on: &Peripherals, rcc: &Rcc) {
    for window in [u585::RCC, u585::SEC_RCC] {
        on.output(window).to(rcc);
    }
}

/// The NVIC interrupt lines of the U585's Cortex-M33, 126: the lines below are among them.
const IRQ_LINES: IrqLines = IrqLines::of::<126>();

/// The Cortex-M33 of the U585 ([`IRQ_LINES`] interrupt lines, 4 priority bits, the vector table at the flash's
/// base) with its supply (always on) and the system reset controller, which its `SYSRESETREQ` triggers and whose
/// reset line `core.reset.sys_rst()` the other models of the board may join. The caller wires its two clocks.
fn core() -> CortexM33 {
    CortexM33::builder()
        .irq_lines(IRQ_LINES)
        .priority_bits(PriorityBits::of::<4>())
        .boot(VectorTable::of::<0x0800_0000>())
        .build()
}

/// The RCC and the core of [`Bench`] and [`Full`]: the RCC's `hclk` is the core's processor clock and its
/// `systick_ref_ck` the `SysTick` reference, the system reset line resets the RCC, and the RCC interrupt is NVIC
/// line [`RCC_IRQ`] (RCC-044-systick-ref-clock, RCC-054-board-clock-wiring, RCC-088-system-reset-or).
fn rcc_and_core() -> (Rcc, CortexM33) {
    let rcc = Rcc::default();
    let core = core();
    rcc.hclk().to(core.cpu.processor_clock());
    rcc.systick_ref_ck().to(core.cpu.reference_clock());
    core.reset.sys_rst().to(rcc.reset());
    rcc.irq().to(core.cpu.irq(RCC_IRQ));
    (rcc, core)
}

/// The model of `port`, its windows (nonsecure and secure), and its RCC gate.
type Placing<P> = (P, [Window; 2], Gate);

/// A GPIO port at its SVD window on the AHB2 bus and its secure alias, behind its RCC gate, with its clock `hclk`
/// and its reset `rst` from the RCC (GPIO-006-clock-timing, GPIO-015-reset-input, RCC-054-board-clock-wiring,
/// RCC-077-rstr-assert); its pins join no net.
fn gpio(
    (port, windows, gate): Placing<Port>,
    (on, rcc): (&Peripherals, &Rcc),
    (hclk, rst): (RccOut<Clock>, RccOut<Reset>),
) -> Gpio {
    let gpio = Gpio::of(port).build();
    gated(on, windows, (rcc, gate), &gpio);
    hclk.to(gpio.clock());
    rst.to(gpio.reset());
    gpio
}

/// An output of the RCC.
type RccOut<V> = OutputHandle<Rcc, V>;

/// The NVIC line and the GPDMA1 request lines (receive, transmit) of a USART.
#[derive(Clone, Copy)]
struct Lines {
    irq: usize,
    dma: (usize, usize),
}

/// The USART or UART `usart` at its SVD window on its APB bus and its secure alias, behind its RCC gate, with its
/// kernel clock and reset from the RCC, its interrupt on the core's NVIC line and its DMA requests on the `gpdma1`
/// handshakes of `lines` (USART-001-register-windows..USART-003-dma-request-inputs,
/// RCC-054-board-clock-wiring, RCC-077-rstr-assert); its `rx` has no partner on the board.
fn usart(
    (usart, windows, gate): Placing<Usart>,
    (on, rcc): (&Peripherals, &Rcc),
    lines: Lines,
    (ker_ck, rst): PeriphClocks,
    (core, gpdma1): (&CortexM33, &Gpdma),
) -> Usart {
    gated(on, windows, (rcc, gate), &usart);
    ker_ck.to(usart.kernel_clock());
    rst.to(usart.reset());
    usart.irq().to(core.cpu.irq(lines.irq));
    let (rx, tx) = lines.dma;
    usart.dma_rx().to(gpdma1.req(rx));
    usart.dma_tx().to(gpdma1.req(tx));
    usart
}

/// GPDMA1 of [`Bench`] and [`Full`], with its clock `gpdma1_hclk`, the reset `gpdma1_rst` and its
/// channel interrupts on the core's NVIC lines [`GPDMA1_IRQ`] (GPDMA-002-channel-interrupts, GPDMA-012-hclk-gating,
/// GPDMA-120-board-mapping); the board places it at its SVD window and the secure alias (GPDMA-001-register-window).
fn gpdma1(rcc: &Rcc, core: &CortexM33) -> Gpdma {
    let gpdma1 = Gpdma::default();
    rcc.gpdma1_rst().to(gpdma1.reset());
    rcc.gpdma1_hclk().to(gpdma1.clock());
    for (x, line) in GPDMA1_IRQ.into_iter().enumerate() {
        gpdma1.irq(x).to(core.cpu.irq(line));
    }
    gpdma1
}

/// The RCC outputs of a peripheral: its kernel clock and reset.
type PeriphClocks = (RccOut<Clock>, RccOut<Reset>);

/// TIM2..TIM4 of [`Bench`] at their SVD windows on the APB1 bus and secure aliases, each behind its RCC gate, with
/// its kernel clock `timN_ker_ck`, the reset `timN_rst`, its update interrupt on the core's
/// NVIC line of [`TIM_IRQ`], and its update DMA request on the `gpdma1` handshake of [`TIM_UPD_DMA_REQUEST`], which
/// carries its acknowledges (TIM-001-register-windows..TIM-003-update-dma-requests, TIM-070-board-mapping).
fn timers(on: &Peripherals, rcc: &Rcc, core: &CortexM33, gpdma1: &Gpdma) -> [Tim; 3] {
    let timer = |i: usize, (windows, gate): ([Window; 2], Gate), (ker_ck, rst): PeriphClocks| {
        let tim = Tim::default();
        gated(on, windows, (rcc, gate), &tim);
        rst.to(tim.reset());
        ker_ck.to(tim.kernel_clock());
        tim.event(Event::Update).to(core.cpu.irq(TIM_IRQ[i]));
        tim.upd_dma().to(gpdma1.req(TIM_UPD_DMA_REQUEST[i]));
        tim
    };
    [
        timer(
            0,
            ([u585::TIM2, u585::SEC_TIM2], Rcc::tim2_bus),
            (rcc.tim2_ker_ck(), rcc.tim2_rst()),
        ),
        timer(
            1,
            ([u585::TIM3, u585::SEC_TIM3], Rcc::tim3_bus),
            (rcc.tim3_ker_ck(), rcc.tim3_rst()),
        ),
        timer(
            2,
            ([u585::TIM4, u585::SEC_TIM4], Rcc::tim4_bus),
            (rcc.tim4_ker_ck(), rcc.tim4_rst()),
        ),
    ]
}

#[cfg(test)]
mod lazy_tests;

#[cfg(test)]
mod recorder_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use sim_machine::{Component, Machine};

    fn on(bus: &[Range<u32>], w: Window) -> bool {
        let (base, end) = (w.base.get(), u64::from(w.base.get()) + u64::from(w.size));
        bus.iter()
            .any(|r| r.contains(&base) && end <= u64::from(r.end))
    }

    #[test]
    fn the_bus_ranges_hold_their_peripherals() {
        for w in [
            u585::TIM2,
            u585::UCPD1,
            u585::USART1,
            u585::SEC_USART1,
            u585::SYSCFG,
            u585::LPUART1,
            u585::TAMP,
        ] {
            assert!(on(&APB, w) && !on(&AHB, w), "{w:?} is on an APB bus");
        }
        for w in [u585::GPDMA1, u585::GPIOA, u585::RCC, u585::SEC_RCC] {
            assert!(on(&AHB, w) && !on(&APB, w), "{w:?} is on an AHB bus");
        }
    }

    /// The open inputs (slot name, port) of the machine `desc` describes.
    fn shape<C: Component>(desc: &C) -> Vec<(String, &'static str)> {
        let m = Machine::build(desc).unwrap();
        m.unconnected().to_vec()
    }

    /// Every interrupt line the board wires exists on the core (the builder's [`IRQ_LINES`]); a line beyond them would
    /// only warn at run time.
    #[test]
    fn the_wired_interrupt_lines_exist_on_the_core() {
        let lines = [RCC_IRQ, USART1_IRQ, USART3_IRQ, UART4_IRQ, ICACHE_IRQ]
            .into_iter()
            .chain(TIM_IRQ)
            .chain(GPDMA1_IRQ);
        for line in lines {
            assert!(line < usize::from(IRQ_LINES.get()), "line {line}");
        }
    }

    #[test]
    fn the_default_description_is_the_one_at_the_reset_clocks() {
        assert_eq!(shape(&CpuOnly::default()), shape(&CpuOnly::new()));
        assert_eq!(shape(&Bench::default()), shape(&Bench::new()));
        assert_eq!(shape(&Full::default()), shape(&Full::new()));
    }

    /// A reader that finds no file: a run that reads the firmware fails with this message, `--help` reads none.
    fn no_file(path: &str) -> Result<Vec<u8>, String> {
        Err(format!("no file {path}"))
    }

    /// The `--help` outcome of the binary of `A`, after a check that the same arguments without `--help` read the
    /// firmware.
    fn help<A: Assembly>() -> (u8, String, Vec<u8>) {
        let args = ["--help".to_owned(), "fw.elf".to_owned()];
        let read = cli::<A, String>(&args[1..], no_file);
        let want = format!("{}: fw.elf: no file fw.elf\n", A::PROGRAM);
        assert_eq!(
            (read.code, String::from_utf8(read.stderr).unwrap()),
            (2, want)
        );
        let out = cli::<A, String>(&args, no_file);
        (out.code, String::from_utf8(out.stdout).unwrap(), out.stderr)
    }

    /// The signed-off help text of `u585-full`.
    const FULL_HELP: &str = "\
Usage: u585-full [options] <firmware.elf>

Run firmware on the full STM32U585 board until it exits.

Options:
  --stats                  Print counters and the core end state to stderr.
  --for=<n>us|ms|s         End with status 0 after this simulated time.
  --gpio=<paths>           Print each level change of the pins of the named pin arrays (gpioh.pin).
  --gdb=<port>             Serve GDB on 127.0.0.1:<port>; halt at reset.
  --gdb-no-wait            With --gdb, run until a debugger connects.
  --profile=<file>         Write a pprof profile of the run to <file>.
                           View it with: sim profile show <file>
  --profile-views=<views>  Also print views to stderr: summary, mmio, models, irq, memory.
  --workers=<n>            Background compile threads (default 1; 0: main).
  --interpreter=on|off     Interpret blocks before compiling (default on).
  --threshold=<k>|never    Runs before a block is compiled (default 1).
  --lockstep=<l>           Compile deterministically, l dispatches per job
                           (default off).
  --regions=on|off         Loop regions (default on).

Exit status: the guest's (0 to 255), 2 for a bad command line or a run
that stops without an exit request, 130 after Ctrl-C with --profile.
";

    /// The signed-off help text of `u585-cpu-only`.
    const CPU_ONLY_HELP: &str = "\
Usage: u585-cpu-only [options] <firmware.elf>

Run firmware on the CPU-only STM32U585 machine until it exits.

Options:
  --stats                  Print counters and the core end state to stderr.
  --for=<n>us|ms|s         End with status 0 after this simulated time.
  --hclk=<n>Hz|kHz|MHz     Fix the HCLK (default 4 MHz).
  --gpio=<paths>           Print each level change of the pins of the named pin arrays (gpioh.pin).
  --gdb=<port>             Serve GDB on 127.0.0.1:<port>; halt at reset.
  --gdb-no-wait            With --gdb, run until a debugger connects.
  --profile=<file>         Write a pprof profile of the run to <file>.
                           View it with: sim profile show <file>
  --profile-views=<views>  Also print views to stderr: summary, mmio, models, irq, memory.
  --workers=<n>            Background compile threads (default 1; 0: main).
  --interpreter=on|off     Interpret blocks before compiling (default on).
  --threshold=<k>|never    Runs before a block is compiled (default 1).
  --lockstep=<l>           Compile deterministically, l dispatches per job
                           (default off).
  --regions=on|off         Loop regions (default on).

Exit status: the guest's (0 to 255), 2 for a bad command line or a run
that stops without an exit request, 130 after Ctrl-C with --profile.
";

    #[test]
    fn d89a_the_help_of_u585_full_is_the_signed_off_text() {
        assert_eq!(help::<Full>(), (0, FULL_HELP.to_owned(), Vec::new()));
    }

    #[test]
    fn d89a_the_help_of_u585_cpu_only_is_the_signed_off_text() {
        assert_eq!(help::<CpuOnly>(), (0, CPU_ONLY_HELP.to_owned(), Vec::new()));
        // the default of `--hclk=` the help names
        assert_eq!(RESET_HCLK, Freq::hz(4_000_000).unwrap());
    }

    #[test]
    fn the_full_board_runs_at_the_rcc_clocks_only() {
        assert!(Full::describe(None).is_some());
        assert!(Full::describe(Some((RESET_HCLK, RESET_SYSTICK_REF))).is_none());
    }

    #[test]
    fn the_reset_clocks_are_the_reset_tree() {
        assert_eq!(RESET_SYSTICK_REF.num() * 8, RESET_HCLK.num());
    }
}
