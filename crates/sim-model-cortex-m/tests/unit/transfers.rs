//! A core beside a master whose transfers `Transfers` describes (specs/architecture/interceptors.md, "Code in an
//! output"): copies that rewrite the code that the core runs, out of which it returns, and at which its fetch faults.
//! The oracle is the same machine whose chip lists no interceptor, so that every transfer is eager: the log of the
//! registers, the cycles, the core's state, and the memories are equal at every return to host code, whole and in
//! slices.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use core::num::NonZeroU64;

use sim::memory::{
    Access, Bus, BusFault, Bytes, CallbackRange, Chip, Interceptor, Master, MemoryView, Shape,
    Step, Target, Transfer, TransferPlan, Transfers, View, Width,
};
use sim::signal::{Digital, Input};
use sim::time::{Clock, CycleAt, Freq, Instant};
use sim_arch_armv8m::Fpu;
use sim_engine::__private::stats;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::{CortexM, CortexMChip};

use crate::agenda::{imm, ldr, mov32, str};
use crate::random_sleeps::Draws;
use crate::{BKPT, ENTRY, FLASH, Flash, RAM, RAM_SIZE, STACK, SV_CALL, clock, config};

/// The registers: a write of `NOW` starts the job that it names in the callback, one of `WAKE` by a wake-up at its
/// instant, one of `STOP` stops it; a read of `COUNT` answers the units moved.
const DMA: u32 = 0x4000_0000;
const NOW: u32 = 0x0;
const COUNT: u32 = 0x4;
const STOP: u32 = 0x8;
const WAKE: u32 = 0xC;

/// The code that the copies write, 24 words and the two halfwords after them; where they come from, in the RAM and in
/// the flash; and an output under the frames.
const CODE: u32 = RAM + 0x4000;
const SOURCE: u32 = RAM + 0x5000;
const CONSTANTS: u32 = FLASH + 0xC00;
const FRAMES: u32 = STACK - 0x60;
const WORDS: u32 = 24;
/// The handler of `SVC`, past every program.
const HANDLER: u32 = FLASH + 0xB00;

const NOP: u16 = 0xBF00;
const BX_LR: u16 = 0x4770;

/// A copy of `units` words, one every `every` half cycles, the last one first where it goes `down`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Job {
    from: u32,
    to: u32,
    units: u32,
    every: u64,
    down: bool,
}

impl Job {
    /// The addresses of the unit `k`.
    const fn unit(&self, k: u32) -> (u32, u32) {
        let k = if self.down { self.units - 1 - k } else { k };
        (self.from + 4 * k, self.to + 4 * k)
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    flash: Rom<0x1000>,
    ram: Ram<RAM_SIZE>,
    clock: Input<Digital>,
    jobs: Vec<Job>,
    /// The job that runs, the units that the master made, the first unit's instant, and one that a wake-up starts.
    job: Option<Job>,
    moved: u32,
    first: u64,
    asked: Option<Job>,
    reading: bool,
    transfers: Transfers<1>,
    lazies: u32,
    /// Each access of a register, by its instant, its offset, and its value.
    log: Vec<(u64, u32, u32)>,
}

impl Toy {
    /// The instant of the unit `k` of `job`.
    const fn at(&self, job: &Job, k: u32) -> Instant {
        Instant::from_ps(self.first + 3_125 * job.every * k as u64)
    }

    fn start(&mut self, view: &mut View<'_>, now: Instant, job: Job) {
        (self.job, self.moved) = (Some(job), 0);
        self.first = now.as_ps() + 3_125 * job.every;
        let [from, to] = [job.from, job.to]
            .map(|base| u64::from(base)..u64::from(base) + 4 * u64::from(job.units));
        let every = NonZeroU64::new(job.every).expect("a period");
        let halves = Freq::from_hz(320_000_000).expect("320 MHz is a frequency");
        let halves = Clock::new(halves, Instant::from_ps(0));
        let first = CycleAt::new(self.first / 3_125);
        let plan = TransferPlan {
            inputs: &[from],
            outputs: &[to],
            units: job.units,
            pace: Some(halves.divided(every, first)),
            copies: !job.down,
        };
        let lazy = self.transfers.start(view, 0, &plan);
        self.lazies += u32::from(lazy);
        view.wake_at(Some(self.at(&job, if lazy { job.units - 1 } else { 0 })));
    }

    fn wake(&mut self, view: &mut View<'_>, now: Instant) -> Option<Step> {
        if let Some(job) = self.asked.take() {
            self.start(view, now, job);
            return None;
        }
        self.moved += self.transfers.end(view, 0);
        let job = self.job.filter(|job| self.moved < job.units)?;
        self.reading = true;
        Some(Step::Read(word(job.unit(self.moved).0)))
    }

    fn answer(&mut self, view: &mut View<'_>, got: Result<u32, BusFault>) -> Option<Step> {
        let (value, job) = (got.expect("a transfer in memory"), self.job?);
        if core::mem::take(&mut self.reading) {
            return Some(Step::Write(word(job.unit(self.moved).1), value));
        }
        self.moved += 1;
        view.wake_at((self.moved < job.units).then(|| self.at(&job, self.moved)));
        None
    }

    fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        let job = self.job.unwrap_or_default();
        self.transfers.catch_up(bytes, through, |_, units, bytes| {
            for (from, to) in units.map(|k| job.unit(k)) {
                let value = bytes.load(from, Width::W32)?;
                bytes.store(to, Width::W32, value)?;
            }
            Ok(())
        });
    }

    fn write(&mut self, view: &mut View<'_>, access: &Access<'_>, value: u32) {
        let now: Instant = access.instant().into();
        self.log.push((now.as_ps(), access.offset(), value));
        if access.offset() == COUNT {
            return;
        }
        self.moved += self.transfers.end(view, 0);
        let named = self.jobs.get(value as usize).copied();
        match (access.offset(), named) {
            (NOW, Some(job)) => {
                self.asked = None;
                self.start(view, now, job);
            }
            (WAKE, Some(job)) => {
                self.asked = Some(job);
                view.wake_at(Some(now));
            }
            _ => {
                (self.job, self.asked) = (None, None);
                view.wake_at(None);
            }
        }
    }
}

fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word")
}

/// 16 bytes of registers, callbacks both ways, no bytes.
struct Registers;

impl MemoryView for Registers {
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

/// The chip, the master's interceptor listed or not.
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
            shape: Shape::of::<Registers>(),
            read: |toy, _, access| {
                let moved = toy.moved + toy.transfers.moved(0);
                let now: Instant = access.instant().into();
                toy.log.push((now.as_ps(), access.offset(), moved));
                Ok(moved)
            },
            write: |toy, view, access, value| {
                toy.write(view, &access, value);
                Ok(())
            },
        },
    ];
    const MASTERS: &'static [Master<Toy>] = &[Master {
        target: DMA,
        wake: Toy::wake,
        answer: |toy, view, _, got| toy.answer(view, got),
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
}

/// What a machine starts from: the program at the entry, the code at places of the RAM and of the flash, and the jobs.
struct Setup {
    program: Vec<u16>,
    code: Vec<(u32, Vec<u16>)>,
    jobs: Vec<Job>,
}

fn machine<const LISTED: bool>(setup: &Setup) -> CortexM<Board<LISTED>> {
    let mut bus = Bus::<Board<LISTED>>::new(Toy {
        flash: Rom,
        ram: Ram,
        clock: clock(),
        jobs: setup.jobs.clone(),
        job: None,
        moved: 0,
        first: 0,
        asked: None,
        reading: false,
        transfers: Transfers::default(),
        lazies: 0,
        log: vec![],
    });
    // The handler: LDR r1, [sp, #4]; STR r1, [sp, #8]; BX lr (T2, §C2.4.78, .224; T1, .27).
    let flash = Flash::table()
        .word(FLASH + 4 * SV_CALL, HANDLER | 1)
        .code(HANDLER, &[0x9901, 0x9102, BX_LR])
        .code(ENTRY, &setup.program);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    for (addr, code) in &setup.code {
        let base = if *addr >= RAM { RAM } else { FLASH };
        let at = usize::try_from(addr - base).expect("an offset");
        let view = bus.view_mut(base).expect("a memory");
        let (halfwords, _) = view[at..].as_chunks_mut();
        for (to, halfword) in halfwords.iter_mut().zip(code) {
            *to = halfword.to_le_bytes();
        }
    }
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// Runs the machines of `setup` side by side in slices of `slice` ps to their halt: the one that lists the interceptor
/// shows what the other does at every return. The first, halted.
fn as_eager(setup: &Setup, slice: u64) -> CortexM<Board<true>> {
    let (mut lazy, mut eager) = (machine::<true>(setup), machine::<false>(setup));
    let mut t = 0;
    while eager.stop().is_none() {
        assert!(t < 30_000_000, "a halt");
        t += slice;
        let to = Instant::from_ps(t);
        lazy.run_until(to);
        eager.run_until(to);
        let (one, two) = (lazy.bus(), eager.bus());
        let first = (one.state().log.iter().zip(&two.state().log)).find(|(a, b)| a != b);
        assert_eq!(first, None, "slices of {slice}, to {t}");
        assert_eq!(lazy.state(), eager.state(), "slices of {slice}, to {t}");
        assert_eq!(lazy.cycles(), eager.cycles(), "slices of {slice}, to {t}");
        // The memories at one return in eight, and at the halt.
        if (t / slice).is_multiple_of(8) || eager.stop().is_some() {
            let views = [FLASH, RAM].map(|base| one.view(base) == two.view(base));
            assert_eq!(views, [true; 2], "slices of {slice}, to {t}");
        }
    }
    assert_eq!(eager.bus().state().lazies, 0);
    assert!(lazy.stop().is_some());
    lazy
}

/// The whole run, a cut at each cycle, and slices that aren't whole cycles.
const SLICES: [u64; 3] = [30_000_000, 6_250, 33_333];

/// `ADDS rd, #n` (T2, §C2.4.3) of a register below r4: code whose every halfword is an instruction.
fn adds(draws: &mut Draws) -> u16 {
    let bits = u16::try_from(draws.below(0x400)).expect("10 bits");
    0x3000 | bits
}

/// A program of `seed`: it starts copies over the code that it calls, whole and at each word, stops them, reads the count
/// and the output, and takes an `SVC`, whose frame lies in an output, too.
fn program(draws: &mut Draws) -> Vec<u16> {
    let mut code = [mov32(4, DMA), mov32(5, SOURCE), mov32(6, CODE)].concat();
    code.push(0x2702);
    let start = code.len();
    for _ in 0..22 {
        let mut below = |n: u64| u16::try_from(draws.below(n)).expect("a small number");
        let (rt, at) = (below(4), below(WORDS.into()));
        code.extend(match below(16) {
            // MOVS r1, #job (T1, §C2.4.119), and the start.
            0..=2 => vec![0x2100 | below(8), str(1, 4, imm(NOW))],
            3 | 4 => vec![0x2100 | below(8), str(1, 4, imm(WAKE))],
            5 if below(3) == 0 => vec![str(rt, 4, imm(STOP))],
            5 | 6 => vec![ldr(rt, 4, imm(COUNT))],
            7 => vec![ldr(rt, 6, 4 * at)],
            // SVC #0 (T1, §C2.4.250).
            8 => vec![0xDF00],
            9 | 10 => vec![NOP; usize::from(at)],
            // ADDS r3, r6, #1 (T1, §C2.4.3), and as many halfwords on; BLX r3 (T1, §C2.4.26).
            _ => vec![0x1C73, 0x3300 | (4 * (at / 2)), 0x4798],
        });
    }
    // SUBS r7, #1; BEQ past the B; B back; BKPT.
    code.extend([0x3F01, 0xD000]);
    let back = i32::try_from(start).expect("short") - i32::try_from(code.len()).expect("short") - 2;
    code.push(0xE000 | u16::try_from(back & 0x7FF).expect("11 bits"));
    code.push(BKPT);
    code
}

fn code_in_an_output(seed: u64, slice: u64) {
    let mut draws = Draws::new(seed);
    let jobs = (0..8)
        .map(|k| {
            // Under the frames, not over a frame's return address.
            let most = if k == 7 { 21 } else { WORDS };
            let units = 1 + u32::try_from(draws.below(most.into())).expect("few");
            let skip = 4 * u32::try_from(draws.below(u64::from(WORDS - units) + 1)).expect("few");
            Job {
                from: if draws.below(3) == 0 {
                    CONSTANTS
                } else {
                    SOURCE
                },
                to: if k == 7 { FRAMES } else { CODE + skip },
                units,
                every: 1 + draws.below(16),
                down: draws.below(4) == 0,
            }
        })
        .collect();
    let mut code = |addr: u32| {
        let mut halfwords: Vec<u16> = (0..2 * WORDS).map(|_| adds(&mut draws)).collect();
        halfwords.extend([BX_LR, BX_LR]);
        (addr, halfwords)
    };
    let code = [CODE, SOURCE, CONSTANTS].map(&mut code).to_vec();
    let setup = Setup {
        program: program(&mut draws),
        code,
        jobs,
    };
    let lazies = as_eager(&setup, slice).bus().state().lazies;
    assert!(lazies > 2, "{lazies} lazy transfers");
}

mod seeds {
    use super::code_in_an_output;
    sim_test_support::test_each!(code_in_an_output; [
        seed_1 = 1, seed_2 = 2, seed_3 = 3, seed_4 = 4, seed_5 = 5, seed_6 = 6, seed_7 = 7, seed_8 = 8,
        seed_9 = 9, seed_10 = 10, seed_11 = 11, seed_12 = 12, seed_13 = 13, seed_14 = 14, seed_15 = 15, seed_16 = 16,
        seed_17 = 17, seed_18 = 18, seed_19 = 19, seed_20 = 20, seed_21 = 21, seed_22 = 22, seed_23 = 23, seed_24 = 24,
        seed_25 = 25, seed_26 = 26, seed_27 = 27, seed_28 = 28, seed_29 = 29, seed_30 = 30, seed_31 = 31, seed_32 = 32,
    ]; [
        whole = 30_000_000,
        in_cycles = 6_250,
        in_slices = 33_333,
    ]);
}

/// How the core reaches the last halfword of the RAM, and the half cycles from the start to the unit that writes it, about
/// the time that it takes: by `BLX r1`, through the indirect table; by a `B.W` out of a block in the RAM, a chained exit; or
/// running on into it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Indirect = 24,
    Branch = 90,
    Through = 150,
}

/// The output ends with the RAM, whose last halfword holds the first half of a 32-bit instruction, `0xF000`, until the
/// first unit of a copy that goes down writes a `BX lr` there. The core reaches it at each cycle around the unit: before it
/// the fetch faults past the RAM, from it on the core returns, and a translation of the halfword that was replaced by then
/// raises nothing.
fn a_fetch_past_a_stale_halfword(way: Way, slice: u64) {
    const LAST: u32 = RAM + RAM_SIZE - 2;
    let end = LAST - 2 * 31;
    let to = if way == Way::Indirect {
        LAST
    } else {
        end - 0x40
    };
    // Before the output: NOPs, the last two a B.W to LAST from `end` - 4 (T4, §C2.4.19), 62 bytes past its pc.
    let mut before = vec![NOP; 32];
    if way == Way::Branch {
        (before[30], before[31]) = (0xF000, 0xB800 | 31);
    }
    let ending = |last: u16| [vec![NOP; 31], vec![last]].concat();
    let code = vec![
        (end - 0x40, before),
        (end, ending(0xF000)),
        (SOURCE, ending(BX_LR)),
    ];
    let job = Job {
        from: SOURCE,
        to: end,
        units: 16,
        every: way as u64,
        down: true,
    };
    let mut returned = 0;
    for pad in 0..24 {
        // BLX r1 (T1, §C2.4.26).
        let program = [
            &mov32(4, DMA)[..],
            &mov32(1, to | 1),
            &[0x2000, str(0, 4, imm(NOW))],
            &vec![NOP; pad],
            &[0x4788, BKPT],
        ]
        .concat();
        let setup = Setup {
            program,
            code: code.clone(),
            jobs: vec![job],
        };
        let halted = as_eager(&setup, slice);
        assert_eq!(halted.bus().state().lazies, 1);
        // The program's own halt, or that of the fault's handler, below it.
        let stop = halted.stop().expect("a halt");
        returned += u32::from(stop.pc >= ENTRY);
    }
    assert!((1..24).contains(&returned), "{returned} of 24 return");
}

mod a_stale_halfword {
    use super::a_fetch_past_a_stale_halfword;
    sim_test_support::test_each!(a_fetch_past_a_stale_halfword; [
        by_the_indirect_table = crate::transfers::Way::Indirect,
        by_a_chained_branch = crate::transfers::Way::Branch,
        by_running_into_it = crate::transfers::Way::Through,
    ]; [
        whole = 30_000_000,
        in_cycles = 6_250,
        in_slices = 33_333,
    ]);
}

/// A store in the code starts the copy that writes over the store itself and what follows it, by the callback and by a
/// wake-up, one word each half cycle to four cycles: each later instruction is the one that lies there at its cycle. By an
/// `STM` too, whose second access follows the start inside the instruction.
fn a_store_starts_a_copy_over_itself(store: u16, every: u64) {
    let mut draws = Draws::new(every);
    for place in [0, 1, 4] {
        let mut code = |addr: u32| {
            let halfwords: Vec<u16> = (0..2 * WORDS).map(|_| adds(&mut draws) | 0x100).collect();
            (addr, [halfwords, vec![BX_LR]].concat())
        };
        let (mut old, new) = (code(CODE), code(SOURCE));
        old.1[place..place + 2].copy_from_slice(&[store, NOP]);
        let program = [
            &mov32(4, DMA)[..],
            &mov32(6, CODE | 1),
            &mov32(7, DMA),
            // MOVS r0, #0; MOVS r1, #0; BLX r6 (T1, §C2.4.119, .26).
            &[0x2000, 0x2100, 0x47B0, BKPT],
        ]
        .concat();
        let setup = Setup {
            program,
            code: vec![old, new],
            jobs: vec![Job {
                from: SOURCE,
                to: CODE,
                units: WORDS,
                every,
                down: false,
            }],
        };
        for slice in SLICES {
            let halted = as_eager(&setup, slice);
            assert_eq!(halted.bus().state().lazies, 1, "at {place}");
        }
    }
}

mod a_store_over_itself {
    use super::a_store_starts_a_copy_over_itself;
    sim_test_support::test_each!(a_store_starts_a_copy_over_itself; [
        // STR r0, NOW, and WAKE (T1, §C2.4.224); STMIA r7!, {r0, r1} (T1, §C2.4.222): NOW, then COUNT, which takes nothing.
        by_the_callback = 0x6020,
        by_a_wake_up = 0x60E0,
        by_the_callback_of_an_stm = 0xC703,
    ]; [
        a_word_each_half_cycle = 1,
        a_word_each_cycle = 2,
        a_word_each_three_half_cycles = 3,
        a_word_each_four_cycles = 8,
    ]);
}

/// The program of a loader: it copies the code at `SOURCE` to `CODE`, over which it ran before, waits for its end by the
/// count, and runs it, `turns` times. MOVS r0, #job; STR r0, NOW; LDR r1, COUNT; CMP r1, #24; BNE back to the load; BLX r6.
fn loader(turns: u16) -> Vec<u16> {
    [
        &mov32(4, DMA)[..],
        &mov32(6, CODE | 1),
        &[0x2700 | turns, 0x47B0, 0x2000, str(0, 4, imm(NOW))],
        &[ldr(1, 4, imm(COUNT)), 0x2918, 0xD1FC, 0x47B0],
        // SUBS r7, #1; BNE back to the MOVS r0; BKPT (T2, §C2.4.246; T1, .19).
        &[0x3F01, 0xD1F7, BKPT],
    ]
    .concat()
}

/// Code first run after the end of the copy that wrote it: whole, with nothing of the old code, and at the speed of any
/// code: a run isn't one instruction long there.
#[test]
fn a_loader_runs_the_code_after_the_copy() {
    // ADDS r2, #1 and ADDS r2, #2 (T2, §C2.4.3), and the return.
    let code = |halfword: u16| [vec![halfword; 47], vec![BX_LR]].concat();
    let setup = Setup {
        program: loader(3),
        code: vec![(CODE, code(0x3201)), (SOURCE, code(0x3202))],
        jobs: vec![Job {
            from: SOURCE,
            to: CODE,
            units: WORDS,
            every: 4,
            down: false,
        }],
    };
    for slice in SLICES {
        let halted = as_eager(&setup, slice);
        assert_eq!(halted.state().r[2], 47 + 3 * 2 * 47);
        assert_eq!(halted.bus().state().lazies, 3);
        if slice == SLICES[0] {
            let entries = stats(translator(&halted)).entries;
            assert!(entries < 400, "{entries} entries of the generated code");
        }
    }
}

/// Code that the core runs in the output while the copy goes on is run an instruction at a time, and after the copy's end
/// as any other code: a loop of 600 turns there takes few entries.
#[test]
fn a_loop_in_the_output_runs_at_full_speed_after_the_copy() {
    // MOVS r1, #200; SUBS r1, #1; BNE back; three times; BX lr (T1, §C2.4.119; T2, .246; T1, .19).
    let mut looped = [0x21C8, 0x3901, 0xD1FD].repeat(3);
    looped.resize(47, NOP);
    looped.push(BX_LR);
    let program = [
        &mov32(4, DMA)[..],
        &mov32(6, CODE | 1),
        &[0x2000, str(0, 4, imm(NOW)), 0x47B0, BKPT],
    ]
    .concat();
    let setup = Setup {
        program,
        code: vec![(CODE, looped.clone()), (SOURCE, looped)],
        jobs: vec![Job {
            from: SOURCE,
            to: CODE,
            units: WORDS,
            every: 4,
            down: false,
        }],
    };
    let halted = as_eager(&setup, SLICES[0]);
    assert_eq!(halted.bus().state().lazies, 1);
    let entries = stats(translator(&halted)).entries;
    // The copy takes 48 cycles; the loops take 1 800 and more.
    assert!((20..200).contains(&entries), "{entries} entries");
}
