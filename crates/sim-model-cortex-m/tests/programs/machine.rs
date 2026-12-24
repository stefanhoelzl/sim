//! The machine that a program runs on: a Cortex-M33 with the board's options on a chip of the programs' three windows
//! (`sim_vectors_format::layout`), from the start state of the format crate, and the outcome it leaves.
//!
//! The memory holds the image as the board ran it. The registers of the start state are written through the core's seam,
//! as the debugger writes them on the board, and then compared with it one by one.

use sim::Translate as _;
use sim::memory::{Bus, Chip, Shape, Target, Transfer, Width};
use sim::signal::Input;
use sim::time::{Clock, Freq, Instant};
use sim_arch_armv8m::{Armv8m, Armv8mState, Stop};
use sim_engine::Translator;
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::{CortexM, CortexMChip, CortexMConfig};
use sim_vectors_format::layout::{CODE, CODE_SIZE, DATA, DATA_SIZE, STACK, STACK_SIZE};
use sim_vectors_format::programs::{BFAR, CFSR, End, ICSR, Outcome, SYSTEM, start};
use sim_vectors_format::{Final, State};

/// The end of a program's time: the oracle's limit for a case, 300 ms.
const LIMIT: Instant = Instant::from_ps(300_000_000_000);

/// The core's clock on the board, which the oracle leaves at its reset value: 4 MHz.
const CLOCK_HZ: u64 = 4_000_000;

/// SHPR1 to SHPR3, SHCSR, and HFSR [DDI0553 rB.z §D1.2.234 p.1844, §D1.2.236 p.1847, §D1.2.233 p.1836, §D1.2.123
/// p.1671].
const SHPR1: u32 = 0xE000_ED18;
const SHPR3: u32 = 0xE000_ED20;
const SHCSR: u32 = 0xE000_ED24;
const HFSR: u32 = 0xE000_ED2C;

/// The windows as a chip's state, with the core's clock: the code window a flash, since the board's fence makes it
/// read-only, the data and the stack window RAMs.
#[derive(Clone, Debug, PartialEq)]
struct Windows {
    code: Flash<CODE_SIZE>,
    data: Ram<DATA_SIZE>,
    stack: Ram<STACK_SIZE>,
    clock: Input<Clock>,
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
    ];
}

impl CortexMChip for Windows {
    const CLOCK: fn(&Self) -> &Input<Clock> = |w| &w.clock;
}

/// The outcome of the program of `image`, run from the start state to its end; an error for an image that the format
/// refuses, and for a program without an end within the oracle's limit.
pub(crate) fn run(image: &[u8]) -> Result<Outcome, String> {
    let mut core = started(image)?;
    core.run_until(LIMIT);
    let state = core.state();
    let end = match core.stop().map(|stop| stop.reason) {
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
        clock: Input::new(Clock::new(clock, Instant::from_ps(0))),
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

/// Writes the core registers of `from`, a state on the main stack, which the reset leaves; the special registers keep
/// their reset values.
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
    }
}

/// The system register at `addr`: a built one as a privileged load reads it, also at an end in unprivileged Thread
/// mode; the active and the pending bits and the fault status by the seam; and one that isn't built, or that no fault
/// of this core writes, MMFAR, its value at the start.
fn system(state: &Armv8mState, addr: u32) -> u32 {
    match addr {
        ICSR | SHPR1..=SHPR3 => {
            let mut privileged = *state;
            privileged.control &= !1;
            let word = Transfer::new(addr, Width::W32).expect("an aligned word");
            Armv8m::read_own(&privileged, word).expect("a built register")
        }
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
