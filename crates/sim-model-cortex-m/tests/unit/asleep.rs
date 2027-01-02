//! A core that sleeps while a master works beside it (specs/architecture/agenda.md, "The run loop"): the master's
//! wake-ups run without a run of the core each, and the first that changes an input of the core ends the sleep at its
//! edge, in one run and in every slicing. The instants are worked out by hand from the cycles of `costs::m4` [100166
//! r0p1-04 Table 3-1] at 160 MHz, 6 250 ps a cycle.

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
use sim_test_support::allocations;

use crate::agenda::{imm, mov32, str};
use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, at, clock, config, handler};

/// The master's target: a write starts it that many picoseconds later.
const DEVICE: u32 = 0x4000_0000;
/// A second target, with no slot: a write or a read of a register raises its line, raises it and is refused, lowers it,
/// or has the model wake at its instant.
const HORN: u32 = 0x4000_1000;
const RAISE: u32 = 0x0;
const REFUSED: u32 = 0x4;
const LOWER: u32 = 0x8;
const ARM: u32 = 0xC;
/// The model's target: a write starts it, as the master's.
const TICK: u32 = 0x4000_2000;
/// The handler of every line.
const ISR: u32 = FLASH + 0x200;
/// The master's period, 16 cycles.
const PERIOD: SimDuration = SimDuration::from_ps(100_000);

/// Which operation raises a line at each third wake-up of the master.
#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    Nobody,
    /// A transfer's callback, taken, or refused after it did.
    Write,
    RefusedWrite,
    RefusedRead,
    /// The master's own functions.
    Wake,
    Answer,
    /// A model that a transfer's reaction arms at its instant, so that it wakes between two of the master's transfers.
    ModelBetween,
    /// A model at its own instant, the master's third.
    Model,
    /// A transfer's callback at the sixth, after the model, at the third, put the core on 80 MHz.
    AfterClock,
}

/// The state: the master's wake-ups and whether its next answer is of its first transfer; the rounds of the core's
/// loop; the lines of the master's target, of the horn, and of the model's; the horn's word to the model; and the
/// core's inputs.
#[derive(Clone, Debug)]
struct Toy {
    flash: Rom<0x1000>,
    ram: Ram<RAM_SIZE>,
    by: By,
    wakes: u32,
    first: bool,
    rounds: u32,
    master: Outputs<Digital, 1>,
    horn: Outputs<Digital, 2>,
    tick: Outputs<Digital, 2>,
    armed: Input<Digital>,
    core: Lines,
    clock: Input<Digital>,
}

/// But for the rounds, which differ between slicings.
impl PartialEq for Toy {
    fn eq(&self, other: &Self) -> bool {
        let of = |toy: &Self| {
            let Self {
                by, wakes, first, ..
            } = *toy;
            (
                (by, wakes, first, toy.armed, toy.core.clone(), toy.clock),
                (toy.master.clone(), toy.horn.clone(), toy.tick.clone()),
            )
        };
        of(self) == of(other)
    }
}

/// A window of registers, callbacks both ways, no bytes.
struct Regs;

impl MemoryView for Regs {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }

    /// Starts the target's model or master.
    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let after = SimDuration::from_ps(u64::from(value));
        view.wake_at(Some(access.instant() + after));
        Ok(())
    }
}

/// An access of the horn's register `register`.
fn horn(toy: &mut Toy, register: u32) -> Result<(), BusFault> {
    match register {
        LOWER => toy.horn.set(RAISED, Digital::LOW),
        ARM => {
            let high = toy.horn.values()[GO] == Digital::HIGH;
            toy.horn.set(GO, Level::from(!high).into());
        }
        _ => toy.horn.set(RAISED, Digital::HIGH),
    }
    if register == REFUSED {
        return Err(BusFault::new());
    }
    Ok(())
}

/// The word transfer at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

/// The master's wake-up: a write of the RAM, or, at each third, the operation that raises the line.
fn wake(toy: &mut Toy, view: &mut View<'_>, at: Instant) -> Option<Step> {
    (toy.wakes, toy.first) = (toy.wakes + 1, true);
    view.wake_at(Some(at + PERIOD));
    let plain = Some(Step::Write(word(RAM + 0x40), 1));
    if !toy.wakes.is_multiple_of(3) {
        return plain;
    }
    match toy.by {
        By::AfterClock if toy.wakes == 3 => plain,
        By::Write | By::AfterClock => Some(Step::Write(word(HORN + RAISE), 1)),
        By::RefusedWrite => Some(Step::Write(word(HORN + REFUSED), 1)),
        By::RefusedRead => Some(Step::Read(word(HORN + REFUSED))),
        By::ModelBetween => Some(Step::Write(word(HORN + ARM), 1)),
        By::Wake => {
            toy.master.set(0, Digital::HIGH);
            None
        }
        By::Nobody | By::Answer | By::Model => plain,
    }
}

/// The answer of a transfer: after the one that arms the model comes one more.
fn answer(toy: &mut Toy, _: &mut View<'_>, _: Instant, _: Result<u32, BusFault>) -> Option<Step> {
    let first = core::mem::take(&mut toy.first) && toy.wakes.is_multiple_of(3);
    match toy.by {
        By::Answer if first => {
            toy.master.set(0, Digital::HIGH);
            None
        }
        By::ModelBetween if first => Some(Step::Write(word(RAM + 0x40), 1)),
        _ => None,
    }
}

/// The model's wake-up: its line, or the core's clock.
fn tick(toy: &mut Toy, _: &mut View<'_>, _: Instant) {
    if toy.by == By::AfterClock {
        toy.tick.set(FASTER, mhz(80));
    } else {
        toy.tick.set(TICKED, Digital::HIGH);
    }
}

/// The clock of `mhz` MHz, edge 0 at instant 0.
fn mhz(mhz: u64) -> Digital {
    let freq = Freq::from_hz(mhz * 1_000_000).expect("a frequency");
    Digital::clock(Clock::new(freq, Instant::from_ps(0)))
}

/// The target of the registers at `base`.
const fn regs(base: u32) -> Target<Toy> {
    Target {
        base,
        shape: Shape::of::<Regs>(),
        read: |_, view, access| sim::memory::read(&mut Regs, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Regs, view, access, value),
    }
}

/// The chip. Where `COUNTED`, the horn's line alone goes into the core, so that nothing but a round of the core's loop
/// asks the chip for its lines while that line keeps still.
struct Board<const COUNTED: bool>;

impl<const COUNTED: bool> Chip for Board<COUNTED> {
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
        regs(DEVICE),
        Target {
            base: HORN,
            shape: Shape::of::<Regs>(),
            read: |toy, _, access| horn(toy, access.offset()).map(|()| 0),
            write: |toy, _, access, _| horn(toy, access.offset()),
        },
        regs(TICK),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = if COUNTED {
        &[Connection::of::<Horn, RAISED, Line<1>>()]
    } else {
        &[
            Connection::of::<Device, 0, Line<0>>(),
            Connection::of::<Horn, RAISED, Line<1>>(),
            Connection::of::<Horn, GO, Go>(),
            Connection::of::<Tick, TICKED, Line<2>>(),
            Connection::of::<Tick, FASTER, Faster>(),
        ]
    };
    const MODELS: &'static [Model<Toy>] = &[Model::at(&[TICK], tick)];
    const MASTERS: &'static [Master<Toy>] = &[Master {
        target: DEVICE,
        wake,
        answer,
    }];
}

impl<const COUNTED: bool> CortexMChip for Board<COUNTED> {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Toy) -> &Input<Digital> = |toy| &toy.clock;
    const INTERRUPTS: u16 = 3;
    // The loop asks it once a round.
    const LINES: Option<fn(&mut Toy) -> &mut Lines> = Some(|toy| {
        toy.rounds += 1;
        &mut toy.core
    });
}

/// The lines of the outputs.
const RAISED: usize = 0;
const GO: usize = 1;
const TICKED: usize = 0;
const FASTER: usize = 1;

/// The master's output, its interrupt line.
struct Device;

impl<const COUNTED: bool> Producer<Board<COUNTED>> for Device {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DEVICE));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.master;
}

/// The horn's outputs: its interrupt line, and its word to the model.
struct Horn;

impl<const COUNTED: bool> Producer<Board<COUNTED>> for Horn {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(HORN));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.horn;
}

/// The model's outputs: its interrupt line, and the core's clock.
struct Tick;

impl<const COUNTED: bool> Producer<Board<COUNTED>> for Tick {
    type Outputs = Outputs<Digital, 2>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TICK));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.tick;
}

/// The horn's word: the model wakes at that instant.
struct Go;

impl<const COUNTED: bool> Consumer<Board<COUNTED>> for Go {
    type Value = Digital;
    const MODEL: Option<ModelId> = Some(ModelId::Target(TICK));
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.armed;
    const REACTION: fn(&mut Toy, &mut View<'_>, Change<Digital>) =
        |_, view, change| view.wake_at(Some(change.at));
}

/// The model's clock into the core's.
struct Faster;

impl<const COUNTED: bool> Consumer<Board<COUNTED>> for Faster {
    type Value = Digital;
    const MODEL: Option<ModelId> = None;
    const INPUT: fn(&mut Toy) -> &mut Input<Digital> = |toy| &mut toy.clock;
}

/// The cycle of the store that starts the master, with nothing before it: five words in r1, r2, and r4 to r6, 10
/// cycles; two MOVS of 1; and the store of `NVIC_ISER0`, 2.
const START: u64 = 14;

/// The machine: r4 the device, r5 the model's target, r6 the horn, r2 `NVIC_ISER0`, and r3 1; the three interrupts
/// enabled; `before`; the master started 1 ps after its store, and, where the model works, the model, whose store is 2
/// cycles after the master's, for the master's third wake-up; then `sleep`. The handler of every line is `isr`.
fn machine<const COUNTED: bool>(
    by: By,
    before: &[u16],
    sleep: &[u16],
    isr: &[u16],
) -> CortexM<Board<COUNTED>> {
    let mut bus = Bus::<Board<COUNTED>>::new(Toy {
        flash: Rom,
        ram: Ram,
        by,
        wakes: 0,
        first: false,
        rounds: 0,
        master: Outputs::new([Digital::LOW]),
        horn: Outputs::new([Digital::LOW; 2]),
        tick: Outputs::new([Digital::LOW, mhz(160)]),
        armed: Input::new(Digital::LOW),
        core: Lines::new(),
        clock: clock(),
    });
    let mut code = [
        &mov32(4, DEVICE)[..],
        &mov32(2, 0xE000_E100),
        &mov32(6, HORN),
        &mov32(5, TICK),
        &mov32(1, 200_001 - 2 * 6_250),
    ]
    .concat();
    // MOVS r3, #7; STR r3, [r2]; MOVS r3, #1 (T1, §C2.4.119 and §C2.4.183).
    code.extend([0x2307, str(3, 2, 0), 0x2301]);
    code.extend(before);
    code.push(str(3, 4, 0));
    let models = [By::Model, By::AfterClock].contains(&by);
    code.push(if models { str(1, 5, 0) } else { NOP });
    code.extend(sleep);
    let mut flash = Flash::table().code(ENTRY, &code).code(ISR, isr);
    for n in 0..3 {
        flash = flash.word(FLASH + 0x40 + 4 * n, ISR | 1);
    }
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// `NOP` (T1, §C2.4.133).
const NOP: u16 = 0xBF00;
/// `WFI; B` back to it, and `WFE; B` back to it (T1, §C2.4.304 and §C2.4.303; T2, §C2.4.19).
const WFI: &[u16] = &[0xBF30, 0xE7FD];
const WFE: &[u16] = &[0xBF20, 0xE7FD];

/// `STR r3, [r6, #LOWER]; BX lr` (T1, §C2.4.183 and §C2.4.29).
fn lowers() -> [u16; 2] {
    [str(3, 6, imm(LOWER)), 0x4770]
}

/// The machine of `new` at `end` or at its stop, in one run, which ends as the runs in each slicing do.
fn slept<const COUNTED: bool>(
    new: impl Fn() -> CortexM<Board<COUNTED>>,
    end: Instant,
) -> CortexM<Board<COUNTED>> {
    let mut whole = new();
    whole.run_until(end);
    for slice in [6_250, 7_000, 33_333] {
        let (mut cut, mut t) = (new(), 0);
        while cut.stop().is_none() && t < end.as_ps() {
            t = (t + slice).min(end.as_ps());
            cut.run_until(Instant::from_ps(t));
        }
        assert_eq!(
            (cut.stop(), cut.cycles()),
            (whole.stop(), whole.cycles()),
            "in slices of {slice} ps"
        );
        assert_eq!(cut.state(), whole.state(), "in slices of {slice} ps");
        assert!(cut.bus() == whole.bus(), "the chip in slices of {slice} ps");
    }
    whole
}

/// The master starts 1 ps after cycle 14 and wakes for the third time 32 cycles later, at 287 501 ps. Whoever raises
/// the line there, the core wakes at the next edge, cycle 47; the entry takes 12 cycles and the handler's BKPT 1. A
/// core that sleeps by `WFI` or by `WFE`.
fn wakes_at_its_edge(by: By) {
    for sleep in [WFI, WFE] {
        let core = slept(|| machine::<false>(by, &[], sleep, &[BKPT]), at(1_000));
        assert_eq!(core.stop().map(|stop| stop.pc), Some(ISR));
        assert_eq!(core.cycles().get(), START + 33 + 12 + 1);
        assert_eq!(core.bus().state().wakes, 3);
    }
}

sim_test_support::test_each!(wakes_at_its_edge; [
    a_write_that_raises_a_line_ends_a_sleep_at_its_edge = By::Write,
    a_refused_write_that_raises_a_line_ends_a_sleep_at_its_edge = By::RefusedWrite,
    a_refused_read_that_raises_a_line_ends_a_sleep_at_its_edge = By::RefusedRead,
    a_master_s_wake_that_raises_a_line_ends_a_sleep_at_its_edge = By::Wake,
    a_master_s_answer_that_raises_a_line_ends_a_sleep_at_its_edge = By::Answer,
    a_model_between_two_transfers_that_raises_a_line_ends_a_sleep_at_its_edge = By::ModelBetween,
    a_model_that_raises_a_line_ends_a_sleep_at_its_edge = By::Model,
]);

/// The rounds of the core's loop don't grow with the master's wake-ups while the core sleeps: as many in 200 000 cycles
/// as in 2 000. The chip's one line keeps still, so only a round asks for the lines.
#[test]
fn a_sleeping_core_makes_no_round_per_wake_up() {
    let rounds = [2_000, 200_000].map(|cycles: u32| {
        let mut core = machine::<true>(By::Nobody, &[], WFI, &[BKPT]);
        core.run_until(at(cycles.into()));
        let toy = core.bus().state();
        assert!(toy.wakes > cycles / 17, "{}", toy.wakes);
        toy.rounds
    });
    assert_eq!(rounds[0], rounds[1]);
    assert!(rounds[0] < 8, "{rounds:?}");
}

/// PRIMASK holds the interrupt back, and `WFI` ends all the same [DDI0553 rB.z §B2.1 p.63]: with `CPSID i`, 2 cycles
/// more before the start, the core wakes at cycle 49 and halts at the `BKPT` after its `WFI`, with no interrupt taken.
#[test]
fn a_line_that_primask_masks_ends_a_wfi_and_takes_no_interrupt() {
    let sleep = [WFI[0], BKPT];
    let new = || machine::<false>(By::Write, &[0xB672], &sleep, &[BKPT]);
    let core = slept(new, at(1_000));
    assert_eq!(
        core.stop().map(|stop| stop.at),
        Some(at(START + 2 + 33 + 1))
    );
    assert_eq!((core.state().ipsr, core.bus().state().wakes), (0, 3));
}

/// A BASEPRI that masks the interrupt keeps the core asleep: the line rises at the third wake-up, and the master goes on
/// to the end, 2 000 cycles, a wake-up each 16 from cycle 21 on: `NVIC_IPR0` all 0x80, and BASEPRI 0x40, by two words
/// of 2 cycles, a store of 2, a MOVS of 1, and an MSR of 2 before the start.
#[test]
fn a_line_that_basepri_masks_leaves_the_core_asleep() {
    // STR.W r0, [r2, #0x300]; MOVS r0, #0x40; MSR BASEPRI, r0 (T3, §C2.4.183; T1, §C2.4.119; §C2.4.127).
    let mut before = mov32(0, 0x8080_8080).to_vec();
    before.extend([0xF8C2, 0x0300, 0x2040, 0xF380, 0x8811]);
    let new = || machine::<false>(By::Write, &before, WFI, &[BKPT]);
    let core = slept(new, at(2_000));
    assert_eq!((core.stop(), core.state().ipsr), (None, 0));
    let started = START + 2 + 2 + 1 + 2;
    let wakes = u32::try_from((2_000 - started - 1) / 16 + 1).expect("few wake-ups");
    assert_eq!(core.bus().state().wakes, wakes);
    assert_eq!(core.bus().state().horn.values()[RAISED], Digital::HIGH);
}

/// A clock that ends while the core sleeps leaves the chip's time to the master: after the last of 40 rises the core
/// uses no cycle, so the line that the third wake-up raises, at cycle 46 of an endless clock, wakes it no more, and the
/// wake-ups, each 16 cycles from cycle 14 on, go on to the end.
#[test]
fn a_clock_that_ends_beside_a_sleep_stops_the_core_and_not_the_master() {
    let one = NonZeroU32::MIN;
    let double = Clock::new(Freq::from_hz(320_000_000).expect("not 0"), at(0));
    let forty = Digital::periodic(double, one, one, NonZeroU32::new(40), Level::Low);
    let new = || {
        let mut core = machine::<false>(By::Write, &[], WFI, &[BKPT]);
        core.drive(|toy| toy.tick.set(FASTER, forty));
        core
    };
    let core = slept(new, at(1_000));
    assert_eq!((core.stop(), core.state().ipsr), (None, 0));
    assert_eq!(core.cycles().get(), 40);
    let wakes = u32::try_from((1_000 - START - 1) / 16 + 1).expect("few wake-ups");
    assert_eq!(core.bus().state().wakes, wakes);
}

/// A clock that ends while the core sleeps, after 40 rises, and then the model's, 80 MHz, at 287 501 ps, edge 0 at
/// instant 0: the core stands at the model's instant and goes on from that clock's next edge, 300 000 ps, edge 24, not
/// from the first after its last rise. The master's sixth wake-up, at 587 501 ps, raises the line, taken at edge 48, 24
/// cycles on.
#[test]
fn a_clock_that_starts_after_one_that_ended_beside_a_sleep_counts_from_its_change() {
    let one = NonZeroU32::MIN;
    let double = Clock::new(Freq::from_hz(320_000_000).expect("not 0"), at(0));
    let forty = Digital::periodic(double, one, one, NonZeroU32::new(40), Level::Low);
    let new = || {
        let mut core = machine::<false>(By::AfterClock, &[], WFI, &[BKPT]);
        core.drive(|toy| toy.tick.set(FASTER, forty));
        core
    };
    let core = slept(new, at(1_000));
    assert_eq!(core.stop().map(|stop| stop.pc), Some(ISR));
    assert_eq!(core.cycles().get(), 40 + 24 + 12 + 1);
    assert_eq!(core.bus().state().wakes, 7);
}

/// Each sleep ends in a handler that halts the core: while it is halted the chip stands still, and resumed it lowers the
/// line, returns, sleeps again, and halts at the third wake-up after, 48 cycles later, in every slicing.
#[test]
fn a_halt_between_two_sleeps_stands_the_master_still() {
    let isr = [&[BKPT][..], &lowers()].concat();
    for slice in [100_000_000, 6_250, 7_000, 33_333] {
        let mut core = machine::<false>(By::Write, &[], WFI, &isr);
        let (mut t, mut halts) = (0, Vec::new());
        while halts.len() < 5 {
            t += slice;
            core.run_until(Instant::from_ps(t));
            if core.stop().is_some() {
                let wakes = core.bus().state().wakes;
                core.run_until(Instant::from_ps(t + 1_000_000));
                assert_eq!(core.bus().state().wakes, wakes, "a halted core's chip");
                halts.push((core.cycles().get(), wakes));
                core.resume(ISR + 2).expect("a halted core");
                t = 6_250 * core.cycles().get();
            }
        }
        let want = [(60, 3), (108, 6), (156, 9), (204, 12), (252, 15)];
        assert_eq!(halts, want, "in slices of {slice} ps");
    }
}

/// `SysTick`'s wrap between two of the master's wake-ups ends the sleep at its cycle: with a reload of 99, by a store at
/// cycle 22, it wraps at 122, and the handler halts 13 later. The master, started at cycle 24, woke 7 times by then, at
/// 24 to 120, and next at 136.
#[test]
fn a_wrap_between_two_wake_ups_ends_the_sleep_at_its_cycle() {
    // r0 `SYST_CSR`; MOVS r7, #99; STR r7 to `SYST_RVR` and to `SYST_CVR`; MOVS r7, #7; STR r7 to `SYST_CSR`.
    let mut before = mov32(0, 0xE000_E010).to_vec();
    before.extend([0x2763, str(7, 0, 4), str(7, 0, 8), 0x2707, str(7, 0, 0)]);
    for sleep in [WFI, WFE] {
        let new = || machine::<false>(By::Nobody, &before, sleep, &[BKPT]);
        let core = slept(new, at(1_000));
        let stop = core.stop().expect("the tick's handler halts");
        assert_eq!((stop.pc, stop.at), (handler(15), at(122 + 12 + 1)));
        assert_eq!(core.bus().state().wakes, 7);
    }
}

/// The model puts the core on 80 MHz while it sleeps, at 287 501 ps: the core comes to cycle 47, 293 750 ps, and goes on
/// from that clock's next edge, 300 000 ps, edge 24. The master's sixth wake-up, at 587 501 ps, raises the line, taken
/// at edge 48, 24 cycles on. The seventh, at 687 501 ps, falls into the entry's 12 cycles, to 750 000 ps.
#[test]
fn a_change_of_the_core_s_clock_beside_a_sleep_starts_a_stretch_at_its_edge() {
    let new = || machine::<false>(By::AfterClock, &[], WFI, &[BKPT]);
    let core = slept(new, at(1_000));
    assert_eq!(core.stop().map(|stop| stop.pc), Some(ISR));
    assert_eq!(core.cycles().get(), START + 33 + 24 + 12 + 1);
    assert_eq!(core.bus().state().wakes, 7);
}

/// A host's `run_until` that ends between two wake-ups leaves the sleep there: the master woke once by cycle 30, its
/// second wake-up 1 ps past it, and twice by cycle 31; the run reaches each instant asked for.
#[test]
fn a_run_that_ends_between_two_wake_ups_makes_those_before_it() {
    let mut core = machine::<false>(By::Nobody, &[], WFI, &[BKPT]);
    for (cycle, wakes) in [(29, 1), (30, 1), (31, 2), (46, 2), (47, 3)] {
        assert_eq!(core.run_until(at(cycle)), at(cycle));
        assert_eq!(core.bus().state().wakes, wakes, "by cycle {cycle}");
    }
    let next = Instant::from_ps(6_250 * (START + 48) + 1);
    assert_eq!(core.bus().head(), Some(next));
}

/// The wake-ups beside a sleep, and the delivery after a quick store, the handler's that lowers the line, allocate
/// nothing once warm.
#[test]
fn a_sleep_beside_a_master_and_a_quick_delivery_allocate_nothing() {
    let mut core = machine::<false>(By::Write, &[], WFI, &lowers());
    core.run_until(at(5_000));
    let before = core.bus().state().wakes;
    let counted = allocations(|| {
        core.run_until(at(50_000));
    });
    assert_eq!(counted, 0);
    assert!(core.bus().state().wakes > before + 2_000);
    assert_eq!(core.bus().state().horn.values()[RAISED], Digital::LOW);
}
