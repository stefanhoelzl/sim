//! The bench machine: the CPU-only machine plus the bench peripherals, among the peripheral windows of a real chip.
//! Every benchmark runs on it, in the benchmark tests, in `./x bench`, and in `./x bench-reference`
//! (specs/architecture/benchmarks.md, "The benchmark firmware").
//!
//! # The description
//! 66 windows, sorted by base: the CPU-only machine's flash and SRAM, whose models and bytes it reuses; 46 dummy
//! windows laid out as the STM32U585's nonsecure peripherals in the 16 MB at `0x4000_0000` (APB1, APB2, and AHB1;
//! RM0456 Rev 7 §2.3.2 Table 6, the SVD's windows); and the 18 bench peripherals from `0x4040_0000`, a slot of 4 KB
//! each, with their models and the 47 connections between them and into the core (specs/architecture/bench-board.md,
//! "Concepts"). The last is port A of the bench GPIO, whose pins carry the UARTs' lines and a keyboard's; its window is
//! its six registers alone. A dummy is an [`Absent`] window of its size, which answers every access with a bus fault;
//! an address in no window is the route's bus fault.
//!
//! The dummies make an access to a bench peripheral find its route through a crowded 16 MB, as on a real chip, so the
//! route costs every benchmark what it would cost firmware; the CPU-only machine's two windows hid that cost. The
//! CPU-only machine stays the chip of the unit tests of the core and of the loader (specs/architecture/benchmarks.md,
//! "Decisions").
//!
//! The state is the chip's: `BenchMachine`'s equality holds the peripherals, so a run split into
//! slices compares them with the whole run (specs/architecture/benchmarks.md, "The checks"). The core runs on the bench
//! machine's 160 MHz clock input in every kernel; no connection reaches it. The board's ten lines are the core's
//! interrupts 100 to 109, of 110.
//!
//! # The nets
//! The machine is a board ([`sim::memory::Board`]): the chip, two nets that join its pins, and a
//! [`Keyboard`] behind 11 more.
//!
//! ```text
//!  UART0 TX ──► PA0 ──► net "serial0" ──► PA3 ──► UART1 RX
//!  UART0 RX ◄── PA2 ◄── net "serial1" ◄── PA1 ◄── UART1 TX
//!
//!  PA4 to PA7  ──► nets "row0" to "row3" ───────────► keyboard
//!  PA14        ──► net "play" ──────────────────────► keyboard
//!  PA8 to PA13 ◄── nets "column0" to "column5" ◄───── keyboard
//! ```
//!
//! # A target per peripheral
//! Each bench peripheral is a [`MemoryView`] with a target of its own at its slot, so no access decodes its peripheral
//! from the offset. A target that took the window's offset and decoded it kept that decode on every access's path, and
//! pushes on the word writes (specs/planned/memory-access/route.md at `53b89502d`, "The bench machine"). A connection,
//! too, names the models of its ends by target base, and a slot of the agenda belongs to one model. `Chip::MODELS`
//! holds the four timers, the converter, the two `BenchFifo`s, the three `BenchCounter`s, and the two UARTs, and
//! `Chip::MASTERS` `BenchDma`; `CLK` and the GPIO act only in callbacks and reactions, and `BenchFlag` and the
//! `BenchPort`s only in callbacks, so they have no slot of the agenda. An empty slot of the window holds no target, so
//! the route answers a bus fault there, as the C model's `BENCH_BOARD_UNMAPPED`.
//!
//! [`MemoryView`]: sim::memory::MemoryView
//!
//! # Tests
//! - **The bench machine:** `tests/unit/main.rs` reaches the peripherals through the chip's path (a word answers, a
//!   halfword and an empty slot fault) and checks that each of the 46 dummy windows refuses both ways while the 18
//!   bench peripherals answer; `test_routes!` checks every window's route.
//! - **The path:** translated code reaches a peripheral through the access helper, which returns to the code: an access
//!   to a bench peripheral ends no block. `tests/unit/path.rs` shows it: a loop of `BenchCounter.UP` reads gives each
//!   access's bench cycle and enters its translated block as often as the same loop over an SRAM word.
//!
//! # Decisions
//! - A target per peripheral among the U585's dummy windows. Why: an access then takes a real chip's route, and no
//!   access decodes its peripheral.
//! - The models live in `sim-model-bench` and use only `sim`'s API. Why: a model inside the core's crate could reach
//!   the core; the crate shows the layer rule in code before the STM32U585's peripherals.

use core::marker::PhantomData;

use sim::memory::{
    self, Access, BusFault, Chip, Connection, Consumer, Counted, Interceptor, LineOf, Master,
    Model, ModelId, NetOf, OnChip, PadOf, Producer, Shape, Target, View,
};
use sim::signal::{
    Change, Digital, Input, MicroVolts, Net, Outputs, PadInput, PadOutput, PinOutputs, Pull,
};
use sim::time::{Freq, Instant, SimDuration};
use sim_arch_armv8m::Fpu;
use sim_model_cortex_m::{CortexMChip, Line, Lines};

use crate::board::{
    ADC, BENCH_PERIPHERALS, BenchCounter, BenchDma, BenchFlag, BenchPort, Board, BoardEvents, CLK,
    COUNTER, ClockBlock, Converter, DMA, DmaEvents, FIFO, FILLED_SLOTS, FLAG, FifoEnd, PORT, PORTA,
    TIM, Timer, UART, Uart, clock_block, counter, dma, fifo, timer,
};
use crate::cpu_only::{CpuOnly, FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};
use crate::gpio::{ENTERING, Gpio, PINS, Port};
use crate::keyboard::{KeyChange, Keyboard};
use crate::memory::{Absent, Flash, Ram};

/// The bench machine, a board: the chip, the two nets that join its pins, and the keyboard with its nets.
///
/// ```
/// use sim_model_bench::BenchMachine;
/// use sim::memory::{Bus, Chip};
/// use sim::time::Freq;
/// use sim_model_bench::cpu_only::{TestMachine, machine};
///
/// let bases: Vec<u32> = BenchMachine::TARGETS.iter().map(|t| t.base).collect();
/// assert_eq!(bases[..2], [0x0800_0000, 0x2000_0000]);
/// let bus = Bus::<BenchMachine>::new(BenchMachine::reset(Freq::from_hz(160_000_000)?));
/// assert!(bus.view(0x2000_0000).expect("SRAM has a view").iter().all(|&b| b == 0));
/// // An ELF file builds the machine as it builds the CPU-only one.
/// assert!(machine::<BenchMachine>(&[]).is_err());
/// # Ok::<(), sim::time::FreqOutOfRange>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchMachine {
    pub(crate) chip: BenchChip,
    /// From `UART0` to `UART1`, and back.
    nets: [Net<2>; 2],
    keyboard: Keyboard,
    /// What the keyboard reads: its rows, then play.
    scanned: [Net<1>; 5],
    /// The keyboard's columns, which the board pulls down.
    columns: [Net<2>; 6],
}

/// The bench machine's chip: the CPU-only machine's flash and SRAM, the core's lines, and the bench peripherals, with
/// port A of the bench GPIO.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchChip {
    memories: CpuOnly,
    /// The core's interrupt lines, about 100 KB: on the heap, since an unoptimized build copies a machine that is moved
    /// through a test's stack.
    lines: Box<Lines>,
    pub(crate) board: Board,
    gpio: Gpio,
}

/// The supply of the pins' pads, and their threshold.
const VDD: MicroVolts = MicroVolts::from_mv(3_300);
const THRESHOLD: MicroVolts = MicroVolts::from_mv(1_650);

/// The nonsecure peripheral windows of the STM32U585 in the 16 MB at `0x4000_0000`, each a dummy of its size (SVD
/// STM32U585, RM0456 Rev 7 §2.3.2 Table 6): APB1 from TIM2, APB2 from TIM1, and AHB1 from GPDMA1 to `GTZC1_MPCBB3`.
const U585: [Target<BenchChip>; 46] = [
    Target {
        base: 0x4000_0000,
        ..Dummy::<0x400>::TARGET
    }, // TIM2
    Target {
        base: 0x4000_0400,
        ..Dummy::<0x400>::TARGET
    }, // TIM3
    Target {
        base: 0x4000_0800,
        ..Dummy::<0x400>::TARGET
    }, // TIM4
    Target {
        base: 0x4000_0C00,
        ..Dummy::<0x400>::TARGET
    }, // TIM5
    Target {
        base: 0x4000_1000,
        ..Dummy::<0x400>::TARGET
    }, // TIM6
    Target {
        base: 0x4000_1400,
        ..Dummy::<0x400>::TARGET
    }, // TIM7
    Target {
        base: 0x4000_2C00,
        ..Dummy::<0x400>::TARGET
    }, // WWDG
    Target {
        base: 0x4000_3000,
        ..Dummy::<0x400>::TARGET
    }, // IWDG
    Target {
        base: 0x4000_3800,
        ..Dummy::<0x400>::TARGET
    }, // SPI2
    Target {
        base: 0x4000_4400,
        ..Dummy::<0x400>::TARGET
    }, // USART2
    Target {
        base: 0x4000_4800,
        ..Dummy::<0x400>::TARGET
    }, // USART3
    Target {
        base: 0x4000_4C00,
        ..Dummy::<0x400>::TARGET
    }, // UART4
    Target {
        base: 0x4000_5000,
        ..Dummy::<0x400>::TARGET
    }, // UART5
    Target {
        base: 0x4000_5400,
        ..Dummy::<0x400>::TARGET
    }, // I2C1
    Target {
        base: 0x4000_5800,
        ..Dummy::<0x400>::TARGET
    }, // I2C2
    Target {
        base: 0x4000_6000,
        ..Dummy::<0x400>::TARGET
    }, // CRS
    Target {
        base: 0x4000_8400,
        ..Dummy::<0x400>::TARGET
    }, // I2C4
    Target {
        base: 0x4000_9400,
        ..Dummy::<0x400>::TARGET
    }, // LPTIM2
    Target {
        base: 0x4000_A400,
        ..Dummy::<0x400>::TARGET
    }, // FDCAN1
    Target {
        base: 0x4000_AC00,
        ..Dummy::<0x400>::TARGET
    }, // FDCAN1_RAM
    Target {
        base: 0x4000_DC00,
        ..Dummy::<0x400>::TARGET
    }, // UCPD1
    Target {
        base: 0x4001_2C00,
        ..Dummy::<0x400>::TARGET
    }, // TIM1
    Target {
        base: 0x4001_3000,
        ..Dummy::<0x400>::TARGET
    }, // SPI1
    Target {
        base: 0x4001_3400,
        ..Dummy::<0x400>::TARGET
    }, // TIM8
    Target {
        base: 0x4001_3800,
        ..Dummy::<0x400>::TARGET
    }, // USART1
    Target {
        base: 0x4001_4000,
        ..Dummy::<0x400>::TARGET
    }, // TIM15
    Target {
        base: 0x4001_4400,
        ..Dummy::<0x400>::TARGET
    }, // TIM16
    Target {
        base: 0x4001_4800,
        ..Dummy::<0x400>::TARGET
    }, // TIM17
    Target {
        base: 0x4001_5400,
        ..Dummy::<0x400>::TARGET
    }, // SAI1
    Target {
        base: 0x4001_5800,
        ..Dummy::<0x400>::TARGET
    }, // SAI2
    Target {
        base: 0x4002_0000,
        ..Dummy::<0x1000>::TARGET
    }, // GPDMA1
    Target {
        base: 0x4002_1000,
        ..Dummy::<0x400>::TARGET
    }, // CORDIC
    Target {
        base: 0x4002_1400,
        ..Dummy::<0x400>::TARGET
    }, // FMAC
    Target {
        base: 0x4002_2000,
        ..Dummy::<0x400>::TARGET
    }, // FLASH
    Target {
        base: 0x4002_3000,
        ..Dummy::<0x400>::TARGET
    }, // CRC
    Target {
        base: 0x4002_4000,
        ..Dummy::<0x400>::TARGET
    }, // TSC
    Target {
        base: 0x4002_5000,
        ..Dummy::<0x1000>::TARGET
    }, // MDF1
    Target {
        base: 0x4002_6000,
        ..Dummy::<0x1000>::TARGET
    }, // RAMCFG
    Target {
        base: 0x4002_B000,
        ..Dummy::<0xC00>::TARGET
    }, // DMA2D
    Target {
        base: 0x4003_0400,
        ..Dummy::<0x400>::TARGET
    }, // ICACHE
    Target {
        base: 0x4003_1400,
        ..Dummy::<0x400>::TARGET
    }, // DCACHE
    Target {
        base: 0x4003_2400,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_TZSC
    Target {
        base: 0x4003_2800,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_TZIC
    Target {
        base: 0x4003_2C00,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_MPCBB1
    Target {
        base: 0x4003_3000,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_MPCBB2
    Target {
        base: 0x4003_3400,
        ..Dummy::<0x400>::TARGET
    }, // GTZC1_MPCBB3
];

/// The dummy window of `N` bytes at 0, which the description moves to its base: an absent model, every access a bus
/// fault. A constant, which only the compiler evaluates.
struct Dummy<const N: u32>;

impl<const N: u32> Dummy<N> {
    const TARGET: Target<BenchChip> = Target {
        base: 0,
        shape: Shape::of::<Absent<N>>(),
        read: |_, view, access| sim::memory::read(&mut Absent::<N>, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Absent::<N>, view, access, value),
    };
}

/// The bases of the timers' targets.
const TIM_BASE: [u32; 4] = [
    BENCH_PERIPHERALS + TIM[0],
    BENCH_PERIPHERALS + TIM[1],
    BENCH_PERIPHERALS + TIM[2],
    BENCH_PERIPHERALS + TIM[3],
];

/// The converter's base and the clock block's.
const ADC_BASE: u32 = BENCH_PERIPHERALS + ADC;
const CLK_BASE: u32 = BENCH_PERIPHERALS + CLK;

/// The bases of the counters, of the `BenchFifo`s, and of `BenchDma`.
const COUNTER_BASE: [u32; 3] = [
    BENCH_PERIPHERALS + COUNTER[0],
    BENCH_PERIPHERALS + COUNTER[1],
    BENCH_PERIPHERALS + COUNTER[2],
];
const FIFO_BASE: [u32; 2] = [BENCH_PERIPHERALS + FIFO[0], BENCH_PERIPHERALS + FIFO[1]];
const DMA_BASE: u32 = BENCH_PERIPHERALS + DMA;

/// The bases of the UARTs, and of port A.
const UART_BASE: [u32; 2] = [BENCH_PERIPHERALS + UART[0], BENCH_PERIPHERALS + UART[1]];
const PORTA_BASE: u32 = BENCH_PERIPHERALS + PORTA;

/// The timer `N`'s target: one callback range over its 4 KB, its functions the timer's view. A constant, which only
/// the compiler evaluates.
struct TimerTarget<const N: usize>;

impl<const N: usize> TimerTarget<N> {
    const TARGET: Target<BenchChip> = Target {
        base: TIM_BASE[N],
        shape: Shape::of::<Timer>(),
        read: |m, view, access| sim::memory::read(&mut m.board.tim[N], view, access),
        write: |m, view, access, value| {
            sim::memory::write(&mut m.board.tim[N], view, access, value)
        },
    };

    /// The bases of the timer's model: a constant of its own, since `&[TIM_BASE[N]]` in the call is no `'static` one.
    const BASES: &'static [u32] = &[TIM_BASE[N]];
    /// The timer's model: its slot, and its wake-up.
    const MODEL: Model<BenchChip> =
        Model::at(Self::BASES, |m, view, at| m.board.tim[N].wake(view, at));

    /// The count that a read of the timer's `CNT` asks: its source's edges.
    const COUNT: Counted<BenchChip> = Counted {
        target: TIM_BASE[N],
        edges: |m| m.board.tim[N].edges(),
    };
}

/// The `BenchPort` `N`'s target. A constant, which only the compiler evaluates.
struct PortTarget<const N: usize>;

impl<const N: usize> PortTarget<N> {
    const TARGET: Target<BenchChip> = Target {
        base: BENCH_PERIPHERALS + PORT[N],
        shape: Shape::of::<BenchPort>(),
        read: |m, view, access| sim::memory::read(&mut m.board.port[N], view, access),
        write: |m, view, access, value| {
            sim::memory::write(&mut m.board.port[N], view, access, value)
        },
    };
}

/// The `BenchCounter` `N`'s target, its slot, and the count that its callbacks ask. Constants, which only the compiler
/// evaluates.
struct CounterTarget<const N: usize>;

impl<const N: usize> CounterTarget<N> {
    const TARGET: Target<BenchChip> = Target {
        base: COUNTER_BASE[N],
        shape: Shape::of::<BenchCounter>(),
        read: read_counter::<N>,
        write: |m, view, access, value| {
            sim::memory::write(&mut m.board.counter[N], view, access, value)
        },
    };

    /// The bases of the counter's model: a constant of its own, since `&[COUNTER_BASE[N]]` in the call is no `'static`
    /// one.
    const BASES: &'static [u32] = &[COUNTER_BASE[N]];
    const MODEL: Model<BenchChip> =
        Model::at(Self::BASES, |m, view, at| m.board.counter[N].wake(view, at));

    const COUNT: Counted<BenchChip> = Counted {
        target: COUNTER_BASE[N],
        edges: |m| m.board.counter[N].edges(),
    };
}

/// The `BenchFifo` `N`'s target and its slot: an end of the one model of both. Constants, which only the compiler
/// evaluates.
struct FifoTarget<const N: usize>;

impl<const N: usize> FifoTarget<N> {
    const TARGET: Target<BenchChip> = Target {
        base: FIFO_BASE[N],
        shape: Shape::of::<FifoEnd<'_, N>>(),
        read: |m, view, access| {
            sim::memory::read(&mut FifoEnd::<N>(&mut m.board.fifo), view, access)
        },
        write: |m, view, access, value| {
            sim::memory::write(&mut FifoEnd::<N>(&mut m.board.fifo), view, access, value)
        },
    };

    /// The bases of the end's model: a constant of its own, since `&[FIFO_BASE[N]]` in the call is no `'static` one.
    const BASES: &'static [u32] = &[FIFO_BASE[N]];
    const MODEL: Model<BenchChip> =
        Model::at(Self::BASES, |m, view, at| m.board.fifo.wake(N, view, at));
}

/// The UART `N`'s target, and its model, as a timer's.
struct UartTarget<const N: usize>;

impl<const N: usize> UartTarget<N> {
    const TARGET: Target<BenchChip> = Target {
        base: UART_BASE[N],
        shape: Shape::of::<Uart>(),
        read: |m, view, access| sim::memory::read(&mut m.board.uart[N], view, access),
        write: |m, view, access, value| {
            sim::memory::write(&mut m.board.uart[N], view, access, value)
        },
    };

    const BASES: &'static [u32] = &[UART_BASE[N]];
    const MODEL: Model<BenchChip> =
        Model::at(Self::BASES, |m, view, at| m.board.uart[N].wake(view, at));
}

/// The read of `BenchFlag`'s target, built into each access.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as a closure, the compiler calls it, a frame in the word reads (membench-registers-status +30.8 %, ./x bench)"
)]
fn read_flag(m: &mut BenchChip, view: &mut View<'_>, access: Access) -> Result<u32, BusFault> {
    sim::memory::read(&mut m.board.flag, view, access)
}

/// The write of `BenchFlag`'s target, as [`read_flag`]'s.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as read_flag's, in the word writes (membench-registers-status +9.6 %, ./x bench)"
)]
fn write_flag(
    m: &mut BenchChip,
    view: &mut View<'_>,
    access: Access,
    value: u32,
) -> Result<(), BusFault> {
    sim::memory::write(&mut m.board.flag, view, access, value)
}

/// The read of the `BenchCounter` `N`'s target, as [`read_flag`]'s.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as read_flag's (membench-registers-timebase +33.9 %, ./x bench)"
)]
fn read_counter<const N: usize>(
    m: &mut BenchChip,
    view: &mut View<'_>,
    access: Access,
) -> Result<u32, BusFault> {
    sim::memory::read(&mut m.board.counter[N], view, access)
}

/// The bench peripherals' targets, sorted by base.
const BOARD: [Target<BenchChip>; FILLED_SLOTS as usize] = [
    Target {
        base: BENCH_PERIPHERALS + FLAG,
        shape: Shape::of::<BenchFlag>(),
        read: read_flag,
        write: write_flag,
    },
    CounterTarget::<0>::TARGET,
    FifoTarget::<0>::TARGET,
    PortTarget::<0>::TARGET,
    PortTarget::<1>::TARGET,
    TimerTarget::<0>::TARGET,
    TimerTarget::<1>::TARGET,
    TimerTarget::<2>::TARGET,
    TimerTarget::<3>::TARGET,
    Target {
        base: ADC_BASE,
        shape: Shape::of::<Converter>(),
        read: |m, view, access| sim::memory::read(&mut m.board.adc, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.board.adc, view, access, value),
    },
    Target {
        base: CLK_BASE,
        shape: Shape::of::<ClockBlock>(),
        read: |m, view, access| sim::memory::read(&mut m.board.clk, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.board.clk, view, access, value),
    },
    Target {
        base: DMA_BASE,
        shape: Shape::of::<BenchDma>(),
        read: |m, view, access| sim::memory::read(&mut m.board.dma, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.board.dma, view, access, value),
    },
    FifoTarget::<1>::TARGET,
    CounterTarget::<1>::TARGET,
    CounterTarget::<2>::TARGET,
    UartTarget::<0>::TARGET,
    UartTarget::<1>::TARGET,
    Target {
        base: PORTA_BASE,
        shape: Shape::of::<Port<'_, 0>>(),
        read: |m, view, access| sim::memory::read(&mut Port::<0>(&mut m.gpio), view, access),
        write: |m, view, access, value| {
            sim::memory::write(&mut Port::<0>(&mut m.gpio), view, access, value)
        },
    },
];

/// The description, sorted by base: the flash, the SRAM, the dummies, and the bench peripherals.
const DESCRIPTION: [Target<BenchChip>; 2 + U585.len() + BOARD.len()] = {
    let mut targets = [Dummy::<0x400>::TARGET; 2 + U585.len() + BOARD.len()];
    targets[0] = Target {
        base: FLASH,
        shape: Shape::of::<Flash<FLASH_SIZE>>(),
        read: |m: &mut BenchChip, view, access| {
            sim::memory::read(&mut m.memories.flash, view, access)
        },
        write: |m: &mut BenchChip, view, access, value| {
            sim::memory::write(&mut m.memories.flash, view, access, value)
        },
    };
    targets[1] = Target {
        base: SRAM,
        shape: Shape::of::<Ram<SRAM_SIZE>>(),
        read: |m: &mut BenchChip, view, access| {
            sim::memory::read(&mut m.memories.sram, view, access)
        },
        write: |m: &mut BenchChip, view, access, value| {
            sim::memory::write(&mut m.memories.sram, view, access, value)
        },
    };
    let mut k = 0;
    while k < U585.len() {
        targets[2 + k] = U585[k];
        k += 1;
    }
    let mut k = 0;
    while k < BOARD.len() {
        targets[2 + U585.len() + k] = BOARD[k];
        k += 1;
    }
    targets
};

/// The memories of the description, its first two targets, each its base and its size: what `BenchDma` reaches beside
/// the registers of the window.
pub(crate) const MEMORIES: [(u32, u32); 2] = {
    let [flash, sram, ..] = &DESCRIPTION;
    [
        (flash.base, flash.shape.size()),
        (sram.base, sram.shape.size()),
    ]
};

/// The outputs of `TIMn`.
struct Tim<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Producer<C> for Tim<N> {
    type Outputs = Outputs<Digital, 4>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N]));
    const OUTPUTS: fn(&mut BenchChip) -> &mut Self::Outputs = |m| &mut m.board.tim[N].outs;
}

/// The outputs of the clock block.
struct Clk;

impl<C: Chip<State = BenchChip>> Producer<C> for Clk {
    type Outputs = Outputs<Digital, 5>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(CLK_BASE));
    const OUTPUTS: fn(&mut BenchChip) -> &mut Self::Outputs = |m| &mut m.board.clk.outs;
}

/// The outputs of the `BenchCounter` `N`.
struct Counter<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Producer<C> for Counter<N> {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(COUNTER_BASE[N]));
    const OUTPUTS: fn(&mut BenchChip) -> &mut Self::Outputs = |m| &mut m.board.counter[N].outs;
}

/// The outputs of the `BenchFifo` `N`, an end of the one model of both.
struct Fifo<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Producer<C> for Fifo<N> {
    type Outputs = Outputs<Digital, 4>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(FIFO_BASE[N]));
    const OUTPUTS: fn(&mut BenchChip) -> &mut Self::Outputs = |m| &mut m.board.fifo.ends[N].outs;
}

/// The outputs of `BenchDma`.
struct Dma;

impl<C: Chip<State = BenchChip>> Producer<C> for Dma {
    type Outputs = Outputs<Digital, { dma::LINES }>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const OUTPUTS: fn(&mut BenchChip) -> &mut Self::Outputs = |m| &mut m.board.dma.outs;
}

/// `TIMn`'s update into `TIMn+1`'s trigger: with `EN` and `TRGEN`, a start.
struct Trigger<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Trigger<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N + 1]));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.tim[N + 1].trigger;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.tim[N + 1].on_trigger(view, change);
}

/// `TIMn`'s output into `TIMn+1`'s edge: with `CAPSEL` 2, a capture.
struct Edge<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Edge<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N + 1]));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.tim[N + 1].edge;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.board.tim[N + 1].on_edge(change);
}

/// `TIMn`'s update on the bus clock into the clock block: the overrun check.
struct BusUpdate<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for BusUpdate<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(CLK_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.clk.bus_updates[N];
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.board.clk.on_bus_update(change);
}

/// `TIM0`'s update into the converter: in mode 1, a conversion.
struct AdcTrigger;

impl<C: Chip<State = BenchChip>> Consumer<C> for AdcTrigger {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ADC_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.adc.trigger;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.adc.on_trigger(view, change);
}

/// `TIM0`'s start into the converter: the instant mode 1's input is timed from; no reaction, the input holds it.
struct AdcOrigin;

impl<C: Chip<State = BenchChip>> Consumer<C> for AdcOrigin {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ADC_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.adc.origin;
}

/// `TIM3`'s update into the clock block: a pending write's switch.
struct Switch;

impl<C: Chip<State = BenchChip>> Consumer<C> for Switch {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(CLK_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.clk.switch;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.board.clk.on_switch(change);
}

/// The bus clock into `TIMn`: on `CKSEL` 3, the edges after a switch on the new clock.
struct BusClock<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for BusClock<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N]));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.tim[N].bus;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.tim[N].on_bus(view, change);
}

/// `ENR`'s bit into `TIMn`'s gate; no reaction, the timer's callbacks read the input.
struct Gate<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Gate<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N]));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.tim[N].gate;
}

/// A counter's reload into `BenchDma`: a request.
struct Wrap<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Wrap<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.dma.wraps[N];
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.dma.on_wrap(N, view, change);
}

/// Whether a channel of `BenchDma` listens, into the counter: the reloads are events, or not.
struct Listens<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Listens<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(COUNTER_BASE[N]));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.counter[N].listened;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.counter[N].on_listened(view, change.at);
}

/// A `BenchFifo`'s "holds an item" into `BenchDma`: a request.
struct Item<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Item<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.dma.levels[N];
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.dma.on_level(N, view, change);
}

/// Its "has a free place" into `BenchDma`: a request.
struct Place<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Place<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.dma.levels[2 + N];
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.dma.on_level(2 + N, view, change);
}

/// An item sent into the wire's other end: that end's slot, set anew.
struct Sent<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Sent<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(FIFO_BASE[1 - N]));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> =
        |m| &mut m.board.fifo.ends[1 - N].sent_to;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.fifo.wake(1 - N, view, change.at);
}

/// `UARTn`'s transmit line.
struct Tx<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Producer<C> for Tx<N> {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(UART_BASE[N]));
    const OUTPUTS: fn(&mut BenchChip) -> &mut Self::Outputs = |m| &mut m.board.uart[N].outs;
}

/// The GPIO's outputs: the signals that enter the chip by a pin, `UARTn`'s receive line as signal `n`, and the pads.
struct Pins;

impl<C: Chip<State = BenchChip>> Producer<C> for Pins {
    type Outputs = PinOutputs<ENTERING, PINS>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORTA_BASE));
    const OUTPUTS: fn(&mut BenchChip) -> &mut Self::Outputs = |m| m.gpio.outputs();
}

/// `UARTn`'s transmit line into the GPIO, as the signal `n` that leaves the chip by a pin.
struct Leaves<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Leaves<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORTA_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| m.gpio.signal(N);
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.gpio.on_signal(N, change.at);
}

/// `UARTn`'s receive line.
struct Rx<const N: usize>;

impl<C: Chip<State = BenchChip>, const N: usize> Consumer<C> for Rx<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(UART_BASE[N]));
    const INPUT: fn(&mut BenchChip) -> &mut Input<Digital> = |m| &mut m.board.uart[N].rx;
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.uart[N].on_rx(view, change.at);
}

/// What the pin `P` of port A reads from its net.
struct Pin<const P: usize>;

impl<C: Chip<State = BenchChip>, const P: usize> Consumer<C> for Pin<P> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Target(PORTA_BASE));
    const INPUT: fn(&mut BenchChip) -> &mut Input<PadInput> = |m| m.gpio.pin(P);
    const REACTION: fn(&mut BenchChip, &mut View<'_>, Change<PadInput>) =
        |m, _, _| m.gpio.on_pin(P);
}

/// The interrupt of the board's line 0. The lines 0 to 8 are `BenchDma`'s channels and its 2D unit, line 9 is the idle
/// event of `BenchFifo` 1.
const FIRST_LINE: u16 = 100;

/// The connections of a chip of the bench machine's chip's state: the 47, in the order of their producers' bases
/// (specs/architecture/bench-board.md, "The connections").
struct Wiring<C>(PhantomData<C>);

impl<C: CortexMChip<State = BenchChip>> Wiring<C> {
    const ALL: [Connection<C>; 47] = [
        Connection::of::<Counter<0>, { counter::WRAP }, Wrap<0>>(),
        Connection::of::<Fifo<0>, { fifo::ITEM }, Item<0>>(),
        Connection::of::<Fifo<0>, { fifo::PLACE }, Place<0>>(),
        Connection::of::<Fifo<0>, { fifo::SENDS }, Sent<0>>(),
        Connection::of::<Tim<0>, { timer::UPDATE }, Trigger<0>>(),
        Connection::of::<Tim<0>, { timer::UPDATE }, AdcTrigger>(),
        Connection::of::<Tim<0>, { timer::START }, AdcOrigin>(),
        Connection::of::<Tim<0>, { timer::OUTPUT }, Edge<0>>(),
        Connection::of::<Tim<0>, { timer::BUS_UPDATE }, BusUpdate<0>>(),
        Connection::of::<Tim<1>, { timer::UPDATE }, Trigger<1>>(),
        Connection::of::<Tim<1>, { timer::OUTPUT }, Edge<1>>(),
        Connection::of::<Tim<1>, { timer::BUS_UPDATE }, BusUpdate<1>>(),
        Connection::of::<Tim<2>, { timer::UPDATE }, Trigger<2>>(),
        Connection::of::<Tim<2>, { timer::OUTPUT }, Edge<2>>(),
        Connection::of::<Tim<2>, { timer::BUS_UPDATE }, BusUpdate<2>>(),
        Connection::of::<Tim<3>, { timer::BUS_UPDATE }, BusUpdate<3>>(),
        Connection::of::<Tim<3>, { timer::UPDATE }, Switch>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<0>>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<1>>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<2>>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<3>>(),
        Connection::of::<Clk, { clock_block::ENR0 }, Gate<0>>(),
        Connection::of::<Clk, { clock_block::ENR0 + 1 }, Gate<1>>(),
        Connection::of::<Clk, { clock_block::ENR0 + 2 }, Gate<2>>(),
        Connection::of::<Clk, { clock_block::ENR0 + 3 }, Gate<3>>(),
        Connection::of::<Dma, { dma::LINE0 }, Line<{ FIRST_LINE }>>(),
        Connection::of::<Dma, { dma::LINE0 + 1 }, Line<{ FIRST_LINE + 1 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 2 }, Line<{ FIRST_LINE + 2 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 3 }, Line<{ FIRST_LINE + 3 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 4 }, Line<{ FIRST_LINE + 4 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 5 }, Line<{ FIRST_LINE + 5 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 6 }, Line<{ FIRST_LINE + 6 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 7 }, Line<{ FIRST_LINE + 7 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 8 }, Line<{ FIRST_LINE + 8 }>>(),
        Connection::of::<Dma, { dma::LISTENS }, Listens<0>>(),
        Connection::of::<Dma, { dma::LISTENS + 1 }, Listens<1>>(),
        Connection::of::<Dma, { dma::LISTENS + 2 }, Listens<2>>(),
        Connection::of::<Fifo<1>, { fifo::ITEM }, Item<1>>(),
        Connection::of::<Fifo<1>, { fifo::PLACE }, Place<1>>(),
        Connection::of::<Fifo<1>, { fifo::SENDS }, Sent<1>>(),
        Connection::of::<Fifo<1>, { fifo::IDLE_LINE }, Line<{ FIRST_LINE + 9 }>>(),
        Connection::of::<Counter<1>, { counter::WRAP }, Wrap<1>>(),
        Connection::of::<Counter<2>, { counter::WRAP }, Wrap<2>>(),
        Connection::of::<Tx<0>, 0, Leaves<0>>(),
        Connection::of::<Tx<1>, 0, Leaves<1>>(),
        Connection::of::<Pins, 0, Rx<0>>(),
        Connection::of::<Pins, 1, Rx<1>>(),
    ];
}

/// The models with a slot: the four timers, the converter, the `BenchFifo`s, the counters, and the UARTs; the clock
/// block and the port act only in callbacks and reactions.
const MODELS: [Model<BenchChip>; 12] = [
    TimerTarget::<0>::MODEL,
    TimerTarget::<1>::MODEL,
    TimerTarget::<2>::MODEL,
    TimerTarget::<3>::MODEL,
    Model::at(&[ADC_BASE], |m, view, at| m.board.adc.wake(view, at)),
    FifoTarget::<0>::MODEL,
    FifoTarget::<1>::MODEL,
    CounterTarget::<0>::MODEL,
    CounterTarget::<1>::MODEL,
    CounterTarget::<2>::MODEL,
    UartTarget::<0>::MODEL,
    UartTarget::<1>::MODEL,
];

/// The net from `UART0` to `UART1`, or back.
struct Wire<const N: usize>;

impl<B: Chip<State = BenchMachine>, const N: usize> NetOf<B> for Wire<N> {
    type Net = Net<2>;
    const NAME: &'static str = ["serial0", "serial1"][N];
    const NET: fn(&mut BenchMachine) -> &mut Net<2> = |b| &mut b.nets[N];
}

/// K5's list of key changes (specs/architecture/bench-peripherals.md, "The
/// keyboard"), as `chain.c` and the C model have it: the
/// scan, the row and the column of the key, and whether it goes down or up, half a millisecond before the scan, one per
/// millisecond from 1 on.
const KEYS: &[KeyChange] = &{
    let list = [
        (2, 1, 3, true),
        (4, 1, 3, false),
        (5, 0, 5, true),
        (6, 1, 1, true),
        (6, 1, 4, true),
        (6, 2, 0, true),
        (7, 3, 4, true),
        (8, 0, 5, false),
        (8, 1, 1, false),
        (8, 1, 4, false),
        (8, 2, 0, false),
        (8, 3, 4, false),
    ];
    let mut keys = [KeyChange {
        after: SimDuration::from_ps(0),
        row: 0,
        column: 0,
        down: false,
    }; 12];
    let mut k = 0;
    while k < list.len() {
        let (scan, row, column, down) = list[k];
        keys[k] = KeyChange {
            after: SimDuration::from_ps((2 * scan - 1) * 500_000_000),
            row,
            column,
            down,
        };
        k += 1;
    }
    keys
};

/// The name of the keyboard's model.
const KEYBOARD: &str = "keyboard";

/// The net of the keyboard's row `N`, or of play at 4.
struct Scanned<const N: usize>;

impl<B: Chip<State = BenchMachine>, const N: usize> NetOf<B> for Scanned<N> {
    type Net = Net<1>;
    const NAME: &'static str = ["row0", "row1", "row2", "row3", "play"][N];
    const NET: fn(&mut BenchMachine) -> &mut Net<1> = |b| &mut b.scanned[N];
}

/// The net of the keyboard's column `N`: its first pad is the keyboard's, its second one the chip's.
struct Column<const N: usize>;

impl<B: Chip<State = BenchMachine>, const N: usize> NetOf<B> for Column<N> {
    type Net = Net<2>;
    const NAME: &'static str = [
        "column0", "column1", "column2", "column3", "column4", "column5",
    ][N];
    const NET: fn(&mut BenchMachine) -> &mut Net<2> = |b| &mut b.columns[N];
}

/// What the keyboard does to its columns.
struct Keys;

impl<B: Chip<State = BenchMachine>> Producer<B> for Keys {
    type Outputs = Outputs<PadOutput, 6>;
    const MODEL: Option<ModelId> = Some(ModelId::Name(KEYBOARD));
    const OUTPUTS: fn(&mut BenchMachine) -> &mut Self::Outputs = |b| b.keyboard.outputs();
}

/// The keyboard's row `N`.
struct Row<const N: usize>;

impl<B: Chip<State = BenchMachine>, const N: usize> Consumer<B> for Row<N> {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(KEYBOARD));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<PadInput> = |b| b.keyboard.row(N);
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<PadInput>) =
        |b, view, change| b.keyboard.on_row(view, change.at);
}

/// The keyboard's play line.
struct Play;

impl<B: Chip<State = BenchMachine>> Consumer<B> for Play {
    type Value = PadInput;
    const MODEL: Option<ModelId> = Some(ModelId::Name(KEYBOARD));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<PadInput> = |b| b.keyboard.play();
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<PadInput>) =
        |b, view, change| b.keyboard.on_play(view, change.at);
}

/// A net with the pin `P` of port A on its pad `PAD`.
trait OnPin<B: Bench, const P: usize, const PAD: usize>: NetOf<B> {
    /// What the pin does to the net, and what it reads from it.
    const CONNECTIONS: [Connection<B>; 2];
}

impl<B: Bench, T: NetOf<B>, const P: usize, const PAD: usize> OnPin<B, P, PAD> for T {
    const CONNECTIONS: [Connection<B>; 2] = [
        Connection::of::<OnChip<Pins>, P, PadOf<T, PAD>>(),
        Connection::of::<LineOf<T>, 0, OnChip<Pin<P>>>(),
    ];
}

/// A board of the bench machine's state and blocks: its lists are constants, which only the compiler evaluates.
trait Bench: memory::Board<State = BenchMachine, Chip: Chip<State = BenchChip>> {
    /// The board's connections: the UARTs' nets to their two pins, the rows' and play's to a pin and the keyboard, and
    /// the keyboard's columns to a pin each.
    const ALL_CONNECTIONS: [Connection<Self>; 41];
    /// The board's models: the nets, and the keyboard.
    const ALL_MODELS: [Model<BenchMachine>; 14];
    /// Both lists in the reverse order.
    #[cfg(test)]
    const REVERSED_CONNECTIONS: [Connection<Self>; 41] = {
        let mut out = Self::ALL_CONNECTIONS;
        out.reverse();
        out
    };
    #[cfg(test)]
    const REVERSED_MODELS: [Model<BenchMachine>; 14] = {
        let mut out = Self::ALL_MODELS;
        out.reverse();
        out
    };
}

impl<B: memory::Board<State = BenchMachine, Chip: Chip<State = BenchChip>>> Bench for B {
    const ALL_CONNECTIONS: [Connection<Self>; 41] = {
        let pins = [
            <Wire<0> as OnPin<Self, 0, 0>>::CONNECTIONS,
            <Wire<0> as OnPin<Self, 3, 1>>::CONNECTIONS,
            <Wire<1> as OnPin<Self, 1, 0>>::CONNECTIONS,
            <Wire<1> as OnPin<Self, 2, 1>>::CONNECTIONS,
            <Scanned<0> as OnPin<Self, 4, 0>>::CONNECTIONS,
            <Scanned<1> as OnPin<Self, 5, 0>>::CONNECTIONS,
            <Scanned<2> as OnPin<Self, 6, 0>>::CONNECTIONS,
            <Scanned<3> as OnPin<Self, 7, 0>>::CONNECTIONS,
            <Scanned<4> as OnPin<Self, 14, 0>>::CONNECTIONS,
            <Column<0> as OnPin<Self, 8, 1>>::CONNECTIONS,
            <Column<1> as OnPin<Self, 9, 1>>::CONNECTIONS,
            <Column<2> as OnPin<Self, 10, 1>>::CONNECTIONS,
            <Column<3> as OnPin<Self, 11, 1>>::CONNECTIONS,
            <Column<4> as OnPin<Self, 12, 1>>::CONNECTIONS,
            <Column<5> as OnPin<Self, 13, 1>>::CONNECTIONS,
        ];
        let keyboard = [
            Connection::of::<LineOf<Scanned<0>>, 0, Row<0>>(),
            Connection::of::<LineOf<Scanned<1>>, 0, Row<1>>(),
            Connection::of::<LineOf<Scanned<2>>, 0, Row<2>>(),
            Connection::of::<LineOf<Scanned<3>>, 0, Row<3>>(),
            Connection::of::<LineOf<Scanned<4>>, 0, Play>(),
            Connection::of::<Keys, 0, PadOf<Column<0>, 0>>(),
            Connection::of::<Keys, 1, PadOf<Column<1>, 0>>(),
            Connection::of::<Keys, 2, PadOf<Column<2>, 0>>(),
            Connection::of::<Keys, 3, PadOf<Column<3>, 0>>(),
            Connection::of::<Keys, 4, PadOf<Column<4>, 0>>(),
            Connection::of::<Keys, 5, PadOf<Column<5>, 0>>(),
        ];
        let mut all = [keyboard[0]; 41];
        let (pins, mut k) = (pins.as_flattened(), 0);
        while k < all.len() {
            all[k] = if k < pins.len() {
                pins[k]
            } else {
                keyboard[k - pins.len()]
            };
            k += 1;
        }
        all
    };
    const ALL_MODELS: [Model<BenchMachine>; 14] = [
        <Wire<0> as NetOf<Self>>::MODEL,
        <Wire<1> as NetOf<Self>>::MODEL,
        <Scanned<0> as NetOf<Self>>::MODEL,
        <Scanned<1> as NetOf<Self>>::MODEL,
        <Scanned<2> as NetOf<Self>>::MODEL,
        <Scanned<3> as NetOf<Self>>::MODEL,
        <Scanned<4> as NetOf<Self>>::MODEL,
        <Column<0> as NetOf<Self>>::MODEL,
        <Column<1> as NetOf<Self>>::MODEL,
        <Column<2> as NetOf<Self>>::MODEL,
        <Column<3> as NetOf<Self>>::MODEL,
        <Column<4> as NetOf<Self>>::MODEL,
        <Column<5> as NetOf<Self>>::MODEL,
        Model::named(KEYBOARD, |b: &mut BenchMachine, view, at| {
            b.keyboard.wake(view, at);
        }),
    ];
}

/// The master beside the core: `BenchDma`.
const MASTERS: [Master<BenchChip>; 1] = [Master {
    target: DMA_BASE,
    wake: |m, view, at| m.board.dma.wake(view, at),
    answer: |m, view, at, answer| m.board.dma.answer(view, at, answer),
}];

/// What moves the units of `BenchDma`'s lazy transfers.
const INTERCEPTORS: [Interceptor<BenchChip>; 1] = [Interceptor {
    target: DMA_BASE,
    catch_up: |m, bytes, through| m.board.dma.catch_up(bytes, through),
}];

/// The counts asked at an access: `BenchFlag`'s, the three `BenchCounter`s', and the four timers'.
const COUNTS: [Counted<BenchChip>; 8] = [
    Counted {
        target: BENCH_PERIPHERALS + FLAG,
        edges: |m| m.board.flag.edges(),
    },
    CounterTarget::<0>::COUNT,
    CounterTarget::<1>::COUNT,
    CounterTarget::<2>::COUNT,
    TimerTarget::<0>::COUNT,
    TimerTarget::<1>::COUNT,
    TimerTarget::<2>::COUNT,
    TimerTarget::<3>::COUNT,
];

/// A test board of the bench machine's state, targets, and models, its chip's connections each producer's in the
/// reverse order, and its own all: the two order-free rules' tests and the UARTs' run their cases on it and on the
/// bench machine (specs/architecture/bench-board.md, "Two changes in one wave").
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct Swapped;

#[cfg(test)]
impl memory::Board for Swapped {
    type Chip = SwappedChip;
    type State = BenchMachine;
    const MODELS: &'static [Model<BenchMachine>] = &Self::REVERSED_MODELS;
    const CONNECTIONS: &'static [Connection<Self>] = &Self::REVERSED_CONNECTIONS;

    fn chip(state: &BenchMachine) -> &BenchChip {
        &state.chip
    }

    fn chip_mut(state: &mut BenchMachine) -> &mut BenchChip {
        &mut state.chip
    }
}

/// The chip of [`Swapped`].
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct SwappedChip;

#[cfg(test)]
impl Chip for SwappedChip {
    type State = BenchChip;
    const TARGETS: &'static [Target<BenchChip>] = &DESCRIPTION;
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Counter<0>, { counter::WRAP }, Wrap<0>>(),
        Connection::of::<Fifo<0>, { fifo::SENDS }, Sent<0>>(),
        Connection::of::<Fifo<0>, { fifo::PLACE }, Place<0>>(),
        Connection::of::<Fifo<0>, { fifo::ITEM }, Item<0>>(),
        Connection::of::<Tim<0>, { timer::BUS_UPDATE }, BusUpdate<0>>(),
        Connection::of::<Tim<0>, { timer::OUTPUT }, Edge<0>>(),
        Connection::of::<Tim<0>, { timer::START }, AdcOrigin>(),
        Connection::of::<Tim<0>, { timer::UPDATE }, AdcTrigger>(),
        Connection::of::<Tim<0>, { timer::UPDATE }, Trigger<0>>(),
        Connection::of::<Tim<1>, { timer::BUS_UPDATE }, BusUpdate<1>>(),
        Connection::of::<Tim<1>, { timer::OUTPUT }, Edge<1>>(),
        Connection::of::<Tim<1>, { timer::UPDATE }, Trigger<1>>(),
        Connection::of::<Tim<2>, { timer::BUS_UPDATE }, BusUpdate<2>>(),
        Connection::of::<Tim<2>, { timer::OUTPUT }, Edge<2>>(),
        Connection::of::<Tim<2>, { timer::UPDATE }, Trigger<2>>(),
        Connection::of::<Tim<3>, { timer::UPDATE }, Switch>(),
        Connection::of::<Tim<3>, { timer::BUS_UPDATE }, BusUpdate<3>>(),
        Connection::of::<Clk, { clock_block::ENR0 + 3 }, Gate<3>>(),
        Connection::of::<Clk, { clock_block::ENR0 + 2 }, Gate<2>>(),
        Connection::of::<Clk, { clock_block::ENR0 + 1 }, Gate<1>>(),
        Connection::of::<Clk, { clock_block::ENR0 }, Gate<0>>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<3>>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<2>>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<1>>(),
        Connection::of::<Clk, { clock_block::BUS }, BusClock<0>>(),
        Connection::of::<Dma, { dma::LISTENS + 2 }, Listens<2>>(),
        Connection::of::<Dma, { dma::LISTENS + 1 }, Listens<1>>(),
        Connection::of::<Dma, { dma::LISTENS }, Listens<0>>(),
        Connection::of::<Dma, { dma::LINE0 + 8 }, Line<{ FIRST_LINE + 8 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 7 }, Line<{ FIRST_LINE + 7 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 6 }, Line<{ FIRST_LINE + 6 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 5 }, Line<{ FIRST_LINE + 5 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 4 }, Line<{ FIRST_LINE + 4 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 3 }, Line<{ FIRST_LINE + 3 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 2 }, Line<{ FIRST_LINE + 2 }>>(),
        Connection::of::<Dma, { dma::LINE0 + 1 }, Line<{ FIRST_LINE + 1 }>>(),
        Connection::of::<Dma, { dma::LINE0 }, Line<{ FIRST_LINE }>>(),
        Connection::of::<Fifo<1>, { fifo::IDLE_LINE }, Line<{ FIRST_LINE + 9 }>>(),
        Connection::of::<Fifo<1>, { fifo::SENDS }, Sent<1>>(),
        Connection::of::<Fifo<1>, { fifo::PLACE }, Place<1>>(),
        Connection::of::<Fifo<1>, { fifo::ITEM }, Item<1>>(),
        Connection::of::<Counter<1>, { counter::WRAP }, Wrap<1>>(),
        Connection::of::<Counter<2>, { counter::WRAP }, Wrap<2>>(),
        Connection::of::<Tx<0>, 0, Leaves<0>>(),
        Connection::of::<Tx<1>, 0, Leaves<1>>(),
        Connection::of::<Pins, 1, Rx<1>>(),
        Connection::of::<Pins, 0, Rx<0>>(),
    ];
    const MODELS: &'static [Model<BenchChip>] = &MODELS;
    const MASTERS: &'static [Master<BenchChip>] = &MASTERS;
    const COUNTS: &'static [Counted<BenchChip>] = &COUNTS;
}

#[cfg(test)]
impl CortexMChip for SwappedChip {
    const CLOCK: fn(&BenchChip) -> &Input<Digital> = BenchChip::CLOCK;
    const FPU: Fpu = BenchChip::FPU;
    const INTERRUPTS: u16 = BenchChip::INTERRUPTS;
    const LINES: Option<fn(&mut BenchChip) -> &mut Lines> = BenchChip::LINES;
}

/// A test board: the bench machine with the chip `C` in place of its own, over the same state.
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct WithChip<C>(PhantomData<C>);

#[cfg(test)]
impl<C: Chip<State = BenchChip>> memory::Board for WithChip<C> {
    type Chip = C;
    type State = BenchMachine;
    const MODELS: &'static [Model<BenchMachine>] = &Self::ALL_MODELS;
    const CONNECTIONS: &'static [Connection<Self>] = &Self::ALL_CONNECTIONS;

    fn chip(state: &BenchMachine) -> &BenchChip {
        &state.chip
    }

    fn chip_mut(state: &mut BenchMachine) -> &mut BenchChip {
        &mut state.chip
    }
}

/// A test board: the bench machine that lists no interceptor, so that every transfer of `BenchDma` is eager.
#[cfg(test)]
pub(crate) type Eager = WithChip<EagerChip>;

/// The chip of [`Eager`].
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct EagerChip;

#[cfg(test)]
impl Chip for EagerChip {
    type State = BenchChip;
    const TARGETS: &'static [Target<BenchChip>] = &DESCRIPTION;
    const CONNECTIONS: &'static [Connection<Self>] = &Wiring::<Self>::ALL;
    const MODELS: &'static [Model<BenchChip>] = &MODELS;
    const MASTERS: &'static [Master<BenchChip>] = &MASTERS;
    const COUNTS: &'static [Counted<BenchChip>] = &COUNTS;
}

#[cfg(test)]
impl CortexMChip for EagerChip {
    const CLOCK: fn(&BenchChip) -> &Input<Digital> = BenchChip::CLOCK;
    const FPU: Fpu = BenchChip::FPU;
    const INTERRUPTS: u16 = BenchChip::INTERRUPTS;
    const LINES: Option<fn(&mut BenchChip) -> &mut Lines> = BenchChip::LINES;
}

/// A test board: the bench machine whose SRAM refuses each write of its last 4 KB, by its state, so that a beat, a
/// status word, and a pixel find a refusal that the description doesn't show.
#[cfg(test)]
pub(crate) type Refusing = WithChip<RefusingChip>;

/// The chip of [`Refusing`].
#[cfg(test)]
#[derive(Debug)]
pub(crate) struct RefusingChip;

#[cfg(test)]
impl Chip for RefusingChip {
    type State = BenchChip;
    const TARGETS: &'static [Target<BenchChip>] = &{
        let mut targets = DESCRIPTION;
        targets[1].write = |m, view, access, value| {
            if access.offset() >= SRAM_SIZE - 0x1000 {
                return Err(BusFault::new());
            }
            (DESCRIPTION[1].write)(m, view, access, value)
        };
        targets
    };
    const CONNECTIONS: &'static [Connection<Self>] = &Wiring::<Self>::ALL;
    const MODELS: &'static [Model<BenchChip>] = &MODELS;
    const MASTERS: &'static [Master<BenchChip>] = &MASTERS;
    const COUNTS: &'static [Counted<BenchChip>] = &COUNTS;
}

#[cfg(test)]
impl CortexMChip for RefusingChip {
    const CLOCK: fn(&BenchChip) -> &Input<Digital> = BenchChip::CLOCK;
    const FPU: Fpu = BenchChip::FPU;
    const INTERRUPTS: u16 = BenchChip::INTERRUPTS;
    const LINES: Option<fn(&mut BenchChip) -> &mut Lines> = BenchChip::LINES;
}

impl BenchMachine {
    /// The events that the bench peripherals counted since reset (specs/architecture/bench-board.md, "Events").
    ///
    /// ```
    /// use sim_model_bench::{BenchMachine, BoardEvents};
    /// use sim_model_bench::cpu_only::TestMachine;
    /// use sim::time::Freq;
    ///
    /// let machine = BenchMachine::reset(Freq::from_hz(160_000_000)?);
    /// assert_eq!(machine.events(), BoardEvents::default());
    /// assert_eq!(machine.events().kinds(), [0; 16]);
    /// # Ok::<(), sim::time::FreqOutOfRange>(())
    /// ```
    #[must_use]
    pub fn events(&self) -> BoardEvents {
        self.chip.board.events()
    }

    /// The events of `BenchDma` and the `BenchFifo`s from reset up to `at`, an instant at or after the last operation
    /// (specs/architecture/bench-board.md, "Events").
    ///
    /// ```
    /// use sim_model_bench::{BenchMachine, DmaEvents};
    /// use sim_model_bench::cpu_only::TestMachine;
    /// use sim::time::{Freq, Instant};
    ///
    /// let machine = BenchMachine::reset(Freq::from_hz(160_000_000)?);
    /// let events = machine.dma_events(Instant::from_ps(0));
    /// assert_eq!(events, DmaEvents::default());
    /// assert_eq!(events.kinds(), [0; 16]);
    /// # Ok::<(), sim::time::FreqOutOfRange>(())
    /// ```
    #[must_use]
    pub fn dma_events(&self, at: Instant) -> DmaEvents {
        self.chip.board.dma_events(at)
    }
}

impl Chip for BenchChip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &DESCRIPTION;
    const CONNECTIONS: &'static [Connection<Self>] = &Wiring::<Self>::ALL;
    const MODELS: &'static [Model<Self>] = &MODELS;
    const MASTERS: &'static [Master<Self>] = &MASTERS;
    const COUNTS: &'static [Counted<Self>] = &COUNTS;
    const INTERCEPTORS: &'static [Interceptor<Self>] = &INTERCEPTORS;
}

impl memory::Board for BenchMachine {
    type Chip = BenchChip;
    type State = Self;
    const MODELS: &'static [Model<Self>] = &Self::ALL_MODELS;
    const CONNECTIONS: &'static [Connection<Self>] = &Self::ALL_CONNECTIONS;

    fn chip(state: &Self) -> &BenchChip {
        &state.chip
    }

    fn chip_mut(state: &mut Self) -> &mut BenchChip {
        &mut state.chip
    }
}

impl CortexMChip for BenchChip {
    const CLOCK: fn(&Self) -> &Input<Digital> = |m| &m.memories.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
    const INTERRUPTS: u16 = 110;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|m| &mut m.lines);
}

impl TestMachine for BenchMachine {
    fn reset(clock: Freq) -> Self {
        let chip = BenchChip {
            memories: CpuOnly::reset(clock),
            lines: Box::new(Lines::new()),
            board: Board::default(),
            gpio: Gpio::new(VDD, THRESHOLD),
        };
        Self {
            chip,
            nets: [const { Net::new() }; 2],
            keyboard: Keyboard::new(VDD, THRESHOLD, KEYS),
            scanned: [const { Net::new() }; 5],
            columns: [const { Net::pulled(Pull::Down, VDD) }; 6],
        }
    }
}
