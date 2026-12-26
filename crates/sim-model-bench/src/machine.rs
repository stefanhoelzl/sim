//! The bench machine: the CPU-only machine plus the bench peripherals, among the peripheral windows of a real chip.
//! Every benchmark runs on it, in the benchmark tests, in `./x bench`, and in `./x bench-reference`
//! (specs/architecture/benchmarks.md, "The benchmark firmware").
//!
//! # The description
//! 59 windows, sorted by base: the CPU-only machine's flash and SRAM, whose models and bytes it reuses; 46 dummy
//! windows laid out as the STM32U585's nonsecure peripherals in the 16 MB at `0x4000_0000` (APB1, APB2, and AHB1;
//! RM0456 Rev 7 §2.3.2 Table 6, the SVD's windows); and the 11 bench peripherals from `0x4040_0000`, a slot of 4 KB
//! each, with their models and the 21 connections between them (specs/architecture/bench-board.md, "Concepts").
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
//! machine's 160 MHz clock input in every kernel; no connection reaches it.
//!
//! # A target per peripheral
//! Each bench peripheral is a [`MemoryView`] with a target of its own at its slot, so no access decodes its peripheral
//! from the offset. A target that took the window's offset and decoded it kept that decode on every access's path, and
//! pushes on the word writes (specs/planned/memory-access/route.md at `53b89502d`, "The bench machine"). A connection,
//! too, names its producer and consumer by target base, and a slot of the agenda belongs to one model. `Chip::MODELS`
//! holds the four timers and the converter; `CLK` acts only in callbacks and reactions, and the others only in
//! callbacks, so they have no slot of the agenda. An empty slot of the window holds no target, so the route answers a
//! bus fault there, as the C model's `BENCH_BOARD_UNMAPPED`.
//!
//! [`MemoryView`]: sim::memory::MemoryView
//!
//! # Tests
//! - **The bench machine:** `tests/unit/main.rs` reaches the peripherals through the chip's path (a word answers, a
//!   halfword and an empty slot fault) and checks that each of the 46 dummy windows refuses both ways while the 11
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

use sim::memory::{
    Access, BusFault, Chip, Connect, Connection, Counted, Model, Shape, Target, View,
};
use sim::signal::{Change, Input, Level, Output, Pulses};
use sim::time::{Clock, Freq};
use sim_arch_armv8m::Fpu;
use sim_model_cortex_m::CortexMChip;

use crate::board::{
    ADC, BENCH_PERIPHERALS, BenchCounter, BenchFifo, BenchFlag, BenchPort, Board, BoardEvents, CLK,
    COUNTER, ClockBlock, Converter, FIFO, FLAG, PORT, TIM, Timer,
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
    board: Board,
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

    /// The timer's model: its slot, and its wake-up.
    const MODEL: Model<BenchMachine> = Model {
        target: Some(TIM_BASE[N]),
        wake: |m, view, at| m.board.tim[N].wake(view, at),
    };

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

/// The read of `BenchCounter`'s target, as [`read_flag`]'s.
#[inline(always)]
#[expect(
    clippy::inline_always,
    reason = "measured: as read_flag's (membench-registers-timebase +33.9 %, ./x bench)"
)]
fn read_counter(
    m: &mut BenchMachine,
    view: &mut View<'_>,
    access: Access,
) -> Result<u32, BusFault> {
    sim::memory::read(&mut m.board.counter, view, access)
}

/// The bench peripherals' targets, sorted by base.
const BOARD: [Target<BenchMachine>; 11] = [
    Target {
        base: BENCH_PERIPHERALS + FLAG,
        shape: Shape::of::<BenchFlag>(),
        read: read_flag,
        write: write_flag,
    },
    Target {
        base: BENCH_PERIPHERALS + COUNTER,
        shape: Shape::of::<BenchCounter>(),
        read: read_counter,
        write: |m, view, access, value| {
            sim::memory::write(&mut m.board.counter, view, access, value)
        },
    },
    Target {
        base: BENCH_PERIPHERALS + FIFO,
        shape: Shape::of::<BenchFifo>(),
        read: |m, view, access| sim::memory::read(&mut m.board.fifo, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.board.fifo, view, access, value),
    },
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

/// `TIMn`'s update into `TIMn+1`'s trigger: with `EN` and `TRGEN`, a start.
struct Trigger<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Connect<C> for Trigger<N> {
    type Value = Pulses;
    const FROM: Option<u32> = Some(TIM_BASE[N]);
    const TO: Option<u32> = Some(TIM_BASE[N + 1]);
    const OUTPUT: fn(&BenchMachine) -> &Output<Pulses> = |m| &m.board.tim[N].update;
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Pulses> = |m| &mut m.board.tim[N + 1].trigger;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Pulses>) =
        |m, view, change| m.board.tim[N + 1].on_trigger(view, change);
}

/// `TIMn`'s output into `TIMn+1`'s edge: with `CAPSEL` 2, a capture.
struct Edge<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Connect<C> for Edge<N> {
    type Value = Level;
    const FROM: Option<u32> = Some(TIM_BASE[N]);
    const TO: Option<u32> = Some(TIM_BASE[N + 1]);
    const OUTPUT: fn(&BenchMachine) -> &Output<Level> = |m| &m.board.tim[N].output;
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Level> = |m| &mut m.board.tim[N + 1].edge;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Level>) =
        |m, _, change| m.board.tim[N + 1].on_edge(change);
}

/// `TIMn`'s update on the bus clock into the clock block: the overrun check.
struct BusUpdate<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Connect<C> for BusUpdate<N> {
    type Value = Pulses;
    const FROM: Option<u32> = Some(TIM_BASE[N]);
    const TO: Option<u32> = Some(CLK_BASE);
    const OUTPUT: fn(&BenchMachine) -> &Output<Pulses> = |m| &m.board.tim[N].bus_update;
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Pulses> = |m| &mut m.board.clk.bus_updates[N];
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Pulses>) =
        |m, _, change| m.board.clk.on_bus_update(change);
}

/// `TIM0`'s update into the converter: in mode 1, a conversion.
struct AdcTrigger;

impl<C: Chip<State = BenchMachine>> Connect<C> for AdcTrigger {
    type Value = Pulses;
    const FROM: Option<u32> = Some(TIM_BASE[0]);
    const TO: Option<u32> = Some(ADC_BASE);
    const OUTPUT: fn(&BenchMachine) -> &Output<Pulses> = |m| &m.board.tim[0].update;
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Pulses> = |m| &mut m.board.adc.trigger;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Pulses>) =
        |m, view, change| m.board.adc.on_trigger(view, change);
}

/// `TIM0`'s start into the converter: the instant mode 1's input is timed from; no reaction, the input holds it.
struct AdcOrigin;

impl<C: Chip<State = BenchMachine>> Connect<C> for AdcOrigin {
    type Value = Pulses;
    const FROM: Option<u32> = Some(TIM_BASE[0]);
    const TO: Option<u32> = Some(ADC_BASE);
    const OUTPUT: fn(&BenchMachine) -> &Output<Pulses> = |m| &m.board.tim[0].start;
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Pulses> = |m| &mut m.board.adc.origin;
}

/// `TIM3`'s update into the clock block: a pending write's switch.
struct Switch;

impl<C: Chip<State = BenchMachine>> Connect<C> for Switch {
    type Value = Pulses;
    const FROM: Option<u32> = Some(TIM_BASE[3]);
    const TO: Option<u32> = Some(CLK_BASE);
    const OUTPUT: fn(&BenchMachine) -> &Output<Pulses> = |m| &m.board.tim[3].update;
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Pulses> = |m| &mut m.board.clk.switch;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Pulses>) =
        |m, _, change| m.board.clk.on_switch(change);
}

/// The bus clock into `TIMn`: on `CKSEL` 3, the edges after a switch on the new clock.
struct BusClock<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Connect<C> for BusClock<N> {
    type Value = Clock;
    const FROM: Option<u32> = Some(CLK_BASE);
    const TO: Option<u32> = Some(TIM_BASE[N]);
    const OUTPUT: fn(&BenchMachine) -> &Output<Clock> = |m| &m.board.clk.bus;
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Clock> = |m| &mut m.board.tim[N].bus;
    const REACTION: fn(&mut BenchMachine, &mut View<'_>, Change<Clock>) =
        |m, view, change| m.board.tim[N].on_bus(view, change);
}

/// `ENR`'s bit into `TIMn`'s gate; no reaction, the timer's callbacks read the input.
struct Gate<const N: usize>;

impl<C: Chip<State = BenchMachine>, const N: usize> Connect<C> for Gate<N> {
    type Value = Level;
    const FROM: Option<u32> = Some(CLK_BASE);
    const TO: Option<u32> = Some(TIM_BASE[N]);
    const OUTPUT: fn(&BenchMachine) -> &Output<Level> = |m| &m.board.clk.enr_out[N];
    const INPUT: fn(&mut BenchMachine) -> &mut Input<Level> = |m| &mut m.board.tim[N].gate;
}

/// The 21 connections, in the order of their producers' bases (specs/architecture/bench-board.md, "The connections").
const CONNECTIONS: [Connection<BenchMachine>; 21] = [
    Connection::of::<Trigger<0>>(),
    Connection::of::<AdcTrigger>(),
    Connection::of::<AdcOrigin>(),
    Connection::of::<Edge<0>>(),
    Connection::of::<BusUpdate<0>>(),
    Connection::of::<Trigger<1>>(),
    Connection::of::<Edge<1>>(),
    Connection::of::<BusUpdate<1>>(),
    Connection::of::<Trigger<2>>(),
    Connection::of::<Edge<2>>(),
    Connection::of::<BusUpdate<2>>(),
    Connection::of::<BusUpdate<3>>(),
    Connection::of::<Switch>(),
    Connection::of::<BusClock<0>>(),
    Connection::of::<BusClock<1>>(),
    Connection::of::<BusClock<2>>(),
    Connection::of::<BusClock<3>>(),
    Connection::of::<Gate<0>>(),
    Connection::of::<Gate<1>>(),
    Connection::of::<Gate<2>>(),
    Connection::of::<Gate<3>>(),
];

/// The models with a slot: the four timers and the converter; the clock block acts only in callbacks and reactions.
const MODELS: [Model<BenchMachine>; 5] = [
    TimerTarget::<0>::MODEL,
    TimerTarget::<1>::MODEL,
    TimerTarget::<2>::MODEL,
    TimerTarget::<3>::MODEL,
    Model {
        target: Some(ADC_BASE),
        wake: |m, view, at| m.board.adc.wake(view, at),
    },
];

/// The counts asked at an access: `BenchFlag`'s, `BenchCounter`'s, and the four timers'.
const COUNTS: [Counted<BenchMachine>; 6] = [
    Counted {
        target: BENCH_PERIPHERALS + FLAG,
        edges: |m| m.board.flag.edges(),
    },
    Counted {
        target: BENCH_PERIPHERALS + COUNTER,
        edges: |m| m.board.counter.edges(),
    },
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
        Connection::of::<BusUpdate<0>>(),
        Connection::of::<Edge<0>>(),
        Connection::of::<AdcOrigin>(),
        Connection::of::<AdcTrigger>(),
        Connection::of::<Trigger<0>>(),
        Connection::of::<BusUpdate<1>>(),
        Connection::of::<Edge<1>>(),
        Connection::of::<Trigger<1>>(),
        Connection::of::<BusUpdate<2>>(),
        Connection::of::<Edge<2>>(),
        Connection::of::<Trigger<2>>(),
        Connection::of::<Switch>(),
        Connection::of::<BusUpdate<3>>(),
        Connection::of::<Gate<3>>(),
        Connection::of::<Gate<2>>(),
        Connection::of::<Gate<1>>(),
        Connection::of::<Gate<0>>(),
        Connection::of::<BusClock<3>>(),
        Connection::of::<BusClock<2>>(),
        Connection::of::<BusClock<1>>(),
        Connection::of::<BusClock<0>>(),
    ];
    const MODELS: &'static [Model<BenchMachine>] = &MODELS;
    const COUNTS: &'static [Counted<BenchMachine>] = &COUNTS;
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
}

impl Chip for BenchMachine {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &DESCRIPTION;
    const CONNECTIONS: &'static [Connection<Self>] = &CONNECTIONS;
    const MODELS: &'static [Model<Self>] = &MODELS;
    const COUNTS: &'static [Counted<Self>] = &COUNTS;
}

impl CortexMChip for BenchMachine {
    const CLOCK: fn(&Self) -> &Input<Clock> = |m| &m.memories.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
}

impl TestMachine for BenchMachine {
    fn reset(clock: Freq) -> Self {
        Self {
            memories: CpuOnly::reset(clock),
            board: Board::default(),
        }
    }
}
