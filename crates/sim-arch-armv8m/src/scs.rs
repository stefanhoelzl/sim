//! The core's own registers, those of the System Control Space, as a load or a store of the core sees them: views of
//! the exception model's words in [`Armv8mState`], which `Translate::read_own` and `Translate::write_own` answer from
//! the state alone. Built are the SCB's ICSR, its NMI bits apart, and SHPR1 to SHPR3; `SysTick`'s `SYST_CSR`,
//! `SYST_RVR`, and `SYST_CVR` (the crate's `systick` module); and the NVIC's `NVIC_ISERn`, `NVIC_ICERn`, `NVIC_ISPRn`,
//! `NVIC_ICPRn`, and `NVIC_IPRn`, the words that hold an interrupt of the core; and at the addresses of none of them,
//! the registers of the FPU (the crate's `fpu` module). An access to another address of the space, an unprivileged
//! access, a store of a frame or of the FP context's lazy save, and a vector's load are bus faults. A frame's load
//! never arrives: the return block refuses it (`translate::exception`).
//!
//! ```text
//!  LDR, STR ──► the core's alignment ──► no target ──► privileged? built?
//!                                                      │ no   └──► the lanes of the register's word
//!                                                      │                │ a store after which an
//!                                                      │                │ exception is due, which
//!                                                      │                │ moves the wrap, or which
//!                                                      │                │ writes an FPU's register
//!                                                      ▼                ▼
//!                                                    a bus fault      the engine asks at the next
//!                                                                     boundary
//! ```
//!
//! A byte or a halfword acts on its lanes of the word, also where the manual makes it UNPREDICTABLE, as the board does
//! (specs/planned/interrupts/spikes/board-programs.md at f1260dc14, "The options and the accesses").

use core::ops::Range;

use sim::memory::Transfer;
use sim::time::CycleCount;

use crate::Armv8mState;
use crate::exceptions::{highest_pending, pending_exception_details};
use crate::state::{Exception, PEND_SV, SYS_TICK};

/// The addresses of the System Control Space [DDI0553 rB.z §B8.2 p.266].
pub(crate) const SCS: Range<u32> = 0xE000_E000..0xE000_F000;

/// ICSR's bits [DDI0553 rB.z §D1.2.126 p.1675-1679].
const PENDNMISET: u32 = 1 << 31;
const PENDNMICLR: u32 = 1 << 30;
const PENDSVSET: u32 = 1 << 28;
const PENDSVCLR: u32 = 1 << 27;
const PENDSTSET: u32 = 1 << 26;
const PENDSTCLR: u32 = 1 << 25;
const ISRPENDING: u32 = 1 << 22;
const RETTOBASE: u32 = 1 << 11;
/// The lowest bit of ICSR.VECTPENDING, bits 20:12.
const VECTPENDING: u32 = 12;

/// The priority fields of SHPR1 to SHPR3 that exist without the Security Extension: not `PRI_7`, `SecureFault`'s
/// [DDI0553 rB.z §D1.2.234 p.1844, §D1.2.235 p.1846, §D1.2.236 p.1847-1848].
const PRIORITIES: [u32; 3] = [0x00FF_FFFF, 0xFF00_0000, 0xFFFF_00FF];

/// CONTROL.nPRIV [DDI0553 rB.z §D1.2.29 p.1517].
const NPRIV: u32 = 1;

/// A built register.
#[derive(Clone, Copy, Debug)]
enum Register {
    /// ICSR.
    Icsr,
    /// SHPR1 to SHPR3, by the index of its word in the state.
    Shpr(usize),
    /// `SYST_CSR` [DDI0553 rB.z §D1.2.241 p.1854].
    SystCsr,
    /// `SYST_RVR` [§D1.2.243 p.1859].
    SystRvr,
    /// `SYST_CVR` [§D1.2.242 p.1858].
    SystCvr,
    /// `NVIC_ISERn`, by `n` [DDI0553 rB.z §D1.2.186 p.1770].
    Iser(u32),
    /// `NVIC_ICERn` [§D1.2.183 p.1767].
    Icer(u32),
    /// `NVIC_ISPRn` [§D1.2.187 p.1771].
    Ispr(u32),
    /// `NVIC_ICPRn` [§D1.2.184 p.1768].
    Icpr(u32),
    /// `NVIC_IPRn` [§D1.2.185 p.1769].
    Ipr(u32),
    /// The FPU's at the address, if it has one there.
    Fpu(u32),
}

impl Register {
    /// The register whose word holds `addr`, where one is built there: of the NVIC's, one that holds an interrupt of a
    /// core with `count` of them; where the core has none, the FPU's, which may have none either.
    fn at(addr: u32, count: u32) -> Option<Self> {
        let nvic = |register: fn(u32) -> Self, base: u32, each: u32| {
            let n = (addr - base) / 4;
            (n * each < count).then(|| register(n))
        };
        match addr & !3 {
            0xE000_ED04 => Some(Self::Icsr),
            0xE000_ED18 => Some(Self::Shpr(0)),
            0xE000_ED1C => Some(Self::Shpr(1)),
            0xE000_ED20 => Some(Self::Shpr(2)),
            0xE000_E010 => Some(Self::SystCsr),
            0xE000_E014 => Some(Self::SystRvr),
            0xE000_E018 => Some(Self::SystCvr),
            0xE000_E100..0xE000_E140 => nvic(Self::Iser, 0xE000_E100, 32),
            0xE000_E180..0xE000_E1C0 => nvic(Self::Icer, 0xE000_E180, 32),
            0xE000_E200..0xE000_E240 => nvic(Self::Ispr, 0xE000_E200, 32),
            0xE000_E280..0xE000_E2C0 => nvic(Self::Icpr, 0xE000_E280, 32),
            0xE000_E400..0xE000_E5F0 => nvic(Self::Ipr, 0xE000_E400, 4),
            other => Some(Self::Fpu(other)),
        }
    }

    /// Its word, as a load that starts at the run's cycle `at` reads it, `None` where the FPU has no register; a load
    /// of `SYST_CSR`, of any lane, clears COUNTFLAG, as on the board.
    fn read(self, state: &mut Armv8mState, at: CycleCount) -> Option<u32> {
        Some(match self {
            Self::Fpu(addr) => return state.fp.fpu().unit().read(state, addr),
            Self::SystCsr => state.systick.read_control(),
            Self::SystRvr => state.systick.reload(),
            Self::SystCvr => state.systick.count_at(at.get()),
            Self::Icsr => icsr(state),
            Self::Shpr(n) => state.shpr[n],
            Self::Iser(n) | Self::Icer(n) => state.interrupts.enabled(n),
            Self::Ispr(n) | Self::Icpr(n) => state.interrupts.pending(n),
            Self::Ipr(n) => state.interrupts.priorities(n),
        })
    }

    /// Writes the lanes `lanes` of `word` at the run's cycle `at`; whether the block ends after the instruction: it
    /// moved `SysTick`'s wrap, or it wrote an FPU's register, which the FP check of the next instruction reads; `None`
    /// where the write is refused, which changes nothing.
    fn write(
        self,
        state: &mut Armv8mState,
        (word, lanes): (u32, u32),
        at: CycleCount,
    ) -> Option<bool> {
        match self {
            Self::SystCsr => return Some(state.systick.write_control((word, lanes), at.get())),
            Self::SystRvr => return Some(state.systick.write_reload((word, lanes), at.get())),
            Self::SystCvr => return Some(state.systick.clear(at.get())),
            Self::Fpu(addr) => {
                let written = state.fp.fpu().unit().write(state, addr, word, lanes);
                return written.map(|()| true);
            }
            Self::Icsr => state.pending = pended(state.pending, word & lanes)?,
            Self::Shpr(n) => {
                let written = (state.shpr[n] & !lanes) | (word & lanes);
                state.shpr[n] = written & PRIORITIES[n] & state.priority_mask;
            }
            Self::Iser(n) => state.enable_interrupts(n, word & lanes),
            Self::Icer(n) => state.disable_interrupts(n, word & lanes),
            Self::Ispr(n) => state.pend_interrupts(n, word & lanes),
            Self::Icpr(n) => state.clear_pending_interrupts(n, word & lanes),
            Self::Ipr(n) => state.set_priorities(n, word, lanes),
        }
        Some(false)
    }
}

/// The value of the load at `transfer` whose instruction starts at the run's cycle `at`, zero-extended: its lanes of
/// the register's word; `None`, a bus fault, for an unprivileged one [DDI0553 rB.z §B8.2 p.267], where no register is
/// built, and for the load of an exception's vector, one of the outcomes that [§B8.2 p.267, RRJHJ] allows.
pub(crate) fn read(state: &mut Armv8mState, transfer: Transfer, at: CycleCount) -> Option<u32> {
    let register = reached(state, transfer)?;
    let (lanes, shift) = lanes(transfer);
    register.read(state, at).map(|word| (word & lanes) >> shift)
}

/// The store of `value` at `transfer`, whose instruction starts at the run's cycle `at`: its lanes of the register's
/// word written, and whether the engine asks at the boundary after the instruction: where an exception is due after it,
/// which the core takes there, where it moved `SysTick`'s wrap, which bounds the run, or where it wrote an FPU's
/// register, since the block's next FP instruction may have no check. `None`, a bus fault that leaves the register as
/// it was [DDI0553 rB.z §B8.2 p.267, RNSWG], for an unprivileged one, where no register is built or it takes no such
/// write, and for the store of an exception's frame or of the lazy save, one of the outcomes that [§B8.2 p.267, RRJHJ]
/// allows.
pub(crate) fn write(
    state: &mut Armv8mState,
    transfer: Transfer,
    value: u32,
    at: CycleCount,
) -> Option<bool> {
    let register = reached(state, transfer)?;
    let (lanes, shift) = lanes(transfer);
    let ends = register.write(state, (value << shift, lanes), at)?;
    Some(ends || pending_exception_details(state).is_some())
}

/// The register that `transfer` of an instruction reaches in its mode. Only in the exception block, at a store of a
/// frame or the load of a vector, and in the save block, at a store of the FP context, isn't the state's `exception` 0.
#[inline]
fn reached(state: &Armv8mState, transfer: Transfer) -> Option<Register> {
    let entering = state.exception != u32::from(Exception::None);
    Register::at(transfer.addr(), state.interrupts.count())
        .filter(|_| privileged(state) && !entering)
}

/// `CurrentModeIsPrivileged()` [DDI0553 rB.z §E2.1.67 p.1949]: in Handler mode, or with CONTROL.nPRIV 0.
pub(crate) const fn privileged(state: &Armv8mState) -> bool {
    state.ipsr != 0 || state.control & NPRIV == 0
}

/// The bits of the word that `transfer` holds, and the lowest of them.
const fn lanes(transfer: Transfer) -> (u32, u32) {
    let shift = 8 * (transfer.addr() & 3);
    let mask = u32::MAX >> (32 - 8 * transfer.width().bytes());
    (mask << shift, shift)
}

/// ICSR as a load reads it [DDI0553 rB.z §D1.2.126 p.1675-1679]: VECTACTIVE, IPSR's number; RETTOBASE, whether one
/// exception alone is active, in Thread mode, where it is UNKNOWN, 0 as on the board; VECTPENDING, the pending and
/// enabled exception of the highest priority, whatever the masks and the active handlers; ISRPENDING, whether an
/// interrupt pends, enabled or not; and PENDSVSET and PENDSTSET. PENDNMISET is 0, since nothing pends an NMI; the CLR
/// bits read zero; and ISRPREEMPT, UNKNOWN outside Debug state, is 0 as on the board.
fn icsr(state: &Armv8mState) -> u32 {
    let bit = |set: bool, bit: u32| if set { bit } else { 0 };
    let mut active = 0;
    state.each_active(|_| active += 1);
    state.ipsr
        | bit(state.ipsr != 0 && active == 1, RETTOBASE)
        | bit(state.interrupts.any_pending(), ISRPENDING)
        | highest_pending(state).map_or(0, |(_, n)| n) << VECTPENDING
        | bit(state.pending & 1 << PEND_SV != 0, PENDSVSET)
        | bit(state.pending & 1 << SYS_TICK != 0, PENDSTSET)
}

/// The state's word `pending` after a write of `word` to ICSR, its interrupts as they were: a SET bit pends its
/// exception, a CLR bit clears it, and both together, which leave it UNKNOWN [DDI0553 rB.z §D1.2.126 p.1676-1677],
/// toggle it, as on the board; `None` for a write of 1 to PENDNMISET or PENDNMICLR, which no NMI answers.
fn pended(pending: u32, word: u32) -> Option<u32> {
    if word & (PENDNMISET | PENDNMICLR) != 0 {
        return None;
    }
    let bit = |mask: u32, n: u32| if word & mask == 0 { 0 } else { 1 << n };
    let set = bit(PENDSVSET, PEND_SV) | bit(PENDSTSET, SYS_TICK);
    let clear = bit(PENDSVCLR, PEND_SV) | bit(PENDSTCLR, SYS_TICK);
    Some((pending & !clear) | (set & !(pending & clear)))
}
