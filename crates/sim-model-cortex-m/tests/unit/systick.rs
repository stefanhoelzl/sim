//! The author's tests of `SysTick` and of waking through `CortexM::run_until` (specs/architecture/interrupts.md,
//! "The timer on the core's cycles", "Waking"): `SYST_CVR` against the cycles of `costs::m4` [100166 r0p1-04 Table 3-1],
//! the tick at each wrap's instant, a halted core, a store that moves the wrap and then faults on a chip with a model,
//! and a line that rises while the core sleeps, which the board can't record. The toy chip's device has a model that
//! raises its line at an instant. Each scenario runs once to `END` and once cut at every cycle, and ends alike. Every
//! expected value is worked out by hand from the rules of DDI0553 rB.z cited at its test, at 160 MHz, a cycle 6 250 ps,
//! never taken from a run of the code.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, MemoryView, Model, Producer, Shape,
    Target, View,
};
use sim::signal::{Digital, Input, Outputs};
use sim::time::Instant;
use sim_arch_armv8m::{ExecutionState, Fpu, Stop};
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::{CortexM, CortexMChip, Interrupt, Line, Lines};

use crate::agenda::{mov32, str};
use crate::{
    BKPT, ENTRY, FLASH, Flash, PS_PER_CYCLE, RAM, RAM_SIZE, STACK, at, clock, config, handler,
};

/// The device whose model raises the line, in Device memory [DDI0553 rB.z §B7.1.2 p.211]: a store of its word 0 raises
/// the line that many picoseconds later, and any other access is refused.
const DEVICE: u32 = 0x4000_0000;
/// The line's interrupt, and the exception numbers [§B3.9 p.80].
const LINE: u32 = 16 + 3;
const BUS_FAULT: u32 = 5;
const SYS_TICK: u32 = 15;
/// The line's handler.
const ISR: u32 = FLASH + 0x400;

/// `SysTick`'s registers, `NVIC_ISER0`, and SHPR3's word [§D1.2.241 p.1854, §D1.2.186 p.1770, §D1.2.236 p.1847].
const SYST: u32 = 0xE000_E010;
const CSR: u16 = 0;
const RVR: u16 = 4;
const CVR: u16 = 8;
const ISER: u32 = 0xE000_E100;
/// `SYST_CSR`'s ENABLE and COUNTFLAG [§D1.2.241 p.1855].
const COUNTFLAG: u32 = 1 << 16;

/// NOP, WFI, WFE, CPSID i, CPSIE i, BX LR, and `B .`.
const NOP: u16 = 0xBF00;
const WFI: u16 = 0xBF30;
const WFE: u16 = 0xBF20;
const CPSID_I: u16 = 0xB672;
const CPSIE_I: u16 = 0xB662;
const BX_LR: u16 = 0x4770;
const LOOP: u16 = 0xE7FE;

/// The end of a scenario's time, in cycles.
const END: u64 = 1_000;

/// LDR rt, \[rn, #offset\] (T1 [§C2.4.78 p.666]): Load 2.
const fn ldr(rt: u16, rn: u16, offset: u16) -> u16 {
    0x6800 | (offset / 4) << 6 | rn << 3 | rt
}

/// The device's window: 256 bytes, one callback range both ways, no bytes.
struct DeviceShape;

impl MemoryView for DeviceShape {
    const SIZE: u32 = 0x100;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x100,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        if access.offset() != 0 {
            return Err(BusFault::new());
        }
        let rise = access.instant().as_ps() + u64::from(value);
        view.wake_at(Some(Instant::from_ps(rise)));
        Ok(())
    }
}

/// The toy chip: its memories, the device's line, the core's lines, and its clock.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    line: Outputs<Digital, 1>,
    lines: Lines,
    clock: Input<Digital>,
}

struct FromDevice;

impl Producer<Board> for FromDevice {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(DEVICE);
    const OUTPUTS: fn(&mut Board) -> &mut Self::Outputs = |b| &mut b.line;
}

struct DeviceLine;
impl Interrupt<Board> for DeviceLine {
    const NUMBER: u16 = 3;
    type From = FromDevice;
    const LINE: usize = 0;
}

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |b, view, access| sim::memory::read(&mut b.flash, view, access),
            write: |b, view, access, value| sim::memory::write(&mut b.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |b, view, access| sim::memory::read(&mut b.ram, view, access),
            write: |b, view, access, value| sim::memory::write(&mut b.ram, view, access, value),
        },
        Target {
            base: DEVICE,
            shape: Shape::of::<DeviceShape>(),
            read: |_, view, access| sim::memory::read(&mut DeviceShape, view, access),
            write: |_, view, access, value| {
                sim::memory::write(&mut DeviceShape, view, access, value)
            },
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line<DeviceLine>>()];
    const MODELS: &'static [Model<Self>] = &[Model {
        target: DEVICE,
        wake: |b, _, _| b.line.set(0, Digital::HIGH),
    }];
}

impl CortexMChip for Board {
    const CLOCK: fn(&Self) -> &Input<Digital> = |b| &b.clock;
    const FPU: Fpu = Fpu::NONE;
    const INTERRUPTS: u16 = 4;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|b| &mut b.lines);
}

/// The core of the toy chip with `code` at `ENTRY` and `handlers`, every other handler a BKPT.
fn core(code: &[u16], handlers: &[(u32, &[u16])]) -> CortexM<Board> {
    let table = Flash::table()
        .word(FLASH + 4 * LINE, ISR | 1)
        .code(ISR, &[BKPT])
        .code(ENTRY, code);
    let flash = handlers
        .iter()
        .fold(table, |flash, &(n, code)| flash.code(handler(n), code));
    let mut bus = Bus::<Board>::new(Board {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        line: Outputs::new([Digital::LOW]),
        lines: Lines::new(),
        clock: clock(),
    });
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(FLASH, true), bus, translator)
}

/// The core with `code` and `handlers` at `END` or its halt: by one call, and by a call per cycle, which end the same,
/// the core's state, its cycles, its stop, and the chip.
fn ended(code: &[u16], handlers: &[(u32, &[u16])]) -> CortexM<Board> {
    let mut whole = core(code, handlers);
    whole.run_until(at(END));
    let mut cut = core(code, handlers);
    for n in 1..=END {
        cut.run_until(at(n));
    }
    assert_eq!(
        (cut.stop(), cut.cycles()),
        (whole.stop(), whole.cycles()),
        "cut"
    );
    assert_eq!(cut.state(), whole.state(), "cut");
    assert!(cut.bus() == whole.bus(), "the chip of the cut run");
    whole
}

/// r1 `SysTick`'s registers, r0 0, and r3 `csr`; the reload `reload`, the count cleared, and `SYST_CSR` written, by the
/// store that starts at the cycle [`START`].
fn started(reload: u32, csr: u16) -> Vec<u16> {
    let mut code = [mov32(1, SYST), mov32(2, reload)].concat();
    code.extend([0x2000, 0x2300 | csr]);
    code.extend([str(2, 1, RVR), str(0, 1, CVR), str(3, 1, CSR)]);
    code
}

/// The cycle of `started`'s store of `SYST_CSR`, from which the count runs: two MOVW with MOVT, two MOVS, and two STR
/// of 2 cycles.
const START: u64 = 4 + 2 + 4;

/// Where the core stopped: the pc and the instant.
fn halt(core: &CortexM<Board>) -> (u32, Instant) {
    let stop = core.stop().expect("a halt");
    assert_eq!(stop.reason, Stop::Halted);
    (stop.pc, stop.at)
}

/// The word at `addr` of the RAM.
fn ram(core: &CortexM<Board>, addr: u32) -> u32 {
    let ram = core.bus().view(RAM).expect("the RAM has a view");
    let at = (addr - RAM) as usize;
    u32::from_le_bytes([ram[at], ram[at + 1], ram[at + 2], ram[at + 3]])
}

// ---- the count against the cost table ----

/// Two loads of `SYST_CVR` an instruction apart read counts that differ by the cycles of the first load, 2, and of the
/// instruction between them, by its row of the cost table (`costs::m4`): the count at the first load, 2 cycles after
/// the start, is the reload less one. The code of a branch holds what it skips.
#[test]
fn the_count_falls_by_the_cycles_of_each_class() {
    let rows: [(&str, &[u16], u32); 23] = [
        ("NOP", &[NOP], 1),
        ("ADDS r6, #1", &[0x3601], 1),
        ("MULS r6, r6, r6", &[0x4376], 1),
        ("UMULL r6, r7, r6, r7", &[0xFBA6, 0x6707], 1),
        ("SDIV r6, r6, r1", &[0xFB96, 0xF6F1], 7),
        ("LDR r6, [sp]", &[0x9E00], 2),
        ("STR r6, [sp]", &[0x9600], 2),
        ("LDREX r6, [sp]", &[0xE85D, 0x6F00], 2),
        ("LDRD r6, r7, [sp]", &[0xE9DD, 0x6700], 3),
        ("STRD r6, r7, [sp]", &[0xE9CD, 0x6700], 3),
        ("LDM sp, {r6, r7}", &[0xE89D, 0x00C0], 3),
        ("PUSH {r5, r6, r7}", &[0xB4E0], 4),
        ("CBZ r1, not taken", &[0xB101], 1),
        ("CBNZ r1, taken", &[0xB901, BKPT], 3),
        ("B", &[0xE000, BKPT], 3),
        ("TBB [pc, r0]", &[0xE8DF, 0xF000, 0x0001], 4),
        ("IT EQ; NOPEQ", &[0xBF08, NOP], 2),
        ("MRS r6, PRIMASK", &[0xF3EF, 0x8610], 2),
        ("DSB", &[0xF3BF, 0x8F4F], 1),
        ("SEV", &[0xBF40], 1),
        ("SEV; WFE", &[0xBF40, WFE], 2),
        ("CPSIE i", &[CPSIE_I], 2),
        // SVC 1, the entry 12, BX LR 1 + 2, and the return 10.
        ("SVC and its return", &[0xDF00], 26),
    ];
    for (name, between, cycles) in rows {
        let mut code = started(500, 0b101);
        code.push(ldr(4, 1, CVR));
        code.extend(between);
        code.extend([ldr(5, 1, CVR), BKPT]);
        let r = ended(&code, &[(11, &[BX_LR])]).state().r;
        assert_eq!((r[4], r[4] - r[5]), (499, 2 + cycles), "{name}");
    }
}

/// A load that starts one cycle before the wrap reads 1 and no COUNTFLAG, and one that starts at the wrap's cycle reads
/// 0 and COUNTFLAG [IVHDT §B11.1 p.290, §D1.2.241 p.1855], also where the load before it holds the cycle between.
#[test]
fn a_load_at_the_wrap_s_cycle_reads_0_and_countflag() {
    // The store 2 cycles, 6 NOPs: the load at 8 from the start.
    let read = |reload, offset| {
        let mut code = started(reload, 0b101);
        code.extend([NOP; 6]);
        code.extend([ldr(4, 1, offset), BKPT]);
        ended(&code, &[]).state().r[4]
    };
    assert_eq!((read(8, CVR), read(8, CSR)), (1, 0b101));
    assert_eq!((read(7, CVR), read(7, CSR)), (0, 0b101 | COUNTFLAG));
    assert_eq!((read(6, CVR), read(6, CSR)), (6, 0b101 | COUNTFLAG));
}

// ---- the tick ----

/// The tick is entered at the first boundary at or after its wrap's instant, whatever the calls of `run_until`: among
/// divisions of 7 cycles, the frame's return address is the instruction there, and the halt in the handler comes 12
/// cycles after it, the BKPT's one more.
#[test]
fn the_tick_is_entered_at_the_first_boundary_after_the_wrap() {
    for (reload, divisions) in [(15, 2), (16, 3), (22, 3), (23, 4)] {
        let mut code = started(reload, 0b111);
        let after = ENTRY + 2 * u32::try_from(code.len()).expect("a short program");
        // SDIV r6, r6, r1.
        code.extend([0xFB96, 0xF6F1].repeat(9));
        let m = ended(&code, &[]);
        let boundary = START + 2 + 7 * u64::from(divisions);
        assert_eq!(halt(&m), (handler(SYS_TICK), at(boundary + 12 + 1)));
        let back = ram(&m, STACK - 8);
        assert_eq!(back, after + 4 * divisions, "{reload}");
    }
}

/// `SysTick`'s ticks come once a period: with the reload 99, a loop, and a handler that counts, the wraps lie 100, 200,
/// and so on cycles after the start, and nine of them before cycle 1 000.
#[test]
fn a_tick_comes_once_a_period() {
    let mut code = started(99, 0b111);
    code.push(LOOP);
    // ADDS r6, #1; BX LR.
    let m = ended(&code, &[(SYS_TICK, &[0x3601, BX_LR])]);
    assert_eq!((m.state().r[6], m.stop()), (9, None));
}

/// A core halted in Debug state doesn't count [RQSKV §B11.1 p.291]: a later `run_until` leaves the count, and after the
/// resume it goes on from there. The store 2 cycles, a NOP, and the BKPT 1: the load after the resume is 4 cycles from
/// the start.
#[test]
fn the_count_stands_while_the_core_is_halted() {
    let mut code = started(500, 0b111);
    code.extend([NOP, BKPT]);
    let resumed = ENTRY + 2 * u32::try_from(code.len()).expect("a short program");
    code.extend([ldr(4, 1, CVR), ldr(5, 1, CSR), BKPT]);
    for wait in [0, 1, 5_000] {
        let mut m = core(&code, &[]);
        m.run_until(at(END));
        let halted = *m.state();
        assert_eq!(halt(&m), (resumed - 2, at(START + 4)));
        m.run_until(at(END + wait));
        assert_eq!(*m.state(), halted);
        assert_eq!(m.resume(resumed), Ok(()));
        m.run_until(at(2 * END + wait));
        assert_eq!(halt(&m).0, resumed + 4);
        // The reload less 4, plus the cycle in which a count of 0 loads it.
        assert_eq!((m.state().r[4], m.state().r[5]), (497, 0b111));
    }
}

/// STM r1, {r2, r3, r4, r5} over `SYST_CSR`, `SYST_RVR`, `SYST_CVR`, and `SYST_CALIB`, which isn't built, on a chip
/// with a model: the first three stores start the count, and the fourth faults. The STM charges no cycle, so the wrap
/// is the reload plus one, 40, after its start, inside `BusFault`'s handler, whose loop starts 12 cycles after it and
/// takes 3 a turn: the first boundary at or after the wrap is 42.
#[test]
fn a_store_of_several_that_starts_the_count_and_then_faults_is_followed_by_its_tick() {
    let mut code = mov32(1, SYST).to_vec();
    // BUSFAULTENA of SHCSR isn't built as a register: the escalated HardFault, of a higher priority than SysTick,
    // would hold the tick. So the loop is of HardFault, and the tick stays pending.
    code.extend([0x2207, 0x2327, 0xE881, 0x003C]);
    let m = ended(&code, &[(3, &[LOOP])]);
    assert_eq!((m.state().ipsr, m.stop()), (3, None));
    assert_eq!(m.state().pending, 1 << SYS_TICK);
    // With BusFault enabled through the state's seam the tick is taken.
    let run = |step: u64| {
        let mut m = core(&code, &[(BUS_FAULT, &[LOOP])]);
        let s = m.state_mut();
        (s.shcsr, s.shpr[0]) = (1 << 17, 0x40 << 8);
        let mut n = 0;
        while m.stop().is_none() {
            n += step;
            m.run_until(at(n));
        }
        m
    };
    let (whole, cut) = (run(END), run(1));
    assert_eq!(whole.state(), cut.state());
    // Two MOVW and MOVT, two MOVS, then the STM.
    let stm = 4;
    assert_eq!(halt(&whole), (handler(SYS_TICK), at(stm + 42 + 12 + 1)));
    assert_eq!(halt(&cut), halt(&whole));
    assert_eq!(ram(&whole, STACK - 0x40 + 0x18), handler(BUS_FAULT));
}

// ---- a line that rises while the core sleeps ----

/// The program that enables the line's interrupt, has the device raise its line `ps` picoseconds after a store, and
/// executes `then`; and the cycle of that store: three times MOVW with MOVT, MOVS, and STR 2.
fn sleeper(ps: u32, then: &[u16]) -> (Vec<u16>, u64) {
    let mut code = [mov32(1, ISER), mov32(3, DEVICE), mov32(2, ps)].concat();
    code.extend([0x2008, str(0, 1, 0), str(2, 3, 0)]);
    code.extend(then);
    (code, 6 + 1 + 2)
}

/// A line that rises while the core sleeps wakes it at the first edge of its clock at or after the change [RGYCN §B12.2
/// p.294, RHRMJ and RNNDK §B2.1 p.63-64]: the entry starts there, its frame's return address behind the wait, and the
/// handler's BKPT ends 13 cycles later.
#[test]
fn a_line_that_rises_wakes_a_sleeping_core_at_the_next_edge() {
    let cycle = u32::try_from(PS_PER_CYCLE).expect("a short time");
    for wait in [WFI, WFE] {
        for (ps, edge) in [
            (100 * cycle - 1, 100),
            (100 * cycle, 100),
            (100 * cycle + 1, 101),
        ] {
            let (code, store) = sleeper(ps, &[wait, NOP, BKPT]);
            let m = ended(&code, &[]);
            assert_eq!(halt(&m), (ISR, at(store + edge + 12 + 1)), "{ps}");
            let after = ENTRY + 2 * u32::try_from(code.len()).expect("a short program");
            assert_eq!(ram(&m, STACK - 8), after - 4, "{ps}");
        }
    }
}

/// Under PRIMASK the line ends a `WFI`, and the interrupt stays pending until CPSIE [RHRMJ]; a `WFE` sleeps on [RNNDK].
#[test]
fn a_line_that_rises_under_primask_ends_a_wfi_alone() {
    let cycle = u32::try_from(PS_PER_CYCLE).expect("a short time");
    let program = |wait| sleeper(100 * cycle, &[CPSID_I, wait, NOP, CPSIE_I, NOP, BKPT]);
    let (code, store) = program(WFI);
    let m = ended(&code, &[]);
    // NOP 1 and CPSIE 2 after the wake-up.
    assert_eq!(halt(&m), (ISR, at(store + 100 + 3 + 12 + 1)));
    let after = ENTRY + 2 * u32::try_from(code.len()).expect("a short program");
    assert_eq!(ram(&m, STACK - 8), after - 4);
    let m = ended(&program(WFE).0, &[]);
    assert_eq!(m.stop(), None);
    let sleeping = u32::from(ExecutionState::Sleeping);
    assert_eq!(m.state().execution_state, sleeping);
    assert_eq!(m.state().interrupts.pending(0), 1 << 3);
}

/// A sleeping core that both a tick and a line would wake wakes at the earlier: the tick's wrap 81 cycles after the
/// store of `SYST_CSR`, about 102 from the program's start; the line 50 and 200 after its own store, before and after
/// it.
#[test]
fn the_earlier_of_a_wrap_and_a_line_wakes_the_core() {
    let cycle = u32::try_from(PS_PER_CYCLE).expect("a short time");
    for (line, pc) in [(50, ISR), (200, handler(SYS_TICK))] {
        let (mut code, _) = sleeper(line * cycle, &[]);
        code.extend(started(80, 0b111));
        code.extend([WFI, BKPT]);
        assert_eq!(halt(&ended(&code, &[])).0, pc, "{line}");
    }
}

/// With nothing that wakes it the core sleeps to the instant of each call.
#[test]
fn a_core_with_nothing_to_wake_it_sleeps_to_the_end() {
    let mut m = core(&[WFI, BKPT], &[]);
    for n in [2, 3, 700, 100_000] {
        assert_eq!(m.run_until(at(n)), at(n));
    }
    let sleeping = u32::from(ExecutionState::Sleeping);
    assert_eq!((m.state().execution_state, m.stop()), (sleeping, None));
}
