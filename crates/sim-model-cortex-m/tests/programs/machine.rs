//! The machine that a program runs on: a Cortex-M33 with the board's options on a chip of the programs' three windows
//! (`sim_vectors_format::layout`) and of the line's register, from the start state of the format crate, and the outcome
//! it leaves.
//!
//! The memory holds the image as the board ran it. The registers of the start state are written through the core's seam,
//! as the debugger writes them on the board, and then compared with it one by one.

use core::ops::RangeInclusive;

use sim::Translate as _;
use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connection, MemoryView, Producer, Shape, Target,
    Transfer, View, Width,
};
use sim::signal::{Digital, Input, Level, Outputs};
use sim::time::{Clock, CycleCount, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Armv8mState, ExecutionState, Fpu, Stop};
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig, Interrupt, Line, Lines};
use sim_vectors_format::layout::{CODE, CODE_SIZE, DATA, DATA_SIZE, STACK, STACK_SIZE};
use sim_vectors_format::programs::{
    BFAR, CFSR, CPACR, End, FPCCR, ICSR, LINE, Outcome, SYST_CSR, SYSTEM, start,
};
use sim_vectors_format::{Final, FpEnd, State};

/// The end of a program's time: the oracle's limit for a case, 300 ms.
const LIMIT: Instant = Instant::from_ps(300_000_000_000);

/// The core's clock on the board, which the oracle leaves at its reset value: 4 MHz.
const CLOCK_HZ: u64 = 4_000_000;

/// `SYST_RVR` [DDI0553 rB.z §D1.2.243 p.1859].
const SYST_RVR: u32 = 0xE000_E014;

/// SHPR1 to SHPR3, SHCSR, and HFSR [DDI0553 rB.z §D1.2.234 p.1844, §D1.2.236 p.1847, §D1.2.233 p.1836, §D1.2.123
/// p.1671].
const SHPR1: u32 = 0xE000_ED18;
const SHPR3: u32 = 0xE000_ED20;
const SHCSR: u32 = 0xE000_ED24;
const HFSR: u32 = 0xE000_ED2C;

/// FPDSCR, two words behind FPCCR, FPCAR between them [DDI0553 rB.z §D1.2.102].
const FPDSCR: u32 = 0xE000_EF3C;

/// The words of the NVIC in an outcome, for the board's 126 interrupts: the enable, the pending, and the active bits,
/// and the priorities [§D1.2.186 p.1770, §D1.2.187 p.1771, §D1.2.182 p.1766, §D1.2.185 p.1769].
const ISER: RangeInclusive<u32> = 0xE000_E100..=0xE000_E10C;
const ISPR: RangeInclusive<u32> = 0xE000_E200..=0xE000_E20C;
const IABR: RangeInclusive<u32> = 0xE000_E300..=0xE000_E30C;
const IPR: RangeInclusive<u32> = 0xE000_E400..=0xE000_E47C;

/// TIM6's window [RM0456 r7 §2.3.2, the memory map], whose `DIER` is the line's register.
const TIM6: u32 = 0x4000_1000;

/// The stand-in for TIM6, whose update flag the oracle sets before every program: `DIER` reads as written, and its bit
/// 0, `UIE`, is the line of interrupt 49 ([`LINE`]). Every other access of its window is a bus fault.
#[derive(Clone, Debug, PartialEq)]
struct Tim6 {
    dier: u32,
    line: Outputs<Digital, 1>,
}

impl MemoryView for Tim6 {
    const SIZE: u32 = 0x400;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x400,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        dier(access)?;
        Ok(self.dier)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        dier(access)?;
        self.dier = value;
        self.line.set(0, Level::from(value & 1 == 1).into());
        Ok(())
    }
}

/// Whether `access` is a word's at `DIER`.
fn dier(access: Access) -> Result<(), BusFault> {
    if (access.offset(), access.width()) == (LINE - TIM6, Width::W32) {
        Ok(())
    } else {
        Err(BusFault::new())
    }
}

/// TIM6's output, its line.
struct FromTim6;

impl Producer<Windows> for FromTim6 {
    type Outputs = Outputs<Digital, 1>;
    const BASE: Option<u32> = Some(TIM6);
    const OUTPUTS: fn(&mut Windows) -> &mut Self::Outputs = |w| &mut w.tim6.line;
}

/// The line of interrupt 49, TIM6's.
struct Tim6Line;

impl Interrupt<Windows> for Tim6Line {
    const NUMBER: u16 = 49;
    type From = FromTim6;
    const LINE: usize = 0;
}

/// The windows as a chip's state, with TIM6 and the core's clock and lines: the code window a flash, since the board's
/// fence makes it read-only, the data and the stack window RAMs.
#[derive(Clone, Debug, PartialEq)]
struct Windows {
    code: Flash<CODE_SIZE>,
    data: Ram<DATA_SIZE>,
    stack: Ram<STACK_SIZE>,
    tim6: Tim6,
    clock: Input<Digital>,
    lines: Lines,
}

impl Chip for Windows {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Flash<CODE_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.code, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.code, view, access, value),
        },
        Target {
            base: DATA,
            shape: Shape::of::<Ram<DATA_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.data, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.data, view, access, value),
        },
        Target {
            base: STACK,
            shape: Shape::of::<Ram<STACK_SIZE>>(),
            read: |w, view, access| sim::memory::read(&mut w.stack, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.stack, view, access, value),
        },
        Target {
            base: TIM6,
            shape: Shape::of::<Tim6>(),
            read: |w, view, access| sim::memory::read(&mut w.tim6, view, access),
            write: |w, view, access, value| sim::memory::write(&mut w.tim6, view, access, value),
        },
    ];
    const CONNECTIONS: &'static [Connection<Self>] = &[Connection::of::<Line<Tim6Line>>()];
}

impl CortexMChip for Windows {
    const CLOCK: fn(&Self) -> &Input<Digital> = |w| &w.clock;
    const FPU: Fpu = Fpu::FPV5_SINGLE;
    // The board's count (specs/architecture/board-programs.md, "The replay").
    const INTERRUPTS: u16 = 126;
    const LINES: Option<fn(&mut Self) -> &mut Lines> = Some(|w| &mut w.lines);
}

/// The outcome of the program of `image`, run from the start state to its end; an error for an image that the format
/// refuses, and for a program without an end within the oracle's limit: a core that sleeps there ended asleep, as the
/// oracle has it.
pub(crate) fn run(image: &[u8]) -> Result<Outcome, String> {
    let mut core = started(image)?;
    core.run_until(LIMIT);
    let state = core.state();
    let end = match core.stop().map(|stop| stop.reason) {
        None if state.execution_state == ExecutionState::Sleeping.into() => End::Sleep,
        None => return Err("no end within 300 ms".to_owned()),
        Some(Stop::Lockup) => End::Lockup,
        // The BKPT's low byte, its number [DDI0553 rB.z §C2.4.25 p.579].
        Some(Stop::Halted) => End::Bkpt(bytes(&core, CODE)[(state.pc - CODE) as usize]),
    };
    let system = |addr| system(state, addr);
    let left = registers(state);
    Ok(Outcome::new(end, &left, bytes(&core, DATA), &system))
}

/// The core at the entry of the program of `image`, in the start state.
fn started(image: &[u8]) -> Result<CortexM<Windows>, String> {
    let from = start(image)?;
    let clock = Freq::from_hz(CLOCK_HZ).expect("4 MHz is a frequency");
    let mut bus = Bus::new(Windows {
        code: Flash,
        data: Ram,
        stack: Ram,
        tim6: Tim6 {
            dier: 0,
            line: Outputs::new([Digital::LOW]),
        },
        lines: Lines::new(),
        clock: Input::new(Digital::clock(Clock::new(clock, Instant::from_ps(0)))),
    });
    let window = bus.view_mut(CODE).expect("the code window has a view");
    window[..image.len()].copy_from_slice(image);
    let config = CortexMConfig {
        vtor: CODE,
        halting_debug: true,
    };
    let translator = Translator::new().expect("the translator builds");
    let mut core = CortexM::new(config, bus, translator);
    set(core.state_mut(), &from);
    assert_eq!(
        registers(core.state()),
        registers_of(&from),
        "the start state"
    );
    Ok(core)
}

/// Writes the core registers of `from`, a state on the main stack, which the reset leaves; the special registers and
/// those of the FPU keep their reset values.
fn set(state: &mut Armv8mState, from: &State) {
    state.r.copy_from_slice(&from.regs[..13]);
    (state.sp, state.other_sp) = (from.msp, from.psp);
    (state.lr, state.pc) = (from.regs[14], from.regs[15]);
}

/// The registers of the state `from`, which has written nothing.
fn registers_of(from: &State) -> Final {
    Final {
        regs: from.regs,
        xpsr: from.xpsr,
        msp: from.msp,
        psp: from.psp,
        primask: from.primask,
        faultmask: from.faultmask,
        basepri: from.basepri,
        control: from.control,
        msplim: from.msplim,
        psplim: from.psplim,
        writes: Vec::new(),
        fp: from.fp.map(FpEnd::from),
    }
}

/// The registers of the core's state, by the seam: the xPSR of its fields, and the stack pointers by the active one,
/// the process stack's with CONTROL.SPSEL 1, which Handler mode never has [DDI0553 rB.z §B3.8 p.78].
fn registers(state: &Armv8mState) -> Final {
    let mut regs = [0; 16];
    regs[..13].copy_from_slice(&state.r);
    regs[13..].copy_from_slice(&[state.sp, state.lr, state.pc]);
    let flags = state.n << 31 | state.z << 30 | state.c << 29 | state.v << 28 | state.q << 27;
    let it = (state.itstate & 0b11) << 25 | (state.itstate >> 2) << 10;
    let (msp, psp) = if state.control & 0b10 == 0 {
        (state.sp, state.other_sp)
    } else {
        (state.other_sp, state.sp)
    };
    Final {
        regs,
        xpsr: flags | it | state.t << 24 | state.ge << 16 | state.ipsr,
        msp,
        psp,
        primask: state.primask,
        faultmask: state.faultmask,
        basepri: state.basepri,
        control: state.control,
        msplim: state.limits.msplim(),
        psplim: state.limits.psplim(),
        writes: Vec::new(),
        fp: Some(FpEnd {
            s: state.fp.s(),
            fpscr: state.fp.fpscr(),
            // CONTROL has it.
            fpca: 0,
        }),
    }
}

/// The system register at `addr`: a built one as a privileged load reads it, also at an end in unprivileged Thread
/// mode; the active and the pending bits and the fault status by the seam; and one that isn't built, or that no fault
/// of this core writes, MMFAR, its value at the start.
fn system(state: &Armv8mState, addr: u32) -> u32 {
    match addr {
        SYST_CSR | SYST_RVR | ICSR | SHPR1..=SHPR3 | CPACR | FPCCR..=FPDSCR => built(state, addr),
        _ if [ISER, ISPR, IPR].iter().any(|r| r.contains(&addr)) => built(state, addr),
        _ if IABR.contains(&addr) => state.interrupts.active((addr - IABR.start()) / 4),
        SHCSR => shcsr(state),
        CFSR => state.cfsr,
        HFSR => state.hfsr,
        BFAR => state.bfar,
        _ => {
            let mut banks = SYSTEM.iter();
            let bank = banks.find(|b| b.registers().any(|(_, at)| at == addr));
            bank.expect("a register of an outcome").start
        }
    }
}

/// The built register at `addr`, as a privileged load reads it, of a copy, since a load of `SYST_CSR` clears COUNTFLAG.
fn built(state: &Armv8mState, addr: u32) -> u32 {
    let mut privileged = *state;
    privileged.control &= !1;
    let word = Transfer::new(addr, Width::W32).expect("an aligned word");
    Armv8m::read_own(&mut privileged, word, CycleCount::ZERO).expect("a built register")
}

/// SHCSR of the state: its enables, and each exception's active and pending bit [DDI0553 rB.z §D1.2.233 p.1836-1842],
/// by the exception's number [§B3.9 p.80].
fn shcsr(state: &Armv8mState) -> u32 {
    const ACTIVE: [(u32, u32); 8] = [
        (4, 0),
        (5, 1),
        (3, 2),
        (6, 3),
        (11, 7),
        (12, 8),
        (14, 10),
        (15, 11),
    ];
    const PENDING: [(u32, u32); 5] = [(6, 12), (4, 13), (5, 14), (11, 15), (3, 21)];
    let bits = |word: u32, bits: &[(u32, u32)]| {
        let bit = |&(n, bit): &(u32, u32)| (word >> n & 1) << bit;
        bits.iter().map(bit).fold(0, |x, bit| x | bit)
    };
    state.shcsr | bits(state.active, &ACTIVE) | bits(state.pending, &PENDING)
}

/// The bytes of the window at `addr`.
fn bytes(core: &CortexM<Windows>, addr: u32) -> &[u8] {
    core.bus().view(addr).expect("a window has a view")
}
