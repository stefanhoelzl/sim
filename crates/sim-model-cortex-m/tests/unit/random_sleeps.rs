//! Random chips beside a core that sleeps (specs/architecture/agenda.md, "Guarantees"): a model and a master that start
//! each other, two lines, pulses among them and edges ahead, `SysTick`, changes of the core's clock, also to none and
//! to one that ends, `WFI` and `WFE`, PRIMASK, refused transfers, and several events at one instant. A chip and its
//! program are functions of a seed, the same on every run. No oracle but the chip itself: one run, in which the core
//! sleeps through the wake-ups, against runs split in slices, in which it can't: every access and wake-up at its
//! instant, every cycle count, and every state are equal.

use core::num::NonZeroU32;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Consumer, Master, MemoryView, Model,
    ModelId, Producer, Shape, Step, Target, Transfer, View, Width,
};
use sim::signal::{Change, Digital, Input, Level, Outputs};
use sim::time::{Clock, Freq, Instant, SimDuration};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip, Line, Lines};

mod stops;

use crate::agenda::{ldr, mov32, str};
use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, clock, config, handler};

/// The master's target, the model's, and an address that no window holds.
const DMA: u32 = 0x4000_0000;
const TIMER: u32 = 0x4000_1000;
const NOWHERE: u32 = 0x6000_0000;

/// The handlers of the two lines.
const ISR: [u32; 2] = [FLASH + 0x200, FLASH + 0x240];

/// A sequence of numbers from a seed, the same on every run (Marsaglia's xorshift, 64 bits by 13, 7, and 17).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Draws(u64);

impl Draws {
    /// The sequence of `seed`, spread over the word by an odd factor.
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// The next number below `bound`, from the word's upper bits.
    pub(crate) const fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) % bound
    }
}

/// What a chip did, at its instant in ps.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Did {
    ModelWoke,
    MasterWoke,
    /// The answer of a transfer, and whether it was refused.
    Answered(bool),
    /// An access of the register at this address, and whether it writes.
    Access(u32, bool),
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    flash: Rom<0x1000>,
    ram: Ram<RAM_SIZE>,
    /// The model's draws and the master's, and the transfers the master still makes at this wake-up.
    model: Draws,
    master: Draws,
    left: u64,
    log: Vec<(Did, u64)>,
    dma: Outputs<Digital, 1>,
    timer: Outputs<Digital, 3>,
    started: Input<Digital>,
    core: Lines,
    clock: Input<Digital>,
}

/// A window of registers, callbacks both ways, no bytes.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x40;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x40,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The master's registers: a write of `START` starts it that many ps later; `HIGH`, `LOW`, and `PULSE` set its line, or
/// raise and lower it at once; the refused ones do so first; any other lowers it.
const START: u32 = 0x00;
const HIGH: u32 = 0x04;
const HIGH_REFUSED: u32 = 0x08;
const PULSE: u32 = 0x0C;
const LOW: u32 = 0x10;
const LOW_REFUSED: u32 = 0x14;

/// An access at `access` of the master's register, `value` a write's.
fn dma(
    toy: &mut Toy,
    view: &mut View<'_>,
    access: Access,
    value: Option<u32>,
) -> Result<(), BusFault> {
    let did = Did::Access(DMA + access.offset(), value.is_some());
    toy.log.push((did, access.instant().as_ps()));
    let line = &mut toy.dma;
    match (access.offset(), value) {
        (START, Some(value)) => {
            let delay = SimDuration::from_ps(u64::from(value));
            view.wake_at(Some(access.instant() + delay));
        }
        (HIGH, _) => line.set(0, Digital::HIGH),
        (HIGH_REFUSED, _) => {
            line.set(0, Digital::HIGH);
            return Err(BusFault::new());
        }
        (PULSE, _) => {
            line.set(0, Digital::HIGH);
            line.set(0, Digital::LOW);
        }
        (LOW_REFUSED, _) => {
            line.set(0, Digital::LOW);
            return Err(BusFault::new());
        }
        _ => line.set(0, Digital::LOW),
    }
    Ok(())
}

/// An access of a register of the model: a read lowers its line, a write starts it that many ps later, at least 1.
fn timer(toy: &mut Toy, view: &mut View<'_>, access: Access, value: Option<u32>) {
    let did = Did::Access(TIMER + access.offset(), value.is_some());
    toy.log.push((did, access.instant().as_ps()));
    match value {
        None => toy.timer.set(RAISED, Digital::LOW),
        Some(value) => {
            let delay = SimDuration::from_ps(u64::from(value.max(1)));
            view.wake_at(Some(access.instant() + delay));
        }
    }
}

/// A clock for the core from `at` on, of a drawn frequency: endless, its edge 0 at `at` or at instant 0, one that ends
/// after up to 60 cycles, or a level, on which the core stands.
fn speed(draws: &mut Draws, at: Instant) -> Digital {
    let hz = [160_000_000, 100_000_000, 48_000_000, 7_000_001];
    let hz = hz[usize::try_from(draws.below(4)).expect("an index")];
    let from = |hz, anchor| Clock::new(Freq::from_hz(hz).expect("a frequency"), anchor);
    match draws.below(8) {
        0 | 1 => Digital::clock(from(hz, at)),
        2..=4 => Digital::clock(from(hz, Instant::from_ps(0))),
        5 | 6 => train(from(2 * hz, at), 1, 1 + draws.below(60)),
        _ => Digital::LOW,
    }
}

/// `periods` pulses of `high` ticks, each with a rest of one tick after it, the first at edge 0 of `ticks`.
fn train(ticks: Clock, high: u64, periods: u64) -> Digital {
    let [high, periods] = [high, periods].map(|n| {
        let n = u32::try_from(n).expect("a small count");
        NonZeroU32::new(n).expect("at least 1")
    });
    Digital::periodic(ticks, high, NonZeroU32::MIN, Some(periods), Level::Low)
}

/// A line's signal that moves by itself after `at`: one to four pulses in ticks of 20 MHz, the first up to 100 000 ps
/// ahead.
fn ahead(draws: &mut Draws, at: Instant) -> Digital {
    let first = at + SimDuration::from_ps(1 + draws.below(100_000));
    let ticks = Clock::new(Freq::from_hz(20_000_000).expect("a frequency"), first);
    train(ticks, 1 + draws.below(3), 1 + draws.below(4))
}

/// The model's wake-up: a line moved, at once or ahead, the master started at its instant, the core on another clock or
/// on none, or nothing; and the next one, a few ps, some whole cycles, about a cycle, or far away.
fn tick(toy: &mut Toy, view: &mut View<'_>, at: Instant) {
    toy.log.push((Did::ModelWoke, at.as_ps()));
    let outs = &mut toy.timer;
    match toy.model.below(18) {
        0 | 1 => outs.set(RAISED, Digital::HIGH),
        2 => outs.set(RAISED, Digital::LOW),
        3 => {
            outs.set(RAISED, Digital::HIGH);
            outs.set(RAISED, Digital::LOW);
        }
        4 | 5 => outs.set(STARTS, Digital::HIGH),
        6 => outs.set(STARTS, Digital::LOW),
        7..=10 => outs.set(SPEED, speed(&mut toy.model, at)),
        11..=13 => outs.set(RAISED, ahead(&mut toy.model, at)),
        _ => {}
    }
    let delay = match toy.model.below(4) {
        0 => 1 + toy.model.below(10),
        1 => 6_250 * (1 + toy.model.below(40)),
        2 => 1 + toy.model.below(7_000),
        _ => 1 + toy.model.below(400_000),
    };
    view.wake_at(Some(at + SimDuration::from_ps(delay)));
}

/// The master's next transfer at this wake-up: to its own registers, the refused ones among them, to the model's, to
/// no window, or to the RAM.
fn step(toy: &mut Toy) -> Option<Step> {
    toy.left = toy.left.checked_sub(1)?;
    let word = |addr| Transfer::new(addr, Width::W32).expect("an aligned word");
    let value = u32::try_from(1 + toy.master.below(9_999)).expect("a short delay");
    Some(match toy.master.below(12) {
        0 => Step::Write(word(DMA + HIGH), 1),
        1 => Step::Write(word(DMA + HIGH_REFUSED), 1),
        2 => Step::Write(word(DMA + LOW), 1),
        3 => Step::Write(word(DMA + PULSE), 1),
        4 => Step::Read(word(DMA + LOW_REFUSED)),
        5 => Step::Read(word(NOWHERE)),
        6 => Step::Read(word(TIMER)),
        7 => Step::Write(word(TIMER), value),
        _ => Step::Write(word(RAM + 0x100 + value % 64 * 4), value),
    })
}

/// The master's wake-up: up to three transfers, its line raised or not, and the next one, or none.
fn wake(toy: &mut Toy, view: &mut View<'_>, at: Instant) -> Option<Step> {
    toy.log.push((Did::MasterWoke, at.as_ps()));
    toy.left = toy.master.below(4);
    let delay = SimDuration::from_ps(1 + toy.master.below(90_000));
    view.wake_at((toy.master.below(4) != 0).then(|| at + delay));
    if toy.master.below(9) == 0 {
        toy.dma.set(0, Digital::HIGH);
    }
    step(toy)
}

/// The answer of a transfer: the next, or, after the last, the line raised or not.
fn answer(
    toy: &mut Toy,
    _: &mut View<'_>,
    at: Instant,
    answer: Result<u32, BusFault>,
) -> Option<Step> {
    let did = Did::Answered(answer.is_err());
    toy.log.push((did, at.as_ps()));
    if toy.left == 0 && toy.master.below(5) == 0 {
        toy.dma.set(0, Digital::HIGH);
    }
    step(toy)
}

struct Board;

impl Chip for Board {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Rom<0x1000>>(),
            read: |toy, view, access| sim::memory::read(&mut toy.flash, view, access),
            write: |toy, view, access, value| {
                sim::memory::write(&mut toy.flash, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |toy, view, access| sim::memory::read(&mut toy.ram, view, access),
            write: |toy, view, access, value| sim::memory::write(&mut toy.ram, view, access, value),
        },
        Target {
            base: DMA,
            shape: Shape::of::<Regs>(),
            read: |toy, view, access| dma(toy, view, access, None).map(|()| 0),
            write: |toy, view, access, value| dma(toy, view, access, Some(value)),
        },
        Target {
            base: TIMER,
            shape: Shape::of::<Regs>(),
            read: |toy, view, access| {
                timer(toy, view, access, None);
                Ok(3)
            },
            write: |toy, view, access, value| {
                timer(toy, view, access, Some(value));
                Ok(())
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Dma, 0, Line<0>>(),
        Connection::of::<Timer, RAISED, Line<1>>(),
        Connection::of::<Timer, STARTS, Start>(),
        Connection::of::<Timer, SPEED, Speed>(),
    ];
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[TIMER], tick)];
    const MASTERS: &'static [Master<Toy>] = &[Master {
        target: DMA,
        wake,
        answer,
    }];
}

impl CortexMChip for Board {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Toy) -> &Input<Digital> = |toy| &toy.clock;
    const INTERRUPTS: u16 = 2;
    const LINES: Option<fn(&mut Toy) -> &mut Lines> = Some(|toy| &mut toy.core);
}

/// The lines of the outputs.
const RAISED: usize = 0;
const STARTS: usize = 1;
const SPEED: usize = 2;

/// The master's output, its interrupt line.
struct Dma;

impl Producer<Board> for Dma {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.dma;
}

/// The timer's outputs: its interrupt line, its start of the master, and the core's clock.
struct Timer;

impl Producer<Board> for Timer {
    type Outputs = Outputs<Digital, 3>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TIMER));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.timer;
}

/// The model's word to the master, which wakes at its instant.
struct Start;

impl Consumer<Board> for Start {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.started;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) =
        |_, view, change| view.wake_at(Some(change.at));
}

/// The model's clock into the core's.
struct Speed;

impl Consumer<Board> for Speed {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.clock;
}

/// The program of `seed`: the two interrupts enabled, `SysTick` with a reload of 40 to 239, on for two seeds of three,
/// PRIMASK set for one of five; the model and the master started 3 ps after their stores; then a loop of a sleep, by
/// `WFI` or by `WFE`, and a load that lowers the master's line. Each handler lowers its line, `SysTick`'s pulses the
/// master's.
fn flash(seed: u64) -> Flash {
    let mut code = [
        &mov32(4, DMA)[..],
        &mov32(2, 0xE000_E100),
        &mov32(5, 0xE000_E010),
        &mov32(6, TIMER),
    ]
    .concat();
    let reload = u16::try_from(40 + seed % 200).expect("a short reload");
    // MOVS r3, #3; NVIC_ISER0; MOVS r0, #reload; SYST_RVR; SYST_CVR; MOVS r0, #7.
    code.extend([0x2303, str(3, 2, 0), 0x2000 | reload]);
    code.extend([str(0, 5, 4), str(0, 5, 8), 0x2007]);
    if !seed.is_multiple_of(3) {
        code.push(str(0, 5, 0));
    }
    if seed.is_multiple_of(5) {
        // CPSID i.
        code.push(0xB672);
    }
    code.extend([str(3, 6, 0), str(3, 4, 0)]);
    let sleep = if seed.is_multiple_of(2) {
        0xBF30
    } else {
        0xBF20
    };
    // The sleep; LDR r0, [r4, #LOW]; LDR r0, [r6]; B back to the sleep, -10 from the pc of 4 past it.
    code.extend([sleep, ldr(0, 4, 0x10), ldr(0, 6, 0), 0xE7FB]);
    Flash::table()
        .word(FLASH + 0x40, ISR[0] | 1)
        .word(FLASH + 0x44, ISR[1] | 1)
        .word(FLASH + 4 * 15, (FLASH + 0x280) | 1)
        .code(ENTRY, &code)
        .code(ISR[0], &[ldr(0, 4, 0x10), 0x4770])
        .code(ISR[1], &[ldr(0, 6, 0), 0x4770])
        .code(FLASH + 0x280, &[ldr(0, 4, 0xC), 0x4770])
        .code(handler(3), &[BKPT])
}

/// The machine of `seed`.
fn machine(seed: u64) -> CortexM<Board> {
    let core_clock = clock();
    let mut bus = Bus::<Board>::new(Toy {
        flash: Rom,
        ram: Ram,
        model: Draws::new(seed),
        master: Draws::new(seed + 1_000_000),
        left: 0,
        log: Vec::new(),
        dma: Outputs::new([Digital::LOW]),
        timer: Outputs::new([Digital::LOW, Digital::LOW, core_clock.value()]),
        started: Input::new(Digital::LOW),
        core: Lines::new(),
        clock: core_clock,
    });
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash(seed).0);
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// The end of a run, in ps: about 1 000 cycles at 160 MHz.
const END: u64 = 6_250_000;

/// The chip of `seed` in one run and in slices: of half a cycle, a cycle, and a little more; of five and of 40 cycles,
/// about; and of drawn lengths up to eight cycles.
fn runs_alike(seed: u64) {
    let end = Instant::from_ps(END + seed);
    let mut whole = machine(seed);
    let reached = whole.run_until(end);
    for slice in [
        Some(3_125),
        Some(6_250),
        Some(7_000),
        Some(33_333),
        Some(250_001),
        None,
    ] {
        let (mut cut, mut draws, mut t) = (machine(seed), Draws::new(seed), 0);
        let mut last = Instant::from_ps(0);
        while t < end.as_ps() {
            t += slice.unwrap_or_else(|| 1 + draws.below(50_000));
            last = cut.run_until(Instant::from_ps(t).min(end));
        }
        let (a, b) = (&whole.bus().state().log, &cut.bus().state().log);
        let differs = a.iter().zip(b).position(|(a, b)| a != b);
        let label = format!("seed {seed}, slices of {slice:?}");
        assert_eq!(differs, None, "{label}: the first different entry");
        assert_eq!(a.len(), b.len(), "{label}");
        assert_eq!(
            (cut.cycles(), cut.stop(), last),
            (whole.cycles(), whole.stop(), reached),
            "{label}"
        );
        assert_eq!(cut.state(), whole.state(), "{label}");
        assert!(cut.bus() == whole.bus(), "{label}: the chip");
    }
}

mod a_chip_beside_a_sleep_runs_alike_in_every_slicing {
    use super::runs_alike;

    sim_test_support::test_each!(runs_alike; [
        seed_1 = 1, seed_2 = 2, seed_3 = 3, seed_4 = 4, seed_5 = 5, seed_6 = 6, seed_7 = 7,
        seed_8 = 8, seed_9 = 9, seed_10 = 10, seed_11 = 11, seed_12 = 12, seed_13 = 13,
        seed_14 = 14, seed_15 = 15, seed_16 = 16, seed_17 = 17, seed_18 = 18, seed_19 = 19,
        seed_20 = 20, seed_21 = 21, seed_22 = 22, seed_23 = 23, seed_24 = 24, seed_25 = 25,
        seed_26 = 26, seed_27 = 27, seed_28 = 28, seed_29 = 29, seed_30 = 30, seed_31 = 31,
        seed_32 = 32, seed_33 = 33, seed_34 = 34, seed_35 = 35, seed_36 = 36, seed_37 = 37,
        seed_38 = 38, seed_39 = 39, seed_40 = 40, seed_41 = 41, seed_42 = 42, seed_43 = 43,
        seed_44 = 44, seed_45 = 45, seed_46 = 46, seed_47 = 47, seed_48 = 48,
    ]);
}
