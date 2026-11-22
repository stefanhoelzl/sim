//! The full U585 board of the acceptance boot ([`Full`]).

use sim_board::CortexM33;
use std::fmt;

use sim_cortex_m::CorePort;
use sim_machine::{Bus, Composite, MemoryBlock};
use sim_periph::Freq;
use sim_periph_generic::FixedClock;
use sim_periph_stm32::flash::Flash;
use sim_periph_stm32::gpdma::Gpdma;
use sim_periph_stm32::gpio::{Gpio, Port};
use sim_periph_stm32::icache::Icache;
use sim_periph_stm32::pwr::Pwr;
use sim_periph_stm32::rcc::Rcc;
use sim_periph_stm32::tim::Tim;
use sim_periph_stm32::u585;
use sim_periph_stm32::u585_stubs::dbgmcu::Dbgmcu;
use sim_periph_stm32::u585_stubs::exti::Exti;
use sim_periph_stm32::usart::Usart;

use crate::interconnect::{Matrices, Peripherals};
use crate::stubs_generated::Stubs;
use crate::{
    Assembly, ICACHE_IRQ, LSE, Lines, SysReset, UART4_DMA_REQUESTS, UART4_IRQ, USART1_IRQ,
    USART1_RX_DMA_REQUEST, USART1_TX_DMA_REQUEST, USART3_DMA_REQUESTS, USART3_IRQ, flash_and_pwr,
    gated, gpdma1, gpio, place_rcc, rcc_and_core, timers, usart,
};

/// The U585 board of the acceptance boot (Zephyr `hello_world`).
///
/// Everything [`crate::Bench`] has, and FLASH, ICACHE,
/// PWR, GPIOA..GPIOI, USART3 and UART4, with the EXTI (AHB3) and the DBGMCU (external PPB) as Default Stubs, and a
/// Default Stub for every other SVD peripheral (`stubs`, generated: nonsecure and secure window, reset by the system
/// reset line). Each model sits at its nonsecure SVD window and at its IDAU secure alias (TZEN = 0; the DBGMCU has
/// none), on the peripheral bus that holds it; the core's external PPB interface (`CorePort::Eppb`), which only the
/// core reaches, leads to a bus of its own that holds the DBGMCU.
///
/// Wiring, besides that of `Bench`: every clock is an RCC line (`pwr_hclk`, `gpioX_hclk`, the kernel clocks
/// `usart3_ker_ck` and `uart4_ker_ck`), and a model without an RCC line is off (RCC-054-board-clock-wiring,
/// RCC-111-extra-clock-gating); each model sits behind the RCC's gate of its enable bit
/// (RCC-119-gated-access-answer); the RCC's `gpioX_rst`, `usart3_rst` and `uart4_rst` reset the GPIOs and UARTs
/// (RCC-077-rstr-assert, RCC-089-reset-wiring); the PWR's `dbp` is the RCC's `dbp` (PWR-026-dbp-output,
/// RCC-090-bdcr-dbp-gate); the system reset line resets the core, the RCC, the PWR, the FLASH and the ICACHE, which
/// have no `RSTR` bit. The FLASH and the ICACHE have no clock input, and no enable bit gates the ICACHE. The
/// interrupts are NVIC lines [`ICACHE_IRQ`], [`USART3_IRQ`] and [`UART4_IRQ`], and the DMA requests of USART3 and
/// UART4 are the GPDMA1 handshakes 28/29 and 30/31 (USART-002-interrupt-lines, USART-003-dma-request-inputs). The
/// RCC's `lse` input is a fixed clock of 32.768 kHz
/// (the board's LSE crystal, RCC-071-usartsel-decode; DS13086 r10 Table 83 p.221, RM0456 r7 §11.4.3 p.491). The
/// system reset line also resets the EXTI stub: a system reset sets all registers to their reset values except the
/// `RCC_CSR` reset flags and the backup domain (RM0456 r7 §11.3.2 p.484; `EXTI_RTSR1` resets to 0, §23.6.1 p.926).
/// The DBGMCU stub has no reset input wired: a system reset does not reset it, only a power-on reset does (RM0456 r7
/// §75.12.4 p.3616).
#[derive(Composite, Debug)]
pub struct Full {
    rcc: Rcc,
    core: CortexM33,
    lse: FixedClock,
    flash_regs: Flash,
    icache: Icache,
    pwr: Pwr,
    gpioa: Gpio,
    gpiob: Gpio,
    gpioc: Gpio,
    gpiod: Gpio,
    gpioe: Gpio,
    gpiof: Gpio,
    gpiog: Gpio,
    gpioh: Gpio,
    gpioi: Gpio,
    usart1: Usart,
    usart3: Usart,
    uart4: Usart,
    gpdma1: Gpdma,
    tim2: Tim,
    tim3: Tim,
    tim4: Tim,
    exti: Exti,
    dbgmcu: Dbgmcu,
    stubs: Stubs,
    flash: MemoryBlock,
    sram1_3: MemoryBlock,
    sram4: MemoryBlock,
    matrices: Matrices,
    buses: Peripherals,
    eppb: Bus,
}

impl Full {
    /// The description.
    #[must_use]
    pub fn new() -> Self {
        let (rcc, core) = rcc_and_core();
        let gpdma1 = gpdma1(&rcc, &core);
        let buses = Peripherals::new();
        let (matrices, [flash, sram1_3, sram4]) = Matrices::new(&core, Some(&gpdma1), Some(&buses));
        let on = &buses;
        place_rcc(on, &rcc);
        let lse = FixedClock::builder().freq(LSE).build();
        lse.clock().to(rcc.lse());
        let sys_rst = core.reset.sys_rst();
        let (flash_regs, icache, pwr) = system_models(on, &rcc, (&core, &sys_rst));
        let exti = Exti::default();
        for window in [u585::EXTI, u585::SEC_EXTI] {
            on.output(window).to(&exti);
        }
        sys_rst.clone().to(exti.reset());
        let (eppb, dbgmcu) = external_ppb(&core);
        let stubs = Stubs::new(on, &sys_rst);
        let [p0, p1, p2, p3, p4, p5, p6, p7, p8] = gpios(on, &rcc);
        gated(
            on,
            [u585::GPDMA1, u585::SEC_GPDMA1],
            (&rcc, Rcc::gpdma1_bus),
            &gpdma1,
        );
        let [usart1, usart3, uart4] = usarts(on, &rcc, &core, &gpdma1);
        let [tim2, tim3, tim4] = timers(on, &rcc, &core, &gpdma1);
        Self {
            rcc,
            core,
            lse,
            flash_regs,
            icache,
            pwr,
            gpioa: p0,
            gpiob: p1,
            gpioc: p2,
            gpiod: p3,
            gpioe: p4,
            gpiof: p5,
            gpiog: p6,
            gpioh: p7,
            gpioi: p8,
            usart1,
            usart3,
            uart4,
            gpdma1,
            tim2,
            tim3,
            tim4,
            exti,
            dbgmcu,
            stubs,
            flash,
            sram1_3,
            sram4,
            matrices,
            buses,
            eppb,
        }
    }
}

/// The core's external PPB: a bus of its own on the core's external PPB interface (`CorePort::Eppb`), which only
/// the core reaches, with the DBGMCU stub at its window (RM0456 r7 §75.5 Table 797 p.3520: DBGMCU at 0xE0044000).
fn external_ppb(core: &CortexM33) -> (Bus, Dbgmcu) {
    let eppb = Bus::new();
    eppb.input(core.cpu.port(CorePort::Eppb));
    let dbgmcu = Dbgmcu::default();
    let base = u585::DBGMCU.base.get();
    eppb.output(base..base + u585::DBGMCU.size).to(&dbgmcu);
    (eppb, dbgmcu)
}

/// The generated stubs without their 79 parts: a listing of the machine names them ([`crate::listing`]).
impl fmt::Debug for Stubs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stubs").finish_non_exhaustive()
    }
}

impl Default for Full {
    fn default() -> Self {
        Self::new()
    }
}

impl Assembly for Full {
    const PROGRAM: &'static str = "u585-full";
    const ABOUT: &'static str = "Run firmware on the full STM32U585 board until it exits.";

    fn describe(clocks: Option<(Freq, Freq)>) -> Option<Self> {
        clocks.is_none().then(Self::new)
    }
}

/// GPIOA..GPIOI of [`Full`] ([`gpio`]) with the RCC lines `gpioX_hclk` and `gpioX_rst` and the RCC gates
/// `gpioX_bus`.
fn gpios(on: &Peripherals, rcc: &Rcc) -> [Gpio; 9] {
    let at = (on, rcc);
    [
        gpio(
            (Port::A, [u585::GPIOA, u585::SEC_GPIOA], Rcc::gpioa_bus),
            at,
            (rcc.gpioa_hclk(), rcc.gpioa_rst()),
        ),
        gpio(
            (Port::B, [u585::GPIOB, u585::SEC_GPIOB], Rcc::gpiob_bus),
            at,
            (rcc.gpiob_hclk(), rcc.gpiob_rst()),
        ),
        gpio(
            (Port::C, [u585::GPIOC, u585::SEC_GPIOC], Rcc::gpioc_bus),
            at,
            (rcc.gpioc_hclk(), rcc.gpioc_rst()),
        ),
        gpio(
            (Port::D, [u585::GPIOD, u585::SEC_GPIOD], Rcc::gpiod_bus),
            at,
            (rcc.gpiod_hclk(), rcc.gpiod_rst()),
        ),
        gpio(
            (Port::E, [u585::GPIOE, u585::SEC_GPIOE], Rcc::gpioe_bus),
            at,
            (rcc.gpioe_hclk(), rcc.gpioe_rst()),
        ),
        gpio(
            (Port::F, [u585::GPIOF, u585::SEC_GPIOF], Rcc::gpiof_bus),
            at,
            (rcc.gpiof_hclk(), rcc.gpiof_rst()),
        ),
        gpio(
            (Port::G, [u585::GPIOG, u585::SEC_GPIOG], Rcc::gpiog_bus),
            at,
            (rcc.gpiog_hclk(), rcc.gpiog_rst()),
        ),
        gpio(
            (Port::H, [u585::GPIOH, u585::SEC_GPIOH], Rcc::gpioh_bus),
            at,
            (rcc.gpioh_hclk(), rcc.gpioh_rst()),
        ),
        gpio(
            (Port::I, [u585::GPIOI, u585::SEC_GPIOI], Rcc::gpioi_bus),
            at,
            (rcc.gpioi_hclk(), rcc.gpioi_rst()),
        ),
    ]
}

/// USART1, USART3 and UART4 of [`Full`] ([`usart`]) with their RCC lines and gates, interrupts and DMA requests.
fn usarts(on: &Peripherals, rcc: &Rcc, core: &CortexM33, gpdma1: &Gpdma) -> [Usart; 3] {
    let at = (on, rcc);
    [
        usart(
            (
                Usart::usart().build(),
                [u585::USART1, u585::SEC_USART1],
                Rcc::usart1_bus,
            ),
            at,
            Lines {
                irq: USART1_IRQ,
                dma: (USART1_RX_DMA_REQUEST, USART1_TX_DMA_REQUEST),
            },
            (rcc.usart1_ker_ck(), rcc.usart1_rst()),
            (core, gpdma1),
        ),
        usart(
            (
                Usart::usart().build(),
                [u585::USART3, u585::SEC_USART3],
                Rcc::usart3_bus,
            ),
            at,
            Lines {
                irq: USART3_IRQ,
                dma: USART3_DMA_REQUESTS,
            },
            (rcc.usart3_ker_ck(), rcc.usart3_rst()),
            (core, gpdma1),
        ),
        usart(
            (
                Usart::uart().build(),
                [u585::UART4, u585::SEC_UART4],
                Rcc::uart4_bus,
            ),
            at,
            Lines {
                irq: UART4_IRQ,
                dma: UART4_DMA_REQUESTS,
            },
            (rcc.uart4_ker_ck(), rcc.uart4_rst()),
            (core, gpdma1),
        ),
    ]
}

/// The FLASH registers, the ICACHE and the PWR of [`Full`] at their SVD windows and secure aliases: the system reset
/// line `sys_rst` resets the three (none has an `RSTR` bit), the ICACHE interrupt is NVIC line [`ICACHE_IRQ`], the
/// PWR's bus clock is the RCC's `pwr_hclk` and its `dbp` output is the RCC's `dbp` input (PWR-003-bus-clock-gate,
/// PWR-026-dbp-output, RCC-090-bdcr-dbp-gate). No enable bit gates the ICACHE.
fn system_models(
    on: &Peripherals,
    rcc: &Rcc,
    (core, sys_rst): (&CortexM33, &SysReset),
) -> (Flash, Icache, Pwr) {
    let (flash, pwr) = flash_and_pwr(
        on,
        (rcc, sys_rst),
        [Some(u585::SEC_FLASH), Some(u585::SEC_PWR)],
    );
    pwr.dbp().to(rcc.dbp());
    let icache = Icache::default();
    for window in [u585::ICACHE, u585::SEC_ICACHE] {
        on.output(window).to(&icache);
    }
    sys_rst.clone().to(icache.reset());
    icache.irq().to(core.cpu.irq(ICACHE_IRQ));
    (flash, icache, pwr)
}
