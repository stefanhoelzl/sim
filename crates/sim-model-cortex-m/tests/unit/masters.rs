//! A master beside a core (specs/architecture/masters.md, "A master's wake-up"): a master that copies one halfword,
//! started by the core's stores and loads. The chip [`Lone`] has the master, no model, and no connection, so that
//! whatever the engine and the bus do for its stores, they do for the master alone; [`Lined`] adds the device's
//! interrupt line. Every program runs in one run and in slices of 6 250, 7 000, and 33 333 ps, which end the same. The
//! expected values are worked out by hand, the instants from the cycles of `costs::m4` [100166 r0p1-04 Table 3-1] at
//! 160 MHz.

use sim::CoreState;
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

mod stops;

use crate::agenda::{first_run, imm, ldr, mov32, str};
use crate::{
    BKPT, ENTRY, FLASH, Flash, HARD_FAULT, RAM, RAM_SIZE, STACK, at, clock, config, handler,
};

/// The device right after the RAM, so that one `LDM` reaches both of its neighbors, and the plain bytes after it.
const DEVICE: u32 = RAM + RAM_SIZE;
const PLAIN: u32 = DEVICE + 0x14;

/// The device's registers, words: a write of `START` starts the master that many picoseconds after it; one of
/// `REFUSE` is refused, and starts it at its instant where it writes 0; one of `LINE` raises the device's line; one of
/// `LOG` is logged. A read of `LOG` or `READ` starts it at its instant.
const START: u32 = 0x00;
const REFUSE: u32 = 0x04;
const LINE: u32 = 0x08;
const LOG: u32 = 0x0C;
const READ: u32 = 0x10;

/// Where the programs lie, and the halfword that the master copies: `MOVS r0, #7` (T1, §C2.4.119).
const CODE: u32 = RAM + 0x100;
const NEW: u32 = RAM + 0x40;
const MOVS_7: u16 = 0x2007;

/// `MOVS r0, #1` and `MOVS r1, #0` (T1, §C2.4.119); `NOP` (T1, §C2.4.133).
const MOVS_1: u16 = 0x2001;
const MOVS_R1_0: u16 = 0x2100;
const NOP: u16 = 0xBF00;

/// The handler of the line's interrupt, number 0.
const ISR: u32 = FLASH + 0x200;

/// The state of both chips: the memories, the copy's ends, the value it holds between its two transfers, its wake-ups'
/// instants and its answers, the log, the line, and the core's inputs.
#[derive(Clone, Debug, PartialEq)]
struct Toy {
    flash: Rom<0x1000>,
    ram: Ram<RAM_SIZE>,
    plain: Ram<0x10>,
    from: u32,
    to: u32,
    value: Option<u32>,
    wakes: Vec<u64>,
    answers: Vec<Result<u32, BusFault>>,
    log: Vec<(u64, u32)>,
    line: Outputs<Digital, 1>,
    lines: Lines,
    clock: Input<Digital>,
}

/// The device's window: callbacks both ways, no bytes.
struct Device;

impl MemoryView for Device {
    const SIZE: u32 = 0x14;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x14,
        read: true,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.wake_at(Some(access.instant().into()));
        Ok(0)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// A write of `value` at `access` of the device.
fn store(toy: &mut Toy, view: &mut View<'_>, access: Access, value: u32) -> Result<(), BusFault> {
    let at = access.instant() + SimDuration::from_ps(u64::from(value));
    match access.offset() {
        START => view.wake_at(Some(at)),
        LINE => toy.line.set(0, Digital::HIGH),
        LOG => toy.log.push((access.instant().as_ps(), value)),
        _ => {
            if value == 0 {
                view.wake_at(Some(at));
            }
            return Err(BusFault::new());
        }
    }
    Ok(())
}

const TARGETS: &[Target<Toy>] = &[
    Target {
        base: FLASH,
        shape: Shape::of::<Rom<0x1000>>(),
        read: |toy, view, access| sim::memory::read(&mut toy.flash, view, access),
        write: |toy, view, access, value| sim::memory::write(&mut toy.flash, view, access, value),
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<RAM_SIZE>>(),
        read: |toy, view, access| sim::memory::read(&mut toy.ram, view, access),
        write: |toy, view, access, value| sim::memory::write(&mut toy.ram, view, access, value),
    },
    Target {
        base: DEVICE,
        shape: Shape::of::<Device>(),
        read: |_, view, access| sim::memory::read(&mut Device, view, access),
        write: store,
    },
    Target {
        base: PLAIN,
        shape: Shape::of::<Ram<0x10>>(),
        read: |toy, view, access| sim::memory::read(&mut toy.plain, view, access),
        write: |toy, view, access, value| sim::memory::write(&mut toy.plain, view, access, value),
    },
];

/// The halfword transfer at `addr`.
fn half(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W16).expect("an aligned halfword")
}

const MASTERS: &[Master<Toy>] = &[Master {
    target: DEVICE,
    wake: |toy, _, at| {
        toy.wakes.push(at.as_ps());
        toy.value = None;
        Some(Step::Read(half(toy.from)))
    },
    answer: |toy, _, _, answer| {
        toy.answers.push(answer);
        if toy.value.is_some() {
            return None;
        }
        toy.value = answer.ok();
        toy.value.map(|value| Step::Write(half(toy.to), value))
    },
}];

/// The master alone: no model and no connection.
struct Lone;

impl Chip for Lone {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = TARGETS;
    const MASTERS: &'static [Master<Toy>] = MASTERS;
}

impl CortexMChip for Lone {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Toy) -> &Input<Digital> = |toy| &toy.clock;
}

/// The same with the device's line into the core's interrupt 0.
struct Lined;

impl Chip for Lined {
    type State = Toy;
    const TARGETS: &'static [Target<Toy>] = TARGETS;
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<FromDevice, 0, Line<0>>()];
    const MASTERS: &'static [Master<Toy>] = MASTERS;
}

impl CortexMChip for Lined {
    const FPU: Fpu = Fpu::NONE;
    const CLOCK: fn(&Toy) -> &Input<Digital> = |toy| &toy.clock;
    const INTERRUPTS: u16 = 1;
    const LINES: Option<fn(&mut Toy) -> &mut Lines> = Some(|toy| &mut toy.lines);
}

/// The device's output, its interrupt line.
struct FromDevice;

impl Producer<Lined> for FromDevice {
    type Outputs = Outputs<Digital, 1>;
    const MODEL: Option<ModelId> = Some(ModelId::Target(DEVICE));
    const OUTPUTS: fn(&mut Toy) -> &mut Self::Outputs = |t| &mut t.line;
}

/// The machine of `C` with `code` at [`CODE`], entered with r4 the device, at cycle 7: two MOVW, two MOVT, and a BX of
/// 3; the `HardFault` handler the one instruction `fault`; the master copying from [`NEW`] to `to`.
fn machine<C: CortexMChip<State = Toy>>(code: &[u16], fault: u16, to: u32) -> CortexM<C> {
    let mut bus = Bus::<C>::new(Toy {
        flash: Rom,
        ram: Ram,
        plain: Ram,
        from: NEW,
        to,
        value: None,
        wakes: Vec::new(),
        answers: Vec::new(),
        log: Vec::new(),
        line: Outputs::new([Digital::LOW]),
        lines: Lines::new(),
        clock: clock(),
    });
    // BX r5 (T1, §C2.4.27).
    let entry = [&mov32(4, DEVICE)[..], &mov32(5, CODE | 1), &[0x4728]].concat();
    let flash = Flash::table()
        .word(FLASH + 0x40, ISR | 1)
        .code(ENTRY, &entry)
        .code(handler(HARD_FAULT), &[fault])
        .code(ISR, &[BKPT]);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let ram = bus.view_mut(RAM).expect("the RAM has a view");
    let code: Vec<u8> = code.iter().flat_map(|half| half.to_le_bytes()).collect();
    ram[(CODE - RAM) as usize..][..code.len()].copy_from_slice(&code);
    ram[(NEW - RAM) as usize..][..2].copy_from_slice(&MOVS_7.to_le_bytes());
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// The machine of [`machine`] once it halts, in one run, which ends as the runs in each slicing do: the core's state,
/// its cycles, its stop, and the chip.
fn halted<C: CortexMChip<State = Toy>>(code: &[u16], fault: u16, to: u32) -> CortexM<C> {
    let end = at(1_000);
    let mut whole = machine::<C>(code, fault, to);
    whole.run_until(end);
    assert!(whole.stop().is_some(), "a halt");
    for slice in [6_250, 7_000, 33_333] {
        let mut cut = machine::<C>(code, fault, to);
        let mut t = 0;
        while cut.stop().is_none() && t < end.as_ps() {
            t += slice;
            cut.run_until(Instant::from_ps(t));
        }
        assert_eq!(
            (cut.stop(), cut.cycles()),
            (whole.stop(), whole.cycles()),
            "slices of {slice} ps"
        );
        assert_eq!(cut.state(), whole.state(), "slices of {slice} ps");
        assert!(cut.bus() == whole.bus(), "the chip in slices of {slice} ps");
    }
    whole
}

/// The values of the log.
fn logged<C: CortexMChip<State = Toy>>(core: &CortexM<C>) -> Vec<u32> {
    core.bus().state().log.iter().map(|entry| entry.1).collect()
}

/// `STR rt, [r4, #register]`: a store to the device.
fn poke(rt: u16, register: u32) -> u16 {
    str(rt, 4, imm(register))
}

/// The store that starts the master at cycle 8 runs it at that instant, 50 000 ps, and the next instruction, translated
/// with the store's block, is the one the master wrote: it logs 7 at cycle 11, not 1.
#[test]
fn a_start_at_the_write_s_instant_reaches_the_next_instruction() {
    let program = [MOVS_R1_0, poke(1, START), MOVS_1, poke(0, LOG), BKPT];
    let core = halted::<Lone>(&program, BKPT, CODE + 4);
    let toy = core.bus().state();
    assert_eq!(toy.wakes, [50_000]);
    assert_eq!(toy.log, [(68_750, 7)]);
}

/// A master started for a later instant writes into the loop that runs: its next round runs the new instruction.
#[test]
fn a_write_into_the_running_loop_takes_effect_in_it() {
    // MOVS r2, #3; loop: MOVS r0, #1; STR r0, [r4, #LOG]; MOVS r1, #1; STR r1, [r4, #START]; SUBS r2, #1; BNE loop.
    let program = [
        0x2203,
        MOVS_1,
        poke(0, LOG),
        0x2101,
        poke(1, START),
        0x3A01,
        0xD1F9,
        BKPT,
    ];
    let core = halted::<Lone>(&program, BKPT, CODE + 2);
    assert_eq!(logged(&core), [1, 7, 7]);
    // Each wake-up 1 ps after its store: at cycles 12, 22, and 32, a round of 10 cycles.
    assert_eq!(core.bus().state().wakes, [75_001, 137_501, 200_001]);
}

/// `LDM r6, {r1, r3}` starts the master by its first load, and its second, of a register too, wakes it first: the write
/// into the next instruction is made inside the core's read. The second load starts it again, at the same instant.
#[test]
fn a_master_that_wakes_inside_a_load_changes_the_next_instruction() {
    // MOVS r6, #LOG; ADDS r6, r6, r4; LDM r6!, {r1, r3} (T1, §C2.4.72).
    let program = [
        0x2600 | imm(LOG),
        0x1936,
        0xCE0A,
        MOVS_1,
        poke(0, LOG),
        BKPT,
    ];
    let core = halted::<Lone>(&program, BKPT, CODE + 6);
    assert_eq!(logged(&core), [7]);
    assert_eq!(core.bus().state().wakes, [56_250, 56_250]);
}

/// `STM r2!, {r1, r3}` starts the master by its first store; its second wakes it, and is refused. The master has then
/// written into a routine that ran before, and the `HardFault` handler, a branch there, runs the new one.
#[test]
fn a_master_that_wakes_inside_a_store_that_faults_changes_the_code() {
    let (routine, halt) = (CODE + 0x40, CODE + 0x48);
    // BX r5, with r6 the return to the next instruction, the tenth halfword; then r6 the halt.
    let mut program = [&mov32(5, routine | 1)[..], &mov32(6, (CODE + 18) | 1)].concat();
    program.push(0x4728);
    program.extend(mov32(6, halt | 1));
    // MOVS r1, #0; MOVS r3, #1; MOV r2, r4; STM r2!, {r1, r3} (T1, §C2.4.181).
    program.extend([MOVS_R1_0, 0x2301, 0x4622, 0xC20A, BKPT]);
    program.resize(0x20, BKPT);
    // The routine: MOVS r0, #1; STR r0, [r4, #LOG]; BX r6.
    program.extend([MOVS_1, poke(0, LOG), 0x4730, BKPT, BKPT]);
    let core = halted::<Lone>(&program, 0x4728, routine);
    assert_eq!(core.stop().map(|stop| stop.pc), Some(halt));
    assert_eq!(logged(&core), [1, 7]);
}

/// A store that starts the master and is refused ends the run at the exception's entry: the master runs before the
/// handler's first instruction, a BKPT, which stops the core.
#[test]
fn a_refused_store_that_starts_the_master_runs_it_before_the_handler() {
    let program = [MOVS_R1_0, poke(1, REFUSE), NOP, BKPT];
    let reset = machine::<Lone>(&program, BKPT, RAM + 0x80);
    assert_eq!(first_run(reset.bus()), (8, CoreState::Running));
    let core = halted::<Lone>(&program, BKPT, RAM + 0x80);
    assert_eq!(core.stop().map(|stop| stop.pc), Some(handler(HARD_FAULT)));
    assert_eq!(core.bus().state().wakes, [50_000]);
    let copied = core.bus().fetch(RAM + 0x80, Width::W16);
    assert_eq!(copied, Ok(u32::from(MOVS_7)));
}

/// The limit: a plain load that the starting instruction makes after its start sees the bytes from before the master;
/// the next instruction sees the master's. `LDM r6, {r1, r3}` loads `READ`, which starts it, and the plain word after
/// it, which the master writes.
#[test]
fn a_later_plain_access_of_the_starting_instruction_does_not_see_the_master() {
    let program = [
        0x2600 | imm(READ),
        0x1936,
        0xCE0A,
        poke(3, LOG),
        ldr(3, 4, imm(PLAIN - DEVICE)),
        poke(3, LOG),
        BKPT,
    ];
    let core = halted::<Lone>(&program, BKPT, PLAIN);
    assert_eq!(logged(&core), [0, u32::from(MOVS_7)]);
}

/// A master reaches no register of the core: `NVIC_ISER0` [DDI0553 rB.z §D1.2.186 p.1770] answers it a bus fault, and
/// no interrupt is enabled.
#[test]
fn a_master_s_write_of_a_register_of_the_core_faults() {
    let program = [MOVS_R1_0, poke(1, START), NOP, BKPT];
    let core = halted::<Lined>(&program, BKPT, 0xE000_E100);
    let answers = &core.bus().state().answers;
    assert_eq!(answers, &[Ok(u32::from(MOVS_7)), Err(BusFault::new())]);
    assert_eq!(
        core.state().interrupts,
        machine::<Lined>(&program, BKPT, 0).state().interrupts
    );
}

/// A transfer that raises the device's line pends its interrupt at the transfer's instant: the core takes it at the
/// first boundary after the store that started the master, whose next instruction is the frame's return address [DDI0553
/// rB.z §B3.18 p.105].
#[test]
fn a_transfer_that_raises_a_line_interrupts_the_core_at_the_next_boundary() {
    // r2 NVIC_ISER0; MOVS r3, #1; STR r3, [r2]; then the start, at halfword 7.
    let mut program = mov32(2, 0xE000_E100).to_vec();
    program.extend([
        0x2301,
        str(3, 2, 0),
        MOVS_R1_0,
        poke(1, START),
        NOP,
        NOP,
        BKPT,
    ]);
    let core = halted::<Lined>(&program, BKPT, DEVICE + LINE);
    assert_eq!(core.stop().map(|stop| stop.pc), Some(ISR));
    let returns = core.bus().fetch(STACK - 8, Width::W32);
    assert_eq!(returns, Ok(CODE + 16));
}
