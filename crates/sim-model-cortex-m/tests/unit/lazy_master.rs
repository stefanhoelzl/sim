//! A core beside a master whose transfers are lazy (specs/architecture/interceptors.md, "The catch-ups"): its units
//! come due with no wake-up, and its interceptor moves them where something looks. A program and its transfers are
//! functions of a seed, the same on every run: loads and stores of every width, split ones, `LDM` and `STM`, frames of
//! interrupts in a transfer's output, starts, stops, and reads of the count. The oracle is the same master made eager,
//! also on a chip that lists no interceptor, whose core reads and writes memory in its generated code: every register
//! access at its instant and value, the memories at each return to host code, and the core's end are equal, in one run
//! and in slices. No transfer writes into code.

use core::ops::Range;

use sim::memory::{
    Access, AddressRange, Bus, BusFault, Bytes, CallbackRange, Chip, Connection, Interceptor,
    Master, MemoryView, ModelId, Producer, Shape, Step, Target, Transfer, View, Width,
};
use sim::signal::{Digital, Input, Outputs};
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_engine::__private::stats;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::{CortexM, CortexMChip, Line, Lines};

use crate::agenda::{imm, ldr, mov32, str};
use crate::random_sleeps::Draws;
use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, STACK, at, clock, config};

const DMA: u32 = 0x4000_0000;

/// The registers: a write of `GO` starts the transfer that its value names, one of `ACK` lowers the line, one of `STOP`
/// stops the transfer; a read of `COUNT` answers the units moved.
const GO: u32 = 0x0;
const COUNT: u32 = 0x4;
const STOP: u32 = 0x8;
const ACK: u32 = 0xC;

/// The data: 0x100 bytes to copy from, in the RAM and in the flash, and the outputs, one of them where the interrupts'
/// frames go.
const DATA: u32 = RAM + 0x4000;
const CONSTANTS: u32 = FLASH + 0x800;
const BUFFER: u32 = DATA + 0x100;
const FRAMES: u32 = STACK - 0x60;

/// The handler of the line's interrupt.
const ISR: u32 = FLASH + 0x200;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Copier {
    on: bool,
    start: Option<u32>,
    stop: bool,
    started: u64,
    every: u64,
    units: u32,
    moved: u32,
    from: u32,
    to: u32,
    lazy: bool,
}

impl Copier {
    /// The transfer that `named` names, from `now` on: 1 to 24 words, one every 1 to 16 half cycles.
    fn of(named: u32, now: Instant) -> Self {
        let from = if named & 1 == 0 { DATA } else { CONSTANTS };
        let to = if named & 2 == 0 { BUFFER } else { FRAMES };
        Self {
            on: true,
            started: now.as_ps(),
            every: 3_125 * u64::from(1 + (named >> 2) % 16),
            units: 1 + (named >> 4) % 24,
            from,
            to,
            ..Self::default()
        }
    }

    const fn at(&self, unit: u32) -> Instant {
        Instant::from_ps(self.started + self.every * unit as u64)
    }

    const fn next(&self) -> (u32, u32) {
        (self.from + 4 * self.moved, self.to + 4 * self.moved)
    }

    /// Its output, both ways, and the writes of its input.
    fn ranges(&self) -> [AddressRange; 2] {
        [(self.to, true), (self.from, false)].map(|(base, read)| AddressRange {
            start: base.into(),
            end: u64::from(base) + 4 * u64::from(self.units),
            read,
            write: true,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    flash: Rom<0x1000>,
    ram: Ram<RAM_SIZE>,
    lazy: bool,
    copier: Copier,
    /// Whether the transfer being made is a unit's read.
    reading: bool,
    /// Each access of a register, by its instant, offset, and value, and each end.
    log: Vec<(u64, u32, u32)>,
    lazies: u32,
    called: u32,
    line: Outputs<Digital, 1>,
    core: Lines,
    clock: Input<Digital>,
}

impl Toy {
    fn release(&mut self, view: &mut View<'_>) {
        if core::mem::take(&mut self.copier.lazy) {
            for range in self.copier.ranges() {
                view.release(range);
            }
        }
    }

    /// The transfer that starts is lazy where the chip's are: its ranges.
    fn set(&mut self, view: &mut View<'_>) {
        self.copier.lazy = self.lazy;
        self.lazies += u32::from(self.lazy);
        for range in self.copier.ranges().into_iter().filter(|_| self.lazy) {
            view.intercept(range);
        }
    }

    fn wake(&mut self, view: &mut View<'_>, now: Instant) -> Option<Step> {
        if core::mem::take(&mut self.copier.stop) {
            self.release(view);
            self.copier.on = false;
        }
        if let Some(named) = self.copier.start {
            self.release(view);
            self.copier = Copier::of(named, now);
            self.set(view);
        }
        let copier = self.copier;
        if copier.lazy && copier.at(copier.units) == now {
            assert_eq!(copier.moved, copier.units, "caught up before its end");
            self.release(view);
            self.end(now);
        } else if copier.on && !copier.lazy && copier.at(copier.moved + 1) == now {
            self.reading = true;
            return Some(Step::Read(word(copier.next().0)));
        }
        self.plan(view);
        None
    }

    fn answer(
        &mut self,
        view: &mut View<'_>,
        now: Instant,
        got: Result<u32, BusFault>,
    ) -> Option<Step> {
        let value = got.expect("a transfer in memory");
        if core::mem::take(&mut self.reading) {
            return Some(Step::Write(word(self.copier.next().1), value));
        }
        self.copier.moved += 1;
        if self.copier.moved == self.copier.units {
            self.end(now);
        }
        self.plan(view);
        None
    }

    fn end(&mut self, now: Instant) {
        self.copier.on = false;
        self.line.set(0, Digital::HIGH);
        self.log.push((now.as_ps(), 0x100, self.copier.moved));
    }

    /// The slot: the next unit, or a lazy transfer's end.
    fn plan(&self, view: &mut View<'_>) {
        let copier = self.copier;
        let next = if copier.lazy {
            copier.units
        } else {
            copier.moved + 1
        };
        view.wake_at(copier.on.then(|| copier.at(next)));
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        self.called += 1;
        let copier = &mut self.copier;
        let asked = copier.stop || copier.start.is_some();
        while copier.on
            && !asked
            && copier.moved < copier.units
            && copier.at(copier.moved + 1) <= through
        {
            let (from, to) = copier.next();
            let value = bytes.load(from, Width::W32).expect("plain bytes");
            bytes.store(to, Width::W32, value).expect("plain bytes");
            copier.moved += 1;
        }
    }
}

fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

/// 16 bytes of registers, callbacks both ways, no bytes.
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
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The chip, its interceptor listed or not.
struct Board<const LISTED: bool>;

impl<const LISTED: bool> Chip for Board<LISTED> {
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
            read: |toy, _, access| {
                let moved = toy.copier.moved;
                let at = access.instant().as_ps();
                toy.log.push((at, access.offset(), moved));
                Ok(moved)
            },
            write: |toy, view, access, value| {
                let at = access.instant().as_ps();
                toy.log.push((at, access.offset(), value));
                match access.offset() {
                    GO => toy.copier.start = Some(value),
                    STOP => toy.copier.stop = true,
                    _ => {
                        toy.line.set(0, Digital::LOW);
                        return Ok(());
                    }
                }
                view.wake_at(Some(access.instant().into()));
                Ok(())
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<End, 0, Line<0>>()];
    const MASTERS: &'static [Master<Toy>] = &[Master {
        target: DMA,
        wake: Toy::wake,
        answer: Toy::answer,
    }];
    const INTERCEPTORS: &'static [Interceptor<Toy>] = if LISTED {
        &[Interceptor {
            target: DMA,
            catch_up: Toy::catch_up,
        }]
    } else {
        &[]
    };
}

impl<const LISTED: bool> CortexMChip for Board<LISTED> {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Toy) -> &Input<Digital> = |toy| &toy.clock;
    const INTERRUPTS: u16 = 1;
    const LINES: Option<fn(&mut Toy) -> &mut Lines> = Some(|toy| &mut toy.core);
}

/// The master's output, its interrupt line.
struct End;

impl<const LISTED: bool> Producer<Board<LISTED>> for End {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DMA));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

/// The next instruction of a program: r4 holds the device, r5 the source, r6 one output, and `sp` lies past the other;
/// r0 to r3 are free.
fn instruction(draws: &mut Draws) -> Vec<u16> {
    let mut below = |n: u64| u16::try_from(draws.below(n)).expect("a small number");
    let (rt, at) = (below(4), below(32));
    // The base: the source, or the output.
    let base = 5 + below(2);
    match below(16) {
        0 | 1 => vec![0x2000 | rt << 8 | below(256), str(rt, 4, imm(GO))],
        2 => vec![ldr(rt, 4, imm(COUNT))],
        3 if below(3) == 0 => vec![str(rt, 4, imm(STOP))],
        // LDR, STR, LDRH, STRH, LDRB, and STRB (T1, §C2.4.78, .183, .87, .194, .80, .187).
        3 | 4 => vec![ldr(rt, base, 4 * (at % 24))],
        5 => vec![str(rt, base, 4 * (at % 24))],
        6 => vec![0x8800 | at << 6 | base << 3 | rt],
        7 => vec![0x8000 | at << 6 | base << 3 | rt],
        8 => vec![0x7800 | at << 6 | base << 3 | rt],
        9 => vec![0x7000 | at << 6 | base << 3 | rt],
        // LDR.W and STR.W of 12 bits' offset (T3, §C2.4.78, .183), off a word.
        10 => vec![0xF8D0 | base, rt << 12 | (4 * (at % 20) + 1 + below(3))],
        11 => vec![0xF8C0 | base, rt << 12 | (4 * (at % 20) + 1 + below(3))],
        // LDM.W and STM.W of r0 to r3 (T2, §C2.4.72, .181).
        12 => vec![0xE890 | base, 0x000F],
        13 => vec![0xE880 | base, 0x000F],
        // PUSH and POP of r0 to r3 (T1, §C2.4.131, .127).
        14 => vec![0xB40F, 0xBC0F],
        // ADDS r0, r0, rt (T1, §C2.4.3), and NOP.
        _ => [vec![0x1800 | rt << 6], vec![0xBF00; usize::from(at)]].concat(),
    }
}

/// The registers of every program, and the interrupt enabled.
fn setup() -> Vec<u16> {
    [
        &mov32(4, DMA)[..],
        &mov32(5, DATA),
        &mov32(6, BUFFER),
        &mov32(2, 0xE000_E100),
        &[0x2301, str(3, 2, 0), 0x2704],
    ]
    .concat()
}

/// The program of `seed`: the interrupt enabled, then four rounds of 30 instructions and a halt.
fn program(seed: u64) -> Vec<u16> {
    let mut draws = Draws::new(seed);
    let mut code = setup();
    let start = i32::try_from(code.len()).expect("a short program");
    for _ in 0..30 {
        code.extend(instruction(&mut draws));
    }
    // SUBS r7, #1; BEQ past the B; B back to the start; BKPT.
    code.extend([0x3F01, 0xD000]);
    let end = i32::try_from(code.len()).expect("a short program");
    let back = u16::try_from((start - end - 2) & 0x7FF).expect("11 bits");
    code.extend([0xE000 | back, BKPT]);
    code
}

/// The machine of `seed`.
fn machine<const LISTED: bool>(seed: u64, lazy: bool) -> CortexM<Board<LISTED>> {
    machine_of(&program(seed), lazy)
}

/// The machine of the program `code`.
fn machine_of<const LISTED: bool>(code: &[u16], lazy: bool) -> CortexM<Board<LISTED>> {
    let mut bus = Bus::<Board<LISTED>>::new(Toy {
        flash: Rom,
        ram: Ram,
        lazy,
        copier: Copier::default(),
        reading: false,
        log: vec![],
        lazies: 0,
        called: 0,
        line: Outputs::new([Digital::LOW]),
        core: Lines::new(),
        clock: clock(),
    });
    // The handler: LDR r1, [r6]; STR r0, [r4, #ACK]; BX lr.
    let mut flash = Flash::table()
        .word(FLASH + 0x40, ISR | 1)
        .code(ISR, &[ldr(1, 6, 0), str(0, 4, imm(ACK)), 0x4770])
        .code(ENTRY, code);
    for k in 0..24 {
        flash = flash.word(CONSTANTS + 4 * k, 0xC0C0_0000 + k);
    }
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let ram = bus.view_mut(RAM).expect("the RAM has a view");
    let at = usize::try_from(DATA - RAM).expect("an offset");
    for (byte, k) in ram[at..at + 0x200].iter_mut().zip(0_u8..=255) {
        *byte = k;
    }
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// The words of the data and of the stack's top.
fn look<const LISTED: bool>(core: &CortexM<Board<LISTED>>) -> Vec<u8> {
    let ram = core.bus().view(RAM).expect("the RAM has a view");
    let part = |base: u32, len: usize| {
        let at = usize::try_from(base - RAM).expect("an offset");
        &ram[at..at + len]
    };
    [part(DATA, 0x200), part(STACK - 0x100, 0x100)].concat()
}

/// What a run showed: the memories at each return, the log, the state of the core, and the cycles.
#[derive(Debug, PartialEq)]
struct Ran {
    looks: Vec<Vec<u8>>,
    log: Vec<(u64, u32, u32)>,
    state: String,
    cycles: u64,
    halted: bool,
}

/// The run of `seed` in slices of `slice` ps, and how many transfers were lazy and how often the interceptor was called.
fn run<const LISTED: bool>(seed: u64, lazy: bool, slice: u64) -> (Ran, [u32; 2]) {
    let mut core = machine::<LISTED>(seed, lazy);
    let (mut looks, mut t) = (vec![], 0);
    while core.stop().is_none() && t < 60_000_000 {
        t += slice;
        core.run_until(Instant::from_ps(t));
        looks.push(look(&core));
    }
    let state = core.bus().state();
    let ran = Ran {
        looks,
        log: state.log.clone(),
        state: format!("{:?}", core.state()),
        cycles: core.cycles().get(),
        halted: core.stop().is_some(),
    };
    (ran, [state.lazies, state.called])
}

/// The program of `seed`: a test each, so that each stays far from the watchdog's limit under coverage.
fn check(seed: u64) {
    let (mut lazies, mut called) = (0, 0);
    for slice in [60_000_000, 33_333, 250_001] {
        let (eager, _) = run::<true>(seed, false, slice);
        assert!(eager.halted, "a halt");
        let (lazy, counts) = run::<true>(seed, true, slice);
        let (inline, _) = run::<false>(seed, false, slice);
        let first = |ran: &Ran| ran.log.iter().zip(&eager.log).position(|(a, b)| a != b);
        let label = format!("slices of {slice}");
        assert_eq!(first(&lazy), None, "{label}: the first other entry");
        assert!(lazy == eager, "{label}: lazy");
        assert!(inline == eager, "{label}: with no interceptor listed");
        (lazies, called) = (lazies + counts[0], called + counts[1]);
    }
    // A quarter of what four seeds must reach together: more than 20 transfers and 100 calls.
    assert!(
        lazies > 5 && called > 25,
        "{lazies} transfers, {called} calls"
    );
}

mod lazy_as_eager {
    use super::check;
    sim_test_support::test_each!(check; [
        seed_1 = 1, seed_2 = 2, seed_3 = 3, seed_4 = 4, seed_5 = 5, seed_6 = 6, seed_7 = 7, seed_8 = 8,
        seed_9 = 9, seed_10 = 10, seed_11 = 11, seed_12 = 12, seed_13 = 13, seed_14 = 14, seed_15 = 15, seed_16 = 16,
        seed_17 = 17, seed_18 = 18, seed_19 = 19, seed_20 = 20, seed_21 = 21, seed_22 = 22, seed_23 = 23, seed_24 = 24,
        seed_25 = 25, seed_26 = 26, seed_27 = 27, seed_28 = 28, seed_29 = 29, seed_30 = 30, seed_31 = 31, seed_32 = 32,
        seed_33 = 33, seed_34 = 34, seed_35 = 35, seed_36 = 36, seed_37 = 37, seed_38 = 38, seed_39 = 39, seed_40 = 40,
        seed_41 = 41, seed_42 = 42, seed_43 = 43, seed_44 = 44, seed_45 = 45, seed_46 = 46, seed_47 = 47, seed_48 = 48,
    ]);
}

/// A cut at every cycle: one program.
#[test]
fn a_program_cut_at_every_cycle() {
    let (eager, _) = run::<true>(1, false, 6_250);
    let (lazy, _) = run::<true>(1, true, 6_250);
    assert_eq!(lazy, eager);
}

/// A clone of the bus in the middle of a lazy transfer has its ranges: moved on by host code alone, it makes every unit
/// due; and the core runs on beside it, to the halt and the bytes of a run that nothing cloned.
#[test]
fn a_clone_in_the_middle_of_a_transfer_goes_on_by_itself() {
    let mut core = machine::<true>(2, true);
    let mut t = 0;
    while !core.bus().state().copier.lazy {
        t += 6_250;
        core.run_until(Instant::from_ps(t));
        assert!(core.stop().is_none(), "a lazy transfer before the halt");
    }
    let mut clone = core.bus().clone();
    assert_eq!(clone, *core.bus());
    let Copier { units, .. } = clone.state().copier;
    let last = clone.state().copier.at(units - 1);
    clone.wake(last);
    assert_eq!(clone.state().copier.moved, units - 1);
    assert_ne!(core.bus().state().copier.moved, units - 1);
    core.run_until(Instant::from_ps(60_000_000));
    let mut whole = machine::<true>(2, true);
    whole.run_until(Instant::from_ps(60_000_000));
    assert!(core.stop().is_some(), "a halt");
    // The calls of the interceptor alone differ, with the slices.
    assert_eq!(core.bus().state().log, whole.bus().state().log);
    assert_eq!(
        (core.cycles(), core.state()),
        (whole.cycles(), whole.state())
    );
    assert_eq!(look(&core), look(&whole));
}

/// The loop of [`compiles_nothing`], from `start` on: the core's clock has its edge 0 there.
fn looping_from(start: Instant) -> CortexM<Board<true>> {
    // MOVS r0, #0xC8, 13 words, one every 1.5 cycles; STR r0, [r4, #GO]; a MOVS and 16 NOPs; B back to the first.
    let mut looped = setup();
    looped.extend([0x20C8, str(0, 4, imm(GO)), 0x2101]);
    looped.extend([0xBF00; 16]);
    looped.push(0xE7EB);
    let mut bus = machine_of::<true>(&looped, true).bus().clone();
    let freq = Freq::from_hz(160_000_000).expect("160 MHz is a frequency");
    bus.state_mut().clock = Input::new(Digital::clock(Clock::new(freq, start)));
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// Slices of a loop that starts a lazy transfer again and again, warm: host code goes on with a range standing and units
/// due, whose bytes the bus writes there, and nothing is compiled again. 499 returns, the one `n` at cycle 97 x `n`,
/// from 501 to 999, those of `share` in one test, so that each stays far from the watchdog's limit.
///
/// The loop takes [`LOOP`] cycles, so a core that starts a whole number of loops later is at each return where one that
/// starts at instant 0 is, but for its count of cycles. It starts no earlier than the share's warm-up needs: as many
/// returns as the loop has cycles, which, 97 and 52 coprime, stop at each of them once.
fn compiles_nothing(share: Range<u64>) {
    let warm = share.start - LOOP..share.start;
    let mut core = looping_from(at(97 * warm.start / LOOP * LOOP));
    let slices = |core: &mut CortexM<Board<true>>, returns: Range<u64>| {
        let mut moved = 0;
        for n in returns {
            core.run_until(at(97 * n));
            let copier = core.bus().state().copier;
            moved += u32::from(copier.lazy && copier.moved > 0);
        }
        moved
    };
    slices(&mut core, warm);
    let compiled = |core: &CortexM<Board<true>>| {
        let stats = stats(translator(core));
        (stats.blocks, stats.flushes)
    };
    let before = compiled(&core);
    let moved = slices(&mut core, share);
    assert_eq!(compiled(&core), before);
    // A tenth of what the 499 returns must reach together: more than 100.
    assert!(moved > 10, "{moved} returns in a transfer");
}

/// The cycles of the loop, by `costs::m4`: two MOVS 2, the STR 2, 16 NOPs 16, and the B 3; and the interrupt of the
/// transfer's end in each, its entry 12, the handler's LDR 2, STR 2, and BX 3, and its return 10.
const LOOP: u64 = 52;

mod returns_with_a_range_standing_compile_nothing {
    use super::compiles_nothing;
    sim_test_support::test_each!(compiles_nothing; [
        from_501 = 501..550, from_550 = 550..600, from_600 = 600..650, from_650 = 650..700, from_700 = 700..750,
        from_750 = 750..800, from_800 = 800..850, from_850 = 850..900, from_900 = 900..950, from_950 = 950..1000,
    ]);
}
