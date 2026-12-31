//! The bench machine: the CPU-only machine plus the bench peripherals, among the peripheral windows of a real chip.
//! Every benchmark runs on it, in the benchmark tests, in `./x bench`, and in `./x bench-reference`
//! (specs/architecture/benchmarks.md, "The benchmark firmware").
//!
//! # The description
//! 63 windows, sorted by base: the CPU-only machine's flash and SRAM, whose models and bytes it reuses; 46 dummy
//! windows laid out as the STM32U585's nonsecure peripherals in the 16 MB at `0x4000_0000` (APB1, APB2, and AHB1;
//! RM0456 Rev 7 §2.3.2 Table 6, the SVD's windows); and the 15 bench peripherals from `0x4040_0000`, a slot of 4 KB
//! each, with their models and the 43 connections between them and into the core (specs/architecture/bench-board.md, "Concepts").
//! A dummy is an [`Absent`] window of its size, which answers every access with a bus fault; an address in no window
//! is the route's bus fault.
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
//! # A target per peripheral
//! Each bench peripheral is a [`MemoryView`] with a target of its own at its slot, so no access decodes its peripheral
//! from the offset. A target that took the window's offset and decoded it kept that decode on every access's path, and
//! pushes on the word writes (specs/planned/memory-access/route.md at `53b89502d`, "The bench machine"). A connection,
//! too, names the models of its ends by target base, and a slot of the agenda belongs to one model. `Chip::MODELS`
//! holds the four timers, the converter, the two `BenchFifo`s, and the three `BenchCounter`s, and `Chip::MASTERS`
//! `BenchDma`; `CLK` acts only in callbacks and reactions, and `BenchFlag` and the `BenchPort`s only in callbacks, so
//! they have no slot of the agenda. An empty slot of the window holds no target, so the route answers a
//! bus fault there, as the C model's `BENCH_BOARD_UNMAPPED`.
//!
//! [`MemoryView`]: sim::memory::MemoryView
//!
//! # Tests
//! - **The bench machine:** `tests/unit/main.rs` reaches the peripherals through the chip's path (a word answers, a
//!   halfword and an empty slot fault) and checks that each of the 46 dummy windows refuses both ways while the 15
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
    Access, BusFault, Chip, Connection, Consumer, Counted, Interceptor, Master, Model, ModelId,
    Producer, Shape, Target, View,
};
use sim::signal::{Change, Digital, Input, Outputs};
use sim::time::{Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_model_cortex_m::{CortexMChip, Line, Lines};

use crate::board::{
    ADC, BENCH_PERIPHERALS, BenchCounter, BenchDma, BenchFlag, BenchPort, Board, BoardEvents, CLK,
    COUNTER, ClockBlock, Converter, DMA, DmaEvents, FIFO, FILLED_SLOTS, FLAG, FifoEnd, PORT, TIM,
    Timer, clock_block, counter, dma, fifo, timer,
};
use crate::cpu_only::{CpuOnly, FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};
use crate::memory::{Absent, Flash, Ram};

/// The bench machine's state: the CPU-only machine's flash and SRAM, and the bench peripherals.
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
    memories: CpuOnly,
    /// The core's interrupt lines, about 100 KB: on the heap, since an unoptimized build copies a machine that is moved
    /// through a test's stack.
    lines: Box<Lines>,
    pub(crate) board: Board,
}

/// The nonsecure peripheral windows of the STM32U585 in the 16 MB at `0x4000_0000`, each a dummy of its size (SVD
/// STM32U585, RM0456 Rev 7 §2.3.2 Table 6): APB1 from TIM2, APB2 from TIM1, and AHB1 from GPDMA1 to `GTZC1_MPCBB3`.
const U585: [Target<BenchMachine>; 46] = [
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
    const TARGET: Target<BenchMachine> = Target {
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

/// The timer `N`'s target: one callback range over its 4 KB, its functions the timer's view. A constant, which only
/// the compiler evaluates.
struct TimerTarget<const N: usize>;

impl<const N: usize> TimerTarget<N> {
    const TARGET: Target<BenchMachine> = Target {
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
    const MODEL: Model<BenchMachine> =
        Model::at(Self::BASES, |m, view, at| m.board.tim[N].wake(view, at));

    /// The count that a read of the timer's `CNT` asks: its source's edges.
    const COUNT: Counted<BenchMachine> = Counted {
        target: TIM_BASE[N],
        edges: |m| m.board.tim[N].edges(),
    };
}

/// The `BenchPort` `N`'s target. A constant, which only the compiler evaluates.
struct PortTarget<const N: usize>;

impl<const N: usize> PortTarget<N> {
    const TARGET: Target<BenchMachine> = Target {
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
    const TARGET: Target<BenchMachine> = Target {
        base: COUNTER_BASE[N],
        shape: Shape::of::<BenchCounter>(),
        read: read_counter::<N>,
        write: |m, view, access, value| {
            sim::memory::write(&mut m.board.counter[N], view, access, value)
        },
    };

    /// The bases of the counter's model: a constant of its own, since `&[COUNTER_BASE[N]]` in the call is no `'static` one.
    const BASES: &'static [u32] = &[COUNTER_BASE[N]];
    const MODEL: Model<BenchMachine> =
        Model::at(Self::BASES, |m, view, at| m.board.counter[N].wake(view, at));

    const COUNT: Counted<BenchMachine> = Counted {
        target: COUNTER_BASE[N],
        edges: |m| m.board.counter[N].edges(),
    };
}

/// The `BenchFifo` `N`'s target and its slot: an end of the one model of both. Constants, which only the compiler
/// evaluates.
struct FifoTarget<const N: usize>;

impl<const N: usize> FifoTarget<N> {
    const TARGET: Target<BenchMachine> = Target {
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
    const MODEL: Model<BenchMachine> =
        Model::at(Self::BASES, |m, view, at| m.board.fifo.wake(N, view, at));
}

/// The read of `BenchFlag`'s target, built into each access.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as a closure, the compiler calls it, a frame in the word reads (membench-registers-status +30.8 %, ./x bench)"
)]
fn read_flag(m: &mut BenchMachine, view: &mut View<'_>, access: Access) -> Result<u32, BusFault> {
    sim::memory::read(&mut m.board.flag, view, access)
}

/// The write of `BenchFlag`'s target, as [`read_flag`]'s.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as read_flag's, in the word writes (membench-registers-status +9.6 %, ./x bench)"
)]
fn write_flag(
    m: &mut BenchMachine,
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
    m: &mut BenchMachine,
    view: &mut View<'_>,
    access: Access,
) -> Result<u32, BusFault> {
    sim::memory::read(&mut m.board.counter[N], view, access)
}

/// The bench peripherals' targets, sorted by base.
const BOARD: [Target<BenchMachine>; FILLED_SLOTS as usize] = [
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
];

/// The description, sorted by base: the flash, the SRAM, the dummies, and the bench peripherals.
const DESCRIPTION: [Target<BenchMachine>; 2 + U585.len() + BOARD.len()] = {
    let mut targets = [Dummy::<0x400>::TARGET; 2 + U585.len() + BOARD.len()];
    targets[0] = Target {
        base: FLASH,
        shape: Shape::of::<Flash<FLASH_SIZE>>(),
        read: |m: &mut BenchMachine, view, access| {
            sim::memory::read(&mut m.memories.flash, view, access)
        },
        write: |m: &mut BenchMachine, view, access, value| {
            sim::memory::write(&mut m.memories.flash, view, access, value)
        },
    };
    targets[1] = Target {
        base: SRAM,
        shape: Shape::of::<Ram<SRAM_SIZE>>(),
        read: |m: &mut BenchMachine, view, access| {
            sim::memory::read(&mut m.memories.sram, view, access)
        },
        write: |m: &mut BenchMachine, view, access, value| {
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

impl<C: Chip<State = BenchMachine>, const N: usize> Producer<C> for Tim<N> {
    type Outputs = Outputs<Digital, 4>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N]));
    const OUTPUTS: fn(&mut BenchMachine) -> &mut Self::Outputs = |m| &mut m.board.tim[N].outs;
}

/// The outputs of the clock block.
struct Clk;

impl<C: Chip<State = BenchMachine>> Producer<C> for Clk {
    type Outputs = Outputs<Digital, 5>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(CLK_BASE));
    const OUTPUTS: fn(&mut BenchMachine) -> &mut Self::Outputs = |m| &mut m.board.clk.outs;
}

/// The outputs of the `BenchCounter` `N`.
struct Counter<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Producer<C> for Counter<N> {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(COUNTER_BASE[N]));
    const OUTPUTS: fn(&mut BenchMachine) -> &mut Self::Outputs = |m| &mut m.board.counter[N].outs;
}

/// The outputs of the `BenchFifo` `N`, an end of the one model of both.
struct Fifo<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Producer<C> for Fifo<N> {
    type Outputs = Outputs<Digital, 4>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(FIFO_BASE[N]));
    const OUTPUTS: fn(&mut BenchMachine) -> &mut Self::Outputs = |m| &mut m.board.fifo.ends[N].outs;
}

/// The outputs of `BenchDma`.
struct Dma;

impl<C: Chip<State = BenchMachine>> Producer<C> for Dma {
    type Outputs = Outputs<Digital, { dma::LINES }>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const OUTPUTS: fn(&mut BenchMachine) -> &mut Self::Outputs = |m| &mut m.board.dma.outs;
}

/// `TIMn`'s update into `TIMn+1`'s trigger: with `EN` and `TRGEN`, a start.
struct Trigger<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Trigger<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N + 1]));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.tim[N + 1].trigger;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.tim[N + 1].on_trigger(view, change);
}

/// `TIMn`'s output into `TIMn+1`'s edge: with `CAPSEL` 2, a capture.
struct Edge<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Edge<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N + 1]));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.tim[N + 1].edge;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.board.tim[N + 1].on_edge(change);
}

/// `TIMn`'s update on the bus clock into the clock block: the overrun check.
struct BusUpdate<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for BusUpdate<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(CLK_BASE));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.clk.bus_updates[N];
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.board.clk.on_bus_update(change);
}

/// `TIM0`'s update into the converter: in mode 1, a conversion.
struct AdcTrigger;

impl<C: Chip<State = BenchMachine>> Consumer<C> for AdcTrigger {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ADC_BASE));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.adc.trigger;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.adc.on_trigger(view, change);
}

/// `TIM0`'s start into the converter: the instant mode 1's input is timed from; no reaction, the input holds it.
struct AdcOrigin;

impl<C: Chip<State = BenchMachine>> Consumer<C> for AdcOrigin {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(ADC_BASE));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.adc.origin;
}

/// `TIM3`'s update into the clock block: a pending write's switch.
struct Switch;

impl<C: Chip<State = BenchMachine>> Consumer<C> for Switch {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(CLK_BASE));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.clk.switch;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, _, change| m.board.clk.on_switch(change);
}

/// The bus clock into `TIMn`: on `CKSEL` 3, the edges after a switch on the new clock.
struct BusClock<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for BusClock<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N]));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.tim[N].bus;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.tim[N].on_bus(view, change);
}

/// `ENR`'s bit into `TIMn`'s gate; no reaction, the timer's callbacks read the input.
struct Gate<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Gate<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIM_BASE[N]));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.tim[N].gate;
}

/// A counter's reload into `BenchDma`: a request.
struct Wrap<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Wrap<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.dma.wraps[N];
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.dma.on_wrap(N, view, change);
}

/// Whether a channel of `BenchDma` listens, into the counter: the reloads are events, or not.
struct Listens<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Listens<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(COUNTER_BASE[N]));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> =
        |m| &mut m.board.counter[N].listened;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.counter[N].on_listened(view, change.at);
}

/// A `BenchFifo`'s "holds an item" into `BenchDma`: a request.
struct Item<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Item<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.dma.levels[N];
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.dma.on_level(N, view, change);
}

/// Its "has a free place" into `BenchDma`: a request.
struct Place<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Place<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA_BASE));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> = |m| &mut m.board.dma.levels[2 + N];
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.dma.on_level(2 + N, view, change);
}

/// An item sent into the wire's other end: that end's slot, set anew.
struct Sent<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Consumer<C> for Sent<N> {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(FIFO_BASE[1 - N]));
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Digital> =
        |m| &mut m.board.fifo.ends[1 - N].sent_to;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Digital>) =
        |m, view, change| m.board.fifo.wake(1 - N, view, change.at);
}

/// The interrupt of the board's line 0. The lines 0 to 8 are `BenchDma`'s channels and its 2D unit, line 9 is the idle
/// event of `BenchFifo` 1.
const FIRST_LINE: u16 = 100;

/// The connections of a chip of the bench machine's state: the 43, in the order of their producers' bases
/// (specs/architecture/bench-board.md, "The connections").
struct Wiring<C>(PhantomData<C>);

impl<C: CortexMChip<State = BenchMachine>> Wiring<C> {
    const ALL: [Connection<C>; 43] = [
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
    ];
}

/// The models with a slot: the four timers, the converter, the `BenchFifo`s, and the counters; the clock block acts only
/// in callbacks and reactions.
const MODELS: [Model<BenchMachine>; 10] = [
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
];

/// The master beside the core: `BenchDma`.
const MASTERS: [Master<BenchMachine>; 1] = [Master {
    target: DMA_BASE,
    wake: |m, view, at| m.board.dma.wake(view, at),
    answer: |m, view, at, answer| m.board.dma.answer(view, at, answer),
}];

/// What moves the units of `BenchDma`'s lazy transfers.
const INTERCEPTORS: [Interceptor<BenchMachine>; 1] = [Interceptor {
    target: DMA_BASE,
    catch_up: |m, bytes, through| m.board.dma.catch_up(bytes, through),
}];

/// The counts asked at an access: `BenchFlag`'s, the three `BenchCounter`s', and the four timers'.
const COUNTS: [Counted<BenchMachine>; 8] = [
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

/// A test chip of the bench machine's state, targets, and models, its connections each producer's in the reverse
/// order: the two order-free rules' tests run their cases on it and on the bench machine
/// (specs/architecture/bench-board.md, "Two changes in one wave").
#[cfg(test)]
pub(crate) struct Swapped;

#[cfg(test)]
impl Chip for Swapped {
    type State = BenchMachine;
    const TARGETS: &'static [Target<BenchMachine>] = &DESCRIPTION;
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
    ];
    const MODELS: &'static [Model<BenchMachine>] = &MODELS;
    const MASTERS: &'static [Master<BenchMachine>] = &MASTERS;
    const COUNTS: &'static [Counted<BenchMachine>] = &COUNTS;
}

#[cfg(test)]
impl CortexMChip for Swapped {
    const CLOCK: fn(&BenchMachine) -> &Input<Digital> = BenchMachine::CLOCK;
    const FPU: Fpu = BenchMachine::FPU;
    const INTERRUPTS: u16 = BenchMachine::INTERRUPTS;
    const LINES: Option<fn(&mut BenchMachine) -> &mut Lines> = BenchMachine::LINES;
}

/// A test chip: the bench machine that lists no interceptor, so that every transfer of `BenchDma` is eager.
#[cfg(test)]
pub(crate) struct Eager;

#[cfg(test)]
impl Chip for Eager {
    type State = BenchMachine;
    const TARGETS: &'static [Target<BenchMachine>] = &DESCRIPTION;
    const CONNECTIONS: &'static [Connection<Self>] = &Wiring::<Self>::ALL;
    const MODELS: &'static [Model<BenchMachine>] = &MODELS;
    const MASTERS: &'static [Master<BenchMachine>] = &MASTERS;
    const COUNTS: &'static [Counted<BenchMachine>] = &COUNTS;
}

#[cfg(test)]
impl CortexMChip for Eager {
    const CLOCK: fn(&BenchMachine) -> &Input<Digital> = BenchMachine::CLOCK;
    const FPU: Fpu = BenchMachine::FPU;
    const INTERRUPTS: u16 = BenchMachine::INTERRUPTS;
    const LINES: Option<fn(&mut BenchMachine) -> &mut Lines> = BenchMachine::LINES;
}

/// A test chip: the bench machine whose SRAM refuses each write of its last 4 KB, by its state, so that a beat, a status
/// word, and a pixel find a refusal that the description doesn't show.
#[cfg(test)]
pub(crate) struct Refusing;

#[cfg(test)]
impl Chip for Refusing {
    type State = BenchMachine;
    const TARGETS: &'static [Target<BenchMachine>] = &{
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
    const MODELS: &'static [Model<BenchMachine>] = &MODELS;
    const MASTERS: &'static [Master<BenchMachine>] = &MASTERS;
    const COUNTS: &'static [Counted<BenchMachine>] = &COUNTS;
}

#[cfg(test)]
impl CortexMChip for Refusing {
    const CLOCK: fn(&BenchMachine) -> &Input<Digital> = BenchMachine::CLOCK;
    const FPU: Fpu = BenchMachine::FPU;
    const INTERRUPTS: u16 = BenchMachine::INTERRUPTS;
    const LINES: Option<fn(&mut BenchMachine) -> &mut Lines> = BenchMachine::LINES;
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
    /// assert_eq!(machine.events().kinds(), [0; 14]);
    /// # Ok::<(), sim::time::FreqOutOfRange>(())
    /// ```
    #[must_use]
    pub fn events(&self) -> BoardEvents {
        self.board.events()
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
        self.board.dma_events(at)
    }
}

impl Chip for BenchMachine {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &DESCRIPTION;
    const CONNECTIONS: &'static [Connection<Self>] = &Wiring::<Self>::ALL;
    const MODELS: &'static [Model<Self>] = &MODELS;
    const MASTERS: &'static [Master<Self>] = &MASTERS;
    const COUNTS: &'static [Counted<Self>] = &COUNTS;
    const INTERCEPTORS: &'static [Interceptor<Self>] = &INTERCEPTORS;
}

impl CortexMChip for BenchMachine {
    const CLOCK: fn(&Self) -> &Input<Digital> = |m| &m.memories.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
    const INTERRUPTS: u16 = 110;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|m| &mut m.lines);
}

impl TestMachine for BenchMachine {
    fn reset(clock: Freq) -> Self {
        Self {
            memories: CpuOnly::reset(clock),
            lines: Box::new(Lines::new()),
            board: Board::default(),
        }
    }
}
