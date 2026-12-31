//! Loads inside which a master wakes and stores into the code that runs, on a chip whose loads pass no exit of a
//! change of code (`Bus::READS_CHANGE` false; specs/architecture/access-site.md, `patched-exit`): such a load ends the
//! run, so the next instruction is the one the master wrote. By hand, an `LDM` and a split `LDR`, each taken and
//! refused; and random programs in RAM that a master rewrites, functions of a seed, one run against runs in slices.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, Master, MemoryView, ModelId, Producer,
    Shape, Step, Target, Transfer, View, Width,
};
use sim::signal::{Digital, Input, Outputs};
use sim::time::{Instant, SimDuration};
use sim_arch_armv8m::Fpu;
use sim_engine::Translator;
use sim_model_bench::memory::{Flash as Rom, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip, Line, Lines};

use crate::agenda::{imm, ldr, mov32, str};
use crate::random_sleeps::Draws;
use crate::{BKPT, ENTRY, FLASH, Flash, HARD_FAULT, RAM, RAM_SIZE, at, clock, config};

/// The device right after the RAM, in Normal memory, so that an unaligned load of it splits, also one that starts in
/// the RAM.
const DEVICE: u32 = RAM + RAM_SIZE;
/// Its registers: a write of `LOWER` lowers its line, of `LOG` is logged, and of `REFUSE` raises the line and is
/// refused; any other does nothing. A read starts the master, and is refused from `REFUSING` on.
const LOWER: u32 = 0x04;
const REFUSE: u32 = 0x0C;
const LOG: u32 = 0x10;
const REFUSING: u32 = 0x20;
/// No window.
const NOWHERE: u32 = 0x6000_0000;
/// Where the programs lie.
const CODE: u32 = RAM + 0x400;
/// The handler of the line.
const ISR: u32 = FLASH + 0x200;

/// What an access of the device or a transfer's answer was, at its instant in ps.
type Did = (u32, u64, u32);
/// The first word of a transfer's answer in the log.
const ANSWER: u32 = 0x100;

#[derive(Clone, Debug, PartialEq)]
struct Toy {
    flash: Rom<0x1000>,
    ram: Ram<RAM_SIZE>,
    /// The draws of a random program; `None` where each read starts the master at its instant, which writes once.
    draws: Option<Draws>,
    left: u64,
    /// The halfwords that the master writes, and what it writes there without draws.
    targets: Vec<u32>,
    value: u32,
    log: Vec<Did>,
    line: Outputs<Digital, 1>,
    lines: Lines,
    clock: Input<Digital>,
}

/// The device's window: callbacks both ways, no bytes.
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

/// A read of the device at `access`: it starts the master at its instant, or, by the draws, there, later, or not at
/// all, and may raise the line.
fn load(toy: &mut Toy, view: &mut View<'_>, access: Access) -> Result<u32, BusFault> {
    let ps = access.instant().as_ps();
    toy.log.push((access.offset(), ps, 0));
    let refused = access.offset() >= REFUSING;
    let mut start = (!refused).then_some(0);
    if let Some(draws) = &mut toy.draws {
        start = match draws.below(3) {
            0 => None,
            1 => Some(0),
            _ => Some(draws.below(60_000)),
        };
        if draws.below(11) == 0 {
            toy.line.set(0, Digital::HIGH);
        }
    }
    if let Some(delay) = start {
        view.wake_at(Some(access.instant() + SimDuration::from_ps(delay)));
    }
    if refused {
        return Err(BusFault::new());
    }
    Ok(0x55)
}

/// A write of `value` at `access` of the device.
fn store(toy: &mut Toy, view: &mut View<'_>, access: Access, value: u32) -> Result<(), BusFault> {
    let ps = access.instant().as_ps();
    toy.log.push((0x80 | access.offset(), ps, value));
    match access.offset() {
        LOWER => toy.line.set(0, Digital::LOW),
        REFUSE => {
            toy.line.set(0, Digital::HIGH);
            if let Some(draws) = &mut toy.draws
                && draws.below(2) == 0
            {
                let delay = SimDuration::from_ps(7_000 * draws.below(3));
                view.wake_at(Some(access.instant() + delay));
            }
            return Err(BusFault::new());
        }
        _ => {}
    }
    Ok(())
}

/// The master's next write, of a halfword of the code; by the draws, `ADDS r7, #n` (T2, §C2.4.5) at one of its
/// targets.
fn step(toy: &mut Toy) -> Option<Step> {
    toy.left = toy.left.checked_sub(1)?;
    let (mut to, mut value) = (toy.targets[0], toy.value);
    if let Some(draws) = &mut toy.draws {
        let count = u64::try_from(toy.targets.len()).expect("few targets");
        to = toy.targets[usize::try_from(draws.below(count)).expect("an index")];
        value = 0x3700 | u32::try_from(draws.below(256)).expect("a byte");
    }
    Transfer::new(to, Width::W16).map(|to| Step::Write(to, value))
}

/// The master's wake-up: one write, or, by the draws, up to three, and after three another wake-up.
fn wake(toy: &mut Toy, view: &mut View<'_>, at: Instant) -> Option<Step> {
    toy.left = 1;
    if let Some(draws) = &mut toy.draws {
        toy.left = draws.below(4);
        if toy.left == 3 {
            let delay = SimDuration::from_ps(1 + draws.below(30_000));
            view.wake_at(Some(at + delay));
        }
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
            base: DEVICE,
            shape: Shape::of::<Regs>(),
            read: load,
            write: store,
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Device, 0, Line<0>>()];
    const MASTERS: &'static [Master<Toy>] = &[Master {
        target: DEVICE,
        wake,
        answer: |toy, _, at, _| {
            toy.log.push((ANSWER, at.as_ps(), 0));
            step(toy)
        },
    }];
}

impl CortexMChip for Board {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Toy) -> &Input<Digital> = |toy| &toy.clock;
    const INTERRUPTS: u16 = 1;
    const LINES: Option<fn(&mut Toy) -> &mut Lines> = Some(|toy| &mut toy.lines);
}

/// The device's output, its interrupt line.
struct Device;

impl Producer<Board> for Device {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DEVICE));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

/// The machine with `code` at [`CODE`], entered from `entry` in the flash with r4 the device; the `HardFault` handler
/// `fault`; the master writing `value` into `targets`, by `draws` where there are any.
fn machine(
    (entry, fault): (&[u16], &[u16]),
    code: &[u16],
    (targets, value): (Vec<u32>, u32),
    draws: Option<Draws>,
) -> CortexM<Board> {
    let mut bus = Bus::<Board>::new(Toy {
        flash: Rom,
        ram: Ram,
        draws,
        left: 0,
        targets,
        value,
        log: Vec::new(),
        line: Outputs::new([Digital::LOW]),
        lines: Lines::new(),
        clock: clock(),
    });
    let entry = [&mov32(4, DEVICE)[..], entry].concat();
    // The line's handler: STR r7, [r4, #LOWER]; BX lr (T1, §C2.4.183 and §C2.4.29).
    let flash = Flash::table()
        .word(FLASH + 0x40, ISR | 1)
        .word(FLASH + 4 * HARD_FAULT, (FLASH + 0x300) | 1)
        .code(ENTRY, &entry)
        .code(FLASH + 0x300, fault)
        .code(ISR, &[str(7, 4, imm(LOWER)), 0x4770]);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let bytes: Vec<u8> = code.iter().flat_map(|half| half.to_le_bytes()).collect();
    let ram = bus.view_mut(RAM).expect("the RAM has a view");
    ram[(CODE - RAM) as usize..][..bytes.len()].copy_from_slice(&bytes);
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// The machine of `new` at `end` or its stop, in one run, which ends as the runs in slices of a cycle, of seven, and of
/// drawn lengths up to eight cycles do.
fn alike(new: impl Fn() -> CortexM<Board>, end: Instant, label: &str) -> CortexM<Board> {
    let mut whole = new();
    whole.run_until(end);
    for slice in [Some(6_250), Some(43_750), None] {
        let (mut cut, mut draws, mut t) = (new(), Draws::new(7), 0);
        while cut.stop().is_none() && t < end.as_ps() {
            t += slice.unwrap_or_else(|| 1 + draws.below(50_000));
            cut.run_until(Instant::from_ps(t).min(end));
        }
        let (a, b) = (&whole.bus().state().log, &cut.bus().state().log);
        let differs = a.iter().zip(b).position(|(a, b)| a != b);
        assert_eq!(differs, None, "{label}, slices of {slice:?}: the log");
        assert_eq!(
            (cut.cycles(), cut.stop(), cut.state()),
            (whole.cycles(), whole.stop(), whole.state()),
            "{label}, slices of {slice:?}"
        );
        assert!(cut.bus() == whole.bus(), "{label}, slices of {slice:?}");
    }
    whole
}

/// The values stored to `LOG`.
fn logged(core: &CortexM<Board>) -> Vec<u32> {
    let log = core.bus().state().log.iter();
    log.filter(|did| did.0 == 0x80 | LOG)
        .map(|did| did.2)
        .collect()
}

/// `MOVS r0, #1` and `MOVS r0, #7` (T1, §C2.4.119).
const MOVS_1: u16 = 0x2001;
const MOVS_7: u16 = 0x2007;
/// `LDM r6!, {r1, r3}` (T1, §C2.4.72), and `LDR r1, [r6]` (T1, §C2.4.78).
const LDM: u16 = 0xCE0A;
const LDR: u16 = 0x6831;

/// `access` with r6 at the device's `offset`: its first transfer starts the master, and its second, of a register too,
/// wakes it first, which writes `MOVS r0, #7` over the next instruction. That one runs: it logs 7.
fn changes_the_next_instruction((access, offset): (u16, u32)) {
    const { assert!(!Bus::<Board>::READS_CHANGE) };
    // BX r5 (T1, §C2.4.27).
    let entry = [
        &mov32(5, CODE | 1)[..],
        &mov32(6, DEVICE + offset),
        &[0x4728],
    ]
    .concat();
    let program = [access, MOVS_1, str(0, 4, imm(LOG)), BKPT];
    let targets = || (vec![CODE + 2], u32::from(MOVS_7));
    let new = || machine((&entry, &[BKPT]), &program, targets(), None);
    let core = alike(new, at(1_000), "a load");
    assert_eq!(core.stop().map(|stop| stop.pc), Some(CODE + 6));
    assert_eq!(logged(&core), [7]);
    assert!(core.bus().state().log.iter().any(|did| did.0 == ANSWER));
}

sim_test_support::test_each!(changes_the_next_instruction; [
    a_master_that_wakes_inside_an_ldm_changes_the_next_instruction = (LDM, 0x08),
    a_master_that_wakes_inside_a_load_of_two_halfwords_changes_the_next_instruction = (LDR, 0x0A),
    a_master_that_wakes_inside_a_load_of_three_transfers_changes_the_next_instruction = (LDR, 0x09),
]);

/// `access` with r6 at the device's `offset`, whose second transfer wakes the master and is refused: the master writes
/// into a routine that ran before, `MOVS r0, #1`, and the `HardFault` handler, a branch there, runs the new one.
fn changes_the_routine_and_faults((access, offset): (u16, u32)) {
    let (routine, halt) = (CODE + 0x40, CODE + 0x48);
    // BX r5 to the routine, r2 where it returns: the tenth halfword; then r2 the halt.
    let mut program = [&mov32(5, routine | 1)[..], &mov32(2, (CODE + 18) | 1)].concat();
    program.push(0x4728);
    program.extend(mov32(2, halt | 1));
    program.extend([access, BKPT]);
    program.resize(0x20, BKPT);
    // The routine: MOVS r0, #1; STR r0, [r4, #LOG]; BX r2.
    program.extend([MOVS_1, str(0, 4, imm(LOG)), 0x4710, BKPT, BKPT]);
    let entry = [
        &mov32(5, CODE | 1)[..],
        &mov32(6, DEVICE + offset),
        &[0x4728],
    ]
    .concat();
    let targets = || (vec![routine], u32::from(MOVS_7));
    let new = || machine((&entry, &[0x4728]), &program, targets(), None);
    let core = alike(new, at(1_000), "a refused load");
    assert_eq!(core.stop().map(|stop| stop.pc), Some(halt));
    assert_eq!(logged(&core), [1, 7]);
}

sim_test_support::test_each!(changes_the_routine_and_faults; [
    a_master_that_wakes_inside_an_ldm_that_faults_changes_the_code = (LDM, REFUSING - 4),
    a_master_that_wakes_inside_a_split_load_that_faults_changes_the_code = (LDR, REFUSING - 2),
]);

/// The program of `seed`: 40 instructions drawn from loads of the device, taken and refused, of no window, over the end
/// of the RAM into the device, and by `LDM`; stores to the device and into the code; and `ADDS r7, #n`, the halfwords
/// that the master and the stores write; then a store to the device, and the branch back. r1 is the code, r3 the
/// halfword stored, r5 no window, and r6 the RAM's last halfword. The `HardFault` handler skips the instruction.
fn random(seed: u64) -> CortexM<Board> {
    let mut draws = Draws::new(seed);
    let (mut code, mut adds) = (Vec::new(), Vec::new());
    while code.len() < 40 {
        let here = u16::try_from(code.len()).expect("a short program");
        match draws.below(16) {
            0..=5 => {
                adds.push(here);
                code.push(0x3700 | here);
            }
            6 | 7 => code.push(ldr(0, 4, 0x10)),
            8 => code.push(ldr(0, 4, imm(REFUSING))),
            9 => code.push(ldr(0, 5, 0)),
            10 => code.push(ldr(0, 6, 0)),
            // LDM r4!, {r0, r2}, and SUBS r4, #8 (T2, §C2.4.234).
            11 => code.extend([0xCC05, 0x3C08]),
            12 => code.push(str(7, 4, 0)),
            // STRH r3, [r1, #2 * halfword] (T1, §C2.4.233), whose offset has 5 bits.
            13 => code.extend(
                (adds.iter().rev().find(|&&halfword| halfword < 32))
                    .map(|halfword| 0x8000 | halfword << 6 | 1 << 3 | 3),
            ),
            14 => code.push(ldr(0, 4, 0)),
            _ => code.push(str(7, 4, imm(REFUSE))),
        }
    }
    code.push(str(7, 4, 0));
    let back = u16::try_from(code.len() + 2).expect("a short program");
    code.push(0xE000 | (back.wrapping_neg() & 0x7FF));
    // An address that isn't code where the program draws no ADDS.
    let targets = if adds.is_empty() {
        vec![RAM + 0x3000]
    } else {
        adds.iter().map(|&at| CODE + 2 * u32::from(at)).collect()
    };
    // NVIC_ISER0 1; r3 `ADDS r7, #0x55`; r7 0; BX r2.
    let entry = [
        &mov32(2, 0xE000_E100)[..],
        &mov32(5, NOWHERE),
        &mov32(6, RAM + RAM_SIZE - 2),
        &mov32(1, CODE),
        &[0x2301, str(3, 2, 0)],
        &mov32(3, 0x3755),
        &mov32(2, CODE | 1),
        &[0x2700, 0x4710],
    ]
    .concat();
    // LDR r0, [sp, #0x18]; ADDS r0, #2; STR r0, [sp, #0x18]; BX lr.
    let skip = [0x9806, 0x3002, 0x9006, 0x4770];
    machine((&entry, &skip), &code, (targets, 0), Some(draws))
}

/// The program of `seed`, 1 000 cycles.
fn runs_alike(seed: u64) {
    let core = alike(|| random(seed), at(1_000), &format!("seed {seed}"));
    assert_eq!(core.stop(), None, "seed {seed}");
    let log = &core.bus().state().log;
    assert!(log.len() > 20, "seed {seed}: {}", log.len());
}

mod a_program_that_a_master_rewrites_runs_alike_in_every_slicing {
    use super::runs_alike;

    sim_test_support::test_each!(runs_alike; [
        seed_1 = 1, seed_2 = 2, seed_3 = 3, seed_4 = 4, seed_5 = 5, seed_6 = 6, seed_7 = 7,
        seed_8 = 8, seed_9 = 9, seed_10 = 10, seed_11 = 11, seed_12 = 12, seed_13 = 13,
        seed_14 = 14, seed_15 = 15, seed_16 = 16, seed_17 = 17, seed_18 = 18, seed_19 = 19,
        seed_20 = 20, seed_21 = 21, seed_22 = 22, seed_23 = 23, seed_24 = 24, seed_25 = 25,
        seed_26 = 26, seed_27 = 27, seed_28 = 28, seed_29 = 29, seed_30 = 30, seed_31 = 31,
        seed_32 = 32, seed_33 = 33, seed_34 = 34, seed_35 = 35, seed_36 = 36, seed_37 = 37,
        seed_38 = 38, seed_39 = 39, seed_40 = 40,
    ]);
}
