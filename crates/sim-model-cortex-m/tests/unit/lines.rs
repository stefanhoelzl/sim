//! The author's tests of the interrupt lines of a chip (specs/architecture/interrupts.md, "Interrupt lines"), on a toy
//! chip whose model raises and lowers two lines, at instants and at stores of the core, and whose host code moves a
//! third.
//! A line that rises is taken at the first instruction boundary at or after its instant; one held high runs its handler
//! again; a pulse between two runs is taken once; and a line's change at any boundary, the ones where the core decides
//! what it takes among them, gives one end however the runs are cut: the core's state, its cycles, and the chip. Every
//! expected value is worked out by hand from the rules of DDI0553 rB.z, cited at its test, and from the cycles of
//! `costs::m4` [100166 r0p1-04 Table 3-1] at 160 MHz, a cycle 6 250 ps, never taken from a run of the code.

use core::num::NonZeroU32;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, MemoryView, Model, Producer, Shape,
    Target, View,
};
use sim::signal::{Digital, Input, Level, Outputs, Word};
use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Freq, Instant};
use sim::{Budget, CoreState, Moved};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Fpu, PriorityBits, Stop};
use sim_engine::__private::stats;
use sim_engine::{Core, TrackedBus, Translator};
use sim_model_bench::memory::Ram;
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::{CortexM, CortexMChip, Interrupt, Line, Lines, costs};
use sim_test_support::allocations;

use crate::agenda::{mov32, str};
use crate::{
    BKPT, ENTRY, FLASH, Flash, HARD_FAULT, PS_PER_CYCLE, RAM, RAM_SIZE, STACK, SV_CALL, at, clock,
    config, grid, handler,
};

/// The device whose model drives the lines, in Device memory [DDI0553 rB.z §B7.1.2 p.211, the default memory map].
const DEVICE: u32 = 0x4000_0000;
/// Its registers, each a word a store writes: `RISE` raises line A that many picoseconds after the store, `PULSE` too
/// and lowers it 1 ps later, both by the model's wake-ups; `SET_A` and `SET_B` set a line's level to bit 0; `RISE_AHEAD`
/// and `PULSE_AHEAD` do as `RISE` and `PULSE`, the signal set whole at the store, and `TRAIN_AHEAD` sets 8 periods of 40
/// cycles from then on, high for 20; a store to any other raises line A and is refused.
const RISE: u16 = 0x00;
const PULSE: u16 = 0x04;
const SET_A: u16 = 0x08;
const SET_B: u16 = 0x0C;
const FAULT: u16 = 0x10;
const RISE_AHEAD: u16 = 0x20;
const PULSE_AHEAD: u16 = 0x24;
const TRAIN_AHEAD: u16 = 0x28;

/// The exception numbers of the interrupts of the device's lines and of the host's, the Cortex-M33's last one [DDI0553
/// rB.z §B3.9 p.80].
const A: u32 = 16 + 40;
const B: u32 = 16 + 5;
const HOST: u32 = 16 + 479;
/// `BusFault` and `PendSV`.
const BUS_FAULT: u32 = 5;
const PEND_SV: u32 = 14;

/// The vector table, of 496 entries, at a multiple of 2 KiB; the handlers of the lines' interrupts, and `SVCall`'s and
/// `PendSV`'s longer ones.
const VTOR: u32 = FLASH + 0x800;
const ISR_A: u32 = FLASH + 0x400;
const ISR_B: u32 = FLASH + 0x440;
const ISR_HOST: u32 = FLASH + 0x480;
const SVC_HANDLER: u32 = FLASH + 0x4C0;
const PEND_SV_HANDLER: u32 = FLASH + 0x500;
const HARD_FAULT_HANDLER: u32 = FLASH + 0x540;

/// The registers of the core that a program writes: `NVIC_ISER0`, `NVIC_IPR0`, ICSR and its PENDSVSET, SHPR2, and
/// SHPR3 [DDI0553 rB.z §D1.2.186 p.1770, §D1.2.185 p.1769, §D1.2.126 p.1675-1676, §D1.2.235 p.1846, §D1.2.236 p.1847].
const ISER: u32 = 0xE000_E100;
const IPR: u32 = 0xE000_E400;
const ICSR: u32 = 0xE000_ED04;
const PENDSVSET: u32 = 1 << 28;
const SHPR2: u32 = 0xE000_ED1C;
const SHPR3: u32 = 0xE000_ED20;

/// Where the handlers log their frames' return addresses, by r4, and their marks, by r6.
const LOG: u32 = RAM + 0x100;
const MARKS: u32 = RAM + 0x200;

/// SVC #0; CPSID i and CPSIE i [§C2.4.43 p.607]; WFI (T1); NOP; BX LR.
const SVC: u16 = 0xDF00;
const CPSID_I: u16 = 0xB672;
const CPSIE_I: u16 = 0xB662;
const WFI: u16 = 0xBF30;
const NOP: u16 = 0xBF00;
const BX_LR: u16 = 0x4770;

/// What the device's model does at its next wake-up.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    Rise,
    Pulse,
    Fall,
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

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The device's outputs: its lines.
const LINE_A: usize = 0;
const LINE_B: usize = 1;

/// The toy chip: its memories, the device's lines and what its model does next, the host's line, the core's lines, and
/// its clock.
#[derive(Clone, Debug, PartialEq)]
struct Wired {
    flash: sim_model_bench::memory::Flash<0x1000>,
    ram: Ram<RAM_SIZE>,
    device: Outputs<Digital, 2>,
    next: Next,
    host: Outputs<Digital, 1>,
    lines: Lines,
    clock: Input<Digital>,
}

/// Line A as the store `register` sets it whole, from the instant `at` on.
fn ahead(register: u16, at: Instant) -> Digital {
    let one = NonZeroU32::MIN;
    let ticks = |freq| Clock::new(freq, at);
    match register {
        RISE_AHEAD => {
            let high = Word::new(1, 1).expect("one bit");
            Digital::bits(ticks(Freq::MAX), one, high, Level::Low, Level::High)
        }
        PULSE_AHEAD => Digital::pulse(ticks(Freq::MAX), CycleAt::ZERO),
        _ => {
            let mhz8 = Freq::from_hz(8_000_000).expect("8 MHz is a frequency");
            Digital::periodic(ticks(mhz8), one, one, NonZeroU32::new(8), Level::Low)
        }
    }
}

/// A store of `value` at `access` of the device.
fn store(w: &mut Wired, view: &mut View<'_>, access: Access, value: u32) -> Result<(), BusFault> {
    let level = Digital::hold(Level::from(value & 1 == 1));
    let at = Instant::from_ps(access.instant().as_ps() + u64::from(value));
    let mut arm = |next| {
        w.next = next;
        view.wake_at(Some(at));
    };
    match u16::try_from(access.offset()).expect("an offset of the window") {
        RISE => arm(Next::Rise),
        PULSE => arm(Next::Pulse),
        SET_A => w.device.set(LINE_A, level),
        SET_B => w.device.set(LINE_B, level),
        register @ (RISE_AHEAD | PULSE_AHEAD | TRAIN_AHEAD) => {
            w.device.set(LINE_A, ahead(register, at));
        }
        _ => {
            w.device.set(LINE_A, Digital::HIGH);
            return Err(BusFault::new());
        }
    }
    Ok(())
}

/// The device's wake-up at `at`.
fn wake(w: &mut Wired, view: &mut View<'_>, at: Instant) {
    let level = Level::from(w.next != Next::Fall);
    w.device.set(LINE_A, level.into());
    if w.next == Next::Pulse {
        w.next = Next::Fall;
        view.wake_at(Some(Instant::from_ps(at.as_ps() + 1)));
    }
}

/// The device's outputs, and the host's, a producer with no target.
struct Device;
impl Producer<Wired> for Device {
    type Outputs = Outputs<Digital, 2>;
    const BASE: Option<u32> = Some(DEVICE);
    const OUTPUTS: fn(&mut Wired) -> &mut Self::Outputs = |w| &mut w.device;
}

struct Host;
impl Producer<Wired> for Host {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = None;
    const OUTPUTS: fn(&mut Wired) -> &mut Self::Outputs = |w| &mut w.host;
}

struct LineA;
impl Interrupt<Wired> for LineA {
    const NUMBER: u16 = 40;
    type From = Device;
    const LINE: usize = LINE_A;
}

struct LineB;
impl Interrupt<Wired> for LineB {
    const NUMBER: u16 = 5;
    type From = Device;
    const LINE: usize = LINE_B;
}

struct HostLine;
impl Interrupt<Wired> for HostLine {
    const NUMBER: u16 = 479;
    type From = Host;
    const LINE: usize = 0;
}

impl Chip for Wired {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |w, view, access| sim::memory::read(&mut w.flash, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.ram, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.ram, view, access, value),
        },
        Target {
            base: DEVICE,
            shape: Shape::of::<DeviceShape>(),
            read: |_, view, access| sim::memory::read(&mut DeviceShape, view, access),
            write: store,
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[
        Connection::of::<Line<HostLine>>(),
        Connection::of::<Line<LineA>>(),
        Connection::of::<Line<LineB>>(),
    ];
    const MODELS: &'static [Model<Self>] = &[Model {
        target: DEVICE,
        wake,
    }];
}

impl CortexMChip for Wired {
    const CLOCK: fn(&Self) -> &Input<Digital> = |w| &w.clock;
    const FPU: Fpu = Fpu::NONE;
    const INTERRUPTS: u16 = 480;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|w| &mut w.lines);
}

/// Each number has one connection (specs/architecture/interrupts.md, "Interrupt lines").
#[test]
fn no_two_lines_of_the_toy_chip_share_a_number() {
    let mut numbers = [LineA::NUMBER, LineB::NUMBER, HostLine::NUMBER];
    numbers.sort_unstable();
    assert!(numbers.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(numbers.len(), Wired::CONNECTIONS.len());
}

// ---- the programs ----

/// The store of `value` at the address `addr`: MOVW and MOVT of each into r2 and r3, and STR: 6 cycles.
fn poke(addr: u32, value: u32) -> Vec<u16> {
    [&mov32(2, addr)[..], &mov32(3, value), &[str(3, 2, 0)]].concat()
}

/// The priority `priority` of exception `n`, an interrupt, stored in the word of `NVIC_IPRn` that it has alone here.
fn priority(n: u32, priority: u32) -> Vec<u16> {
    let n = n - 16;
    poke(IPR + (n & !3), priority << (8 * (n % 4)))
}

/// The enable of exception `n`, an interrupt.
fn enable(n: u32) -> Vec<u16> {
    let n = n - 16;
    poke(ISER + 4 * (n / 32), 1 << (n % 32))
}

/// r1 the device, r4 and r6 the logs, line A's interrupt at 0x40, B's at `b`, and the host's at 0x80, each enabled;
/// then `body`; and the address of `body`.
fn program(b: u32, body: &[u16]) -> (Vec<u16>, u32) {
    let mut code = [mov32(1, DEVICE), mov32(4, LOG), mov32(6, MARKS)].concat();
    for (n, value) in [(A, 0x40), (B, b), (HOST, 0x80)] {
        code.extend(priority(n, value));
        code.extend(enable(n));
    }
    let start = ENTRY + 2 * u32::try_from(code.len()).expect("a short program");
    code.extend(body);
    (code, start)
}

/// MOVS r0, #mark; STRB r0, [r6], #1 (T3 [§C2.4.226 p.916]): the mark `mark` behind those before it, by one store with
/// its increment, so that no handler between the two loses one.
const fn mark(mark: u16) -> [u16; 3] {
    [0x2000 | mark, 0xF806, 0x0B01]
}

/// MOVS r0, #0, and MOV r0, r5: the level that a line's handler stores.
const LOWERED: u16 = 0x2000;
const RUNS: u16 = 0x4628;

/// A line's handler: its frame's return address logged, `digit`, one more in r5, the store of `level` to the device's
/// register `set`, and BX LR.
fn isr(digit: u16, set: u16, level: u16) -> Vec<u16> {
    let [value, strb, post] = mark(digit);
    vec![
        // LDR r0, [sp, #0x18] (T2 [§C2.4.78 p.666]); STR r0, [r4], #4 (T4 [§C2.4.224 p.912]).
        0x9806,
        0xF844,
        0x0B04,
        value,
        strb,
        post,
        0x3501, // ADDS r5, #1
        level,
        str(0, 1, set),
        BX_LR,
    ]
}

/// CMP r5, #n; BNE back to it; BKPT: the wait for `n` handlers.
const fn wait_for(n: u16) -> [u16; 3] {
    [0x2D00 | n, 0xD1FD, BKPT]
}

/// The flash with the vector table at [`VTOR`], `code` at [`ENTRY`], and the handlers: the lines' lower theirs, A's
/// marks 1, B's 2, and the host's 6, which lowers none; `SVCall`'s marks 3 and pends `PendSV`, whose marks 4; every
/// other a BKPT.
fn flash(code: &[u16]) -> Flash {
    let vectors = [
        (A, ISR_A),
        (B, ISR_B),
        (HOST, ISR_HOST),
        (SV_CALL, SVC_HANDLER),
        (PEND_SV, PEND_SV_HANDLER),
        (HARD_FAULT, HARD_FAULT_HANDLER),
        (BUS_FAULT, handler(BUS_FAULT)),
    ];
    let mut svc = mark(3).to_vec();
    svc.extend(poke(ICSR, PENDSVSET));
    svc.extend([NOP, BX_LR]);
    let table = Flash::table()
        .word(VTOR, STACK)
        .word(VTOR + 4, ENTRY | 1)
        .code(ENTRY, code)
        .code(ISR_A, &isr(1, SET_A, LOWERED))
        .code(ISR_B, &isr(2, SET_B, LOWERED))
        .code(ISR_HOST, &[&mark(6)[..], &[BX_LR]].concat())
        .code(SVC_HANDLER, &svc)
        .code(PEND_SV_HANDLER, &[&mark(4)[..], &[BX_LR]].concat())
        .code(HARD_FAULT_HANDLER, &[BKPT]);
    vectors
        .into_iter()
        .fold(table, |flash, (n, at)| flash.word(VTOR + 4 * n, at | 1))
}

/// The bus of the toy chip with `flash`, line A at `a`.
fn bus(flash: &Flash, a: Level) -> Bus<Wired> {
    let mut bus = Bus::<Wired>::new(Wired {
        flash: sim_model_bench::memory::Flash,
        ram: Ram,
        device: Outputs::new([a.into(), Digital::LOW]),
        next: Next::Rise,
        host: Outputs::new([Digital::LOW]),
        lines: Lines::new(),
        clock: clock(),
    });
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    bus
}

/// The core of the toy chip with `flash`.
fn core(flash: &Flash) -> CortexM<Wired> {
    let translator = Translator::new().expect("the translator builds");
    CortexM::new(config(VTOR, true), bus(flash, Level::Low), translator)
}

/// The core with `flash` once it halts: in one run, and by runs cut at every cycle, which end the same, the core's
/// state, its cycles, its stop, and the chip with its memory and its lines.
fn halted(flash: &Flash) -> CortexM<Wired> {
    const END: u64 = 1_000;
    let mut whole = core(flash);
    whole.run_until(at(END));
    let stop = whole.stop();
    assert_eq!(stop.map(|stop| stop.reason), Some(Stop::Halted), "a halt");
    let mut cut = core(flash);
    let mut n = 0;
    while cut.stop().is_none() {
        n += 1;
        cut.run_until(at(n));
    }
    assert_eq!((cut.stop(), cut.cycles()), (stop, whole.cycles()), "cut");
    assert_eq!(cut.state(), whole.state(), "cut");
    assert!(cut.bus() == whole.bus(), "the chip of the cut run");
    whole
}

/// The bytes of the RAM from `addr` on.
fn bytes<const N: usize>(bus: &Bus<Wired>, addr: u32) -> [u8; N] {
    let ram = bus.view(RAM).expect("the RAM has a view");
    let at = (addr - RAM) as usize;
    core::array::from_fn(|k| ram[at + k])
}

/// The marks of the handlers in their order, a hex digit each.
fn order(core: &CortexM<Wired>) -> u32 {
    let marks: [u8; 8] = bytes(core.bus(), MARKS);
    marks
        .into_iter()
        .take_while(|&mark| mark != 0)
        .fold(0, |order, mark| order << 4 | u32::from(mark))
}

/// The marks, and the pc the core halted at.
fn marks(core: &CortexM<Wired>) -> (u32, u32) {
    (order(core), core.state().pc)
}

/// The word `n` of the log: the return address of the `n`-th frame that a line's handler saw.
fn logged(core: &CortexM<Wired>, n: u32) -> u32 {
    u32::from_le_bytes(bytes(core.bus(), LOG + 4 * n))
}

/// Whether the interrupt of exception `n` is pending, and active.
fn held(core: &CortexM<Wired>, n: u32) -> [bool; 2] {
    let (i, word, bit) = (
        &core.state().interrupts,
        (n - 16) / 32,
        1 << ((n - 16) % 32),
    );
    [i.pending(word) & bit != 0, i.active(word) & bit != 0]
}

// ---- a line that moves ----

/// A line that rises at an instant between two instructions, or inside one, is taken at the first boundary at or after
/// it: the frame's return address is the instruction there [§B12.2 p.294, RGYCN; §B3.18 p.105]. The store that arms the
/// model takes 2 cycles from its instant, each NOP after it one.
#[test]
fn a_line_that_rises_at_an_instant_is_taken_at_the_first_boundary_after_it() {
    for (ps, nops) in [
        (1, 0),
        (2 * PS_PER_CYCLE, 0),
        (2 * PS_PER_CYCLE + 1, 1),
        (3 * PS_PER_CYCLE, 1),
        (3 * PS_PER_CYCLE + 1, 2),
        (6 * PS_PER_CYCLE - 1, 4),
    ] {
        let mut body = mov32(0, u32::try_from(ps).expect("a short delay")).to_vec();
        body.push(str(0, 1, RISE));
        body.extend([NOP; 8]);
        body.push(BKPT);
        let (code, start) = program(0x20, &body);
        let m = halted(&flash(&code));
        assert_eq!(marks(&m), (1, start + 10 + 16), "{ps}");
        assert_eq!(logged(&m, 0), start + 10 + 2 * nops, "{ps}");
        assert_eq!(held(&m, A), [false, false], "{ps}");
    }
}

/// A line held high when its handler returns runs the handler again [§B12.2 p.294, IWTFS], by a tail chain, whose frame
/// is the first one's; once lowered, no more.
#[test]
fn a_line_held_high_runs_its_handler_again() {
    // The handler stores r5, its runs: the level stays high in the first, 1, and falls in the second, 2.
    let mut body = vec![0x2001, str(0, 1, SET_A)]; // MOVS r0, #1
    body.extend(wait_for(2));
    let (code, start) = program(0x20, &body);
    let flash = flash(&code).code(ISR_A, &isr(1, SET_A, RUNS));
    let m = halted(&flash);
    assert_eq!(marks(&m), (0x11, start + 8));
    assert_eq!([logged(&m, 0), logged(&m, 1)], [start + 4, start + 4]);
}

/// A pulse, whose fall comes 1 ps after its rise, before the core's next boundary or at its next one, runs the handler
/// one time [§B12.2 p.294, IWTFS].
#[test]
fn a_pulse_between_two_runs_is_taken_once() {
    for ps in [3 * PS_PER_CYCLE, 3 * PS_PER_CYCLE + 100] {
        let mut body = mov32(0, u32::try_from(ps).expect("a short delay")).to_vec();
        body.push(str(0, 1, PULSE));
        body.extend([NOP; 40]);
        body.push(BKPT);
        let (code, _) = program(0x20, &body);
        let keeps = isr(1, SET_B, LOWERED);
        let m = halted(&flash(&code).code(ISR_A, &keeps));
        assert_eq!((order(&m), held(&m, A)), (1, [false; 2]));
        assert_eq!(m.bus().state().device.values()[LINE_A], Digital::LOW);
    }
}

/// Two lines that rise at one boundary, under PRIMASK, are taken by their priorities, then by their numbers [§B3.13
/// p.95, RCQRV].
#[test]
fn two_lines_are_taken_by_priority_then_by_number() {
    for (b, order) in [(0x20, 0x21), (0x40, 0x21), (0x60, 0x12)] {
        let mut body = vec![CPSID_I, 0x2001, str(0, 1, SET_A), str(0, 1, SET_B), CPSIE_I];
        body.extend(wait_for(2));
        let (code, start) = program(b, &body);
        let m = halted(&flash(&code));
        assert_eq!(marks(&m), (order, start + 14), "{b:#x}");
        assert_eq!(logged(&m, 0), start + 10, "{b:#x}");
    }
}

/// A line that an access of the core raises is taken at the boundary after the access's instruction.
#[test]
fn a_line_that_a_store_raises_is_taken_after_the_store() {
    let (code, start) = program(0x20, &[0x2001, str(0, 1, SET_B), NOP, BKPT]);
    let m = halted(&flash(&code));
    assert_eq!(marks(&m), (2, start + 6));
    assert_eq!(logged(&m, 0), start + 4);
}

/// The line of a disabled interrupt pends it [§B12.2 p.294, IBLWR], and it is taken at the boundary after its enable.
#[test]
fn a_line_that_rose_while_its_interrupt_was_disabled_is_taken_at_the_enable() {
    let disable = poke(ISER + 0x80 + 4, 1 << 8);
    let mut body = [&disable[..], &[0x2001, str(0, 1, SET_A), NOP, NOP]].concat();
    body.extend(enable(A));
    let end = u32::try_from(body.len()).expect("a short program");
    body.extend([NOP, BKPT]);
    let (code, start) = program(0x20, &body);
    let m = halted(&flash(&code));
    assert_eq!(marks(&m), (1, start + 2 * end + 2));
    assert_eq!(logged(&m, 0), start + 2 * end);
}

/// An output that is high from the bus's construction is delivered there, and the core takes the line's change before
/// its first run, also in a call that runs nothing.
#[test]
fn a_line_high_before_the_first_run_pends() {
    let (code, _) = program(0x20, &wait_for(1));
    let translator = Translator::new().expect("the translator builds");
    let bus = bus(&flash(&code), Level::High);
    let mut m = CortexM::new(config(VTOR, true), bus, translator);
    assert_eq!(held(&m, A), [false; 2]);
    m.run_until(at(0));
    assert_eq!((held(&m, A), m.cycles()), ([true, false], CycleAt::ZERO));
    m.run_until(at(200));
    assert_eq!((order(&m), held(&m, A)), (1, [false; 2]));
}

/// Host code's change of a line waits for the next run, whose start takes it, before the next instruction.
#[test]
fn a_line_that_host_code_moves_is_taken_in_the_next_run() {
    let (code, start) = program(0x20, &[0xE7FE]); // B .
    let mut m = core(&flash(&code));
    m.run_until(at(100));
    assert_eq!((m.state().pc, order(&m)), (start, 0));
    m.drive(|w| w.host.set(0, Digital::HIGH));
    assert_eq!(held(&m, HOST), [false; 2], "the core hasn't run since");
    m.drive(|w| w.host.set(0, Digital::LOW));
    m.run_until(at(200));
    assert_eq!((order(&m), held(&m, HOST)), (6, [false; 2]));
    assert_eq!(m.state().pc, start);
}

/// On another clock, set beside the line, the core takes the interrupt at its next run's start all the same: the
/// entry's 12 cycles are the new clock's, 80 MHz, twice as long.
#[test]
fn a_line_that_rises_with_a_new_clock_is_taken_on_it() {
    let (code, _) = program(0x20, &[0xE7FE]); // B .
    let mut m = core(&flash(&code).code(ISR_HOST, &[BKPT]));
    m.run_until(at(100));
    let (cycles, now) = (m.cycles(), m.cycles().get());
    m.drive(|w| {
        w.host.set(0, Digital::HIGH);
        let half = Freq::from_hz(80_000_000).expect("80 MHz is a frequency");
        w.clock = Input::new(Digital::clock(Clock::new(half, at(now))));
    });
    m.run_until(at(now + 200));
    let stop = m.stop().expect("the handler's BKPT halts");
    let taken = m.cycles() - cycles;
    assert_eq!((stop.pc, stop.at), (ISR_HOST, at(now + 2 * taken.get())));
}

/// A halted core takes no line's change; after the debugger's resume the change is taken, before the first instruction
/// [§B13.5 p.337, RRMKS].
#[test]
fn a_line_that_moves_while_the_core_is_halted_is_taken_after_its_resume() {
    let (code, start) = program(0x20, &[BKPT, NOP, BKPT]);
    let mut m = core(&flash(&code).code(ISR_HOST, &[BKPT]));
    m.run_until(at(100));
    assert_eq!(m.stop().map(|stop| stop.pc), Some(start));
    m.drive(|w| w.host.set(0, Digital::HIGH));
    m.run_until(at(200));
    assert_eq!(held(&m, HOST), [false; 2]);
    assert_eq!(m.resume(start + 2), Ok(()));
    m.run_until(at(300));
    assert_eq!(m.stop().map(|stop| stop.pc), Some(ISR_HOST));
    let back = u32::from_le_bytes(bytes(m.bus(), STACK - 8));
    assert_eq!(back, start + 2, "the frame's return address");
}

/// A line pends its interrupt for a sleeping core too, which wakes and takes it [§B2.1 p.64, RHRMJ]: its frame's return
/// address is behind the `WFI`.
#[test]
fn a_line_wakes_a_sleeping_core_which_takes_its_interrupt() {
    let mut body = mov32(0, 40 * 6_250).to_vec();
    body.extend([str(0, 1, RISE), WFI, BKPT]);
    let (code, start) = program(0x20, &body);
    let m = halted(&flash(&code));
    let after = start + 2 * u32::try_from(body.len()).expect("a short program") - 2;
    assert_eq!((marks(&m), logged(&m, 0)), ((0x1, after), after));
    assert_eq!(held(&m, A), [false; 2]);
}

/// A core that lines interrupt again and again, warm, compiles nothing, though the hand-over reaches the chip's state,
/// and allocates nothing, across changes of a line and without one (coding-guidelines.md, "Runtime hygiene").
#[test]
fn runs_across_changes_of_a_line_allocate_and_compile_nothing() {
    // MOVS r0, #1; STR r0, [r1, #SET_A]; B back to the MOVS (T2, -8).
    let (code, _) = program(0x20, &[0x2001, str(0, 1, SET_A), 0xE7FC]);
    let mut m = core(&flash(&code));
    let runs = |core: &mut CortexM<Wired>, from: u64| {
        for n in 1..500 {
            core.run_until(at(from + 97 * n));
        }
    };
    runs(&mut m, 0);
    let compiled = |core: &CortexM<Wired>| {
        let stats = stats(translator(core));
        (stats.blocks, stats.flushes)
    };
    let (before, taken) = (compiled(&m), m.state().r[5]);
    let counted = allocations(|| runs(&mut m, 97 * 500));
    assert_eq!((counted, compiled(&m)), (0, before));
    assert!(m.state().r[5] > taken + 1_000);
}

// ---- a change at each boundary where the core decides ----

/// The program of the sweep: line A at 0x20 rises `cycles` cycles after a store; then SVC, `SVCall` at 0x40, whose
/// handler pends `PendSV` at 0x60, which its return tail-chains; CPSID; NOP; CPSIE; NOP; and the wait for line A's
/// handler. The marks, the return address of A's frame, and the address after the SVC.
fn swept(cycles: u64) -> (u32, u32, u32) {
    let mut body = priority(A, 0x20);
    body.extend(poke(SHPR2, 0x40 << 24));
    body.extend(poke(SHPR3, 0x60 << 16));
    body.extend(mov32(
        0,
        u32::try_from(cycles * PS_PER_CYCLE).expect("a short delay"),
    ));
    body.extend([str(0, 1, RISE), SVC]);
    let after = u32::try_from(body.len()).expect("a short program");
    body.extend([CPSID_I, NOP, CPSIE_I, NOP]);
    body.extend(wait_for(1));
    let (code, start) = program(0x20, &body);
    let m = halted(&flash(&code));
    assert_eq!(m.state().r[5], 1, "{cycles}: one run of A's handler");
    assert_eq!((m.state().pending, m.state().active), (0, 0));
    (order(&m), logged(&m, 0), start + 2 * after)
}

/// Whether a rise of the line at some cycle of `cycles` gave the marks `marks` and the frame's return address `offset`
/// bytes after the SVC's.
fn seen(cycles: core::ops::Range<u64>, marks: u32, offset: u32) -> bool {
    let mut seen = false;
    for cycle in cycles {
        let (order, back, after) = swept(cycle);
        assert!([0x134, 0x314, 0x341].contains(&order), "{cycle}: {order:x}");
        seen |= (order, back) == (marks, after + offset);
    }
    seen
}

/// A rise at the boundary after the SVC, before `SVCall`'s entry: the interrupt, of higher priority, is entered with
/// the SVC's return address, and its return tail-chains `SVCall` [§E2.1.196 p.2012 lines 69-92, §B3.13 p.95]. The
/// store's 2 cycles and the SVC's one come before it.
#[test]
fn a_line_that_rises_after_an_svc_is_entered_before_svcall() {
    assert!(seen(1..10, 0x134, 0));
}

/// A rise at each boundary of `SVCall`'s handler preempts it; one at the boundary between its return and the entry of
/// `PendSV`, already decided, takes the tail chain with `SVCall`'s frame, whose return address is the SVC's [§B3.13
/// p.95, §E2.1.400 p.2079]. The handler ends 1 + 12 + 3 + 6 + 1 + 3 cycles after the store's 2, its return 10 later.
#[test]
fn a_line_that_rises_between_a_return_and_its_tail_chain_takes_the_tail_chain() {
    assert!(seen(28..40, 0x314, 0));
}

/// A rise under PRIMASK is taken at the boundary after CPSIE [§B3.13 p.93], whose address is the third after the SVC's.
#[test]
fn a_line_that_rises_under_primask_is_taken_after_cpsie() {
    assert!(seen(60..72, 0x341, 6));
}

/// The other boundaries of the sweep, whose cut runs end alike.
#[test]
fn a_line_that_rises_at_any_other_boundary_gives_one_end() {
    seen(10..28, 0, 0);
}

/// As above, from `PendSV`'s entry to its return.
#[test]
fn a_line_that_rises_in_the_tail_chained_handler_gives_one_end() {
    seen(40..60, 0, 0);
}

/// A store that raises the line and faults: the fault is taken, `HardFault` by escalation, which the interrupt doesn't
/// preempt [§B3.13 p.93]; its handler steps over the store, and its return tail-chains the interrupt.
#[test]
fn a_line_that_a_faulting_store_raises_waits_for_hard_fault_s_return() {
    let (code, start) = program(0x20, &[str(0, 1, FAULT), NOP, BKPT]);
    // LDR r0, [sp, #0x18]; ADDS r0, #2; STR r0, [sp, #0x18]; the mark 5; BX LR.
    let skip = [&[0x9806, 0x3002, 0x9006], &mark(5)[..], &[BX_LR]].concat();
    let m = halted(&flash(&code).code(HARD_FAULT_HANDLER, &skip));
    assert_eq!(marks(&m), (0x51, start + 4));
    assert_eq!(logged(&m, 0), start + 2);
}

/// `BusFault` enabled: SHCSR's BUSFAULTENA [§D1.2.233 p.1836]; BFSR's STKERR, CFSR bit 12 [§D1.2.7 p.1467-1469].
const BUSFAULTENA: u32 = 1 << 17;
const STKERR: u32 = 1 << 12;

/// The engine's core of the toy chip, which the test drives in place of `CortexM` for the state's seam: an SVC on the
/// process stack, which lies in the device, `BusFault` enabled at 0x40, `SVCall` at 0x60, and line A's interrupt at
/// 0x20; run by runs of `step` cycles, the line handed over before each as `CortexM` does, until it halts.
fn an_entry_whose_store_raises_the_line(step: u64) -> ((Core<Armv8m>, TrackedBus<Wired>), u64) {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let mut arch = Armv8m::new(config, costs::m4)
        .expect("the configuration is valid")
        .with_interrupts(480)
        .expect("at most 496 interrupts");
    let flash = flash(&[SVC, BKPT]).code(ISR_A, &[BKPT]);
    let bus = bus(&flash, Level::Low);
    arch.reset(&bus, VTOR, true);
    let s = arch.state_mut();
    (s.control, s.sp, s.other_sp) = (0b10, DEVICE + 0x100, STACK);
    (s.shcsr, s.shpr) = (BUSFAULTENA, [0x40 << 8, 0x60 << 24, 0]);
    s.set_priorities(10, 0x20, 0xFF);
    s.enable_interrupts(1, 1 << 8);
    let (mut core, mut bus) = (Core::new(arch), TrackedBus::new(bus));
    let mut translator = Translator::<Armv8m, Wired>::new().expect("the translator builds");
    let (mut cycles, mut told) = (0, false);
    loop {
        assert!(cycles < 1_000, "a halt");
        bus.wake(at(cycles), at(cycles + step));
        core.hand_over(&mut bus, |w, input| {
            if w.device.values()[LINE_A] == Digital::HIGH && !told {
                told = true;
                input(40, Moved::Rose);
            }
        });
        let budget = Budget {
            clock: CoreClock::new(grid().renumbered(CycleAt::new(cycles))),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(step),
        };
        let progress = translator.run(&mut core, &mut bus, budget);
        cycles += progress.cycles.get();
        if progress.core != CoreState::Running {
            return ((core, bus), cycles);
        }
    }
}

/// The first store of `SVCall`'s frame raises the line and faults, STKERR, and the run ends inside the entry. The
/// derived `BusFault` beats `SVCall` and is entered [§E2.1.103 p.1962 lines 32-64]; the interrupt of higher priority
/// preempts it before its handler's first instruction [§B3.13 p.93]: its frame, on the main stack, returns there.
#[test]
fn a_line_that_a_frame_s_store_raises_is_taken_before_the_fault_handler_s_first_instruction() {
    let ((whole, bus), cycles) = an_entry_whose_store_raises_the_line(500);
    let ((cut, cut_bus), cut_cycles) = an_entry_whose_store_raises_the_line(1);
    assert_eq!(
        (cut.arch().state(), cut_cycles),
        (whole.arch().state(), cycles)
    );
    assert!(cut_bus.bus() == bus.bus(), "the chip of the cut run");
    let s = whole.arch().state();
    assert_eq!((s.pc, s.ipsr, s.cfsr), (ISR_A, A, STKERR));
    assert_eq!(s.active, 1 << 16 | 1 << BUS_FAULT);
    assert_eq!((s.pending, s.sp), (1 << SV_CALL, STACK - 0x20));
    let back = u32::from_le_bytes(bytes(bus.bus(), STACK - 8));
    assert_eq!(back, handler(BUS_FAULT), "the frame's return address");
}

// ---- a line that moves by itself, with no change delivered ----

/// The core after the store of `ps` to the device's `register`, then `body` and a BKPT, with `isr` as line A's handler,
/// once it halts; and the address of `body`.
fn after_a_store(register: u16, ps: u64, body: &[u16], isr: &[u16]) -> (CortexM<Wired>, u32) {
    let mut code = mov32(0, u32::try_from(ps).expect("a short delay")).to_vec();
    code.push(str(0, 1, register));
    let before = u32::try_from(code.len()).expect("a short program");
    code.extend(body);
    code.push(BKPT);
    let (code, start) = program(0x20, &code);
    let m = halted(&flash(&code).code(ISR_A, isr));
    (m, start + 2 * before)
}

/// The end of the core of [`after_a_store`]: the marks of its handlers, the first frame's return address, its stop, and
/// its cycles.
fn end_after_a_store(
    register: u16,
    ps: u64,
    body: &[u16],
    isr: &[u16],
) -> (u32, u32, Option<sim_model_cortex_m::Stop>, CycleAt) {
    let (m, _) = after_a_store(register, ps, body, isr);
    (order(&m), logged(&m, 0), m.stop(), m.cycles())
}

/// A rise and a pulse that the store sets whole give the core the end that the same line moved by the model's wake-ups
/// gives, awake and asleep, at instants on and off the grid; `halted` cuts each run at every cycle.
#[test]
fn a_line_published_ahead_is_taken_as_one_that_a_wake_up_moves() {
    let (lowers, keeps) = (isr(1, SET_A, LOWERED), isr(1, SET_B, LOWERED));
    let mut asleep = [NOP; 20];
    asleep[0] = WFI;
    for body in [[NOP; 20], asleep] {
        for ps in [
            2 * PS_PER_CYCLE + 1,
            3 * PS_PER_CYCLE - 1,
            3 * PS_PER_CYCLE,
            5 * PS_PER_CYCLE + 7,
        ] {
            for (woken, ahead, isr) in [(RISE, RISE_AHEAD, &lowers), (PULSE, PULSE_AHEAD, &keeps)] {
                let end = end_after_a_store(ahead, ps, &body, isr);
                assert_eq!(end.0, 1, "{ahead:#x} {ps}");
                assert_eq!(
                    end,
                    end_after_a_store(woken, ps, &body, isr),
                    "{ahead:#x} {ps}"
                );
            }
        }
    }
}

/// A line set once as 8 periods of 40 cycles is taken at each of its 8 rises. The first, 3 cycles after the store's
/// instant, comes after one NOP; each handler takes 12 cycles of entry, 14 to its BX, and 10 of return, 36 in all, so
/// that 4 NOPs run before the next rise.
#[test]
fn a_train_of_pulses_published_once_is_taken_at_each_rise() {
    let keeps = isr(1, SET_B, LOWERED);
    let (m, start) = after_a_store(TRAIN_AHEAD, 3 * PS_PER_CYCLE, &[NOP; 40], &keeps);
    assert_eq!((order(&m), held(&m, A)), (0x1111_1111, [false; 2]));
    for n in 0..8 {
        assert_eq!(logged(&m, n), start + 2 * (1 + 4 * n), "rise {n}");
    }
}

/// Two lines set ahead at once, A to rise at cycle 100 and the host's to pulse at cycle 200: at A's rise the other's is
/// still ahead, and each ends one WFI and is taken once, in the order of their instants.
#[test]
fn two_lines_with_edges_ahead_are_each_taken_at_their_own() {
    let (code, start) = program(0x20, &[WFI, WFI, BKPT]);
    let mut m = core(&flash(&code));
    m.drive(|w| {
        w.device.set(LINE_A, ahead(RISE_AHEAD, at(100)));
        w.host.set(0, ahead(PULSE_AHEAD, at(200)));
    });
    m.run_until(at(1_000));
    assert_eq!(m.stop().map(|stop| stop.reason), Some(Stop::Halted));
    assert_eq!((order(&m), logged(&m, 0)), (0x16, start + 2));
}
