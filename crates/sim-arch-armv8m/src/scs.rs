//! The core's own registers, those of the System Control Space, as a load or a store of the core sees them: views of
//! the exception model's words in [`Armv8mState`], which `Translate::read_own` and `Translate::write_own` answer from
//! the state alone. Built are the SCB's ICSR, its NMI bits apart, and SHPR1 to SHPR3; an access to another address of
//! the space, an unprivileged access, and a frame's store are bus faults.
//!
//! ```text
//!  LDR, STR ──► the core's alignment ──► no target ──► privileged? built?
//!                                                      │ no   └──► the lanes of the register's word
//!                                                      │                │ a store after which
//!                                                      │                │ an exception is due
//!                                                      ▼                ▼
//!                                                    a bus fault      the engine asks at the next
//!                                                                     boundary
//! ```
//!
//! A byte or a halfword acts on its lanes of the word, also where the manual makes it UNPREDICTABLE, as the board does
//! (specs/planned/interrupts/spikes/board-programs.md, "The options and the accesses").

use core::ops::Range;

use sim::memory::Transfer;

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
}

impl Register {
    /// The register whose word holds `addr`, where one is built there.
    const fn at(addr: u32) -> Option<Self> {
        Some(match addr & !3 {
            0xE000_ED04 => Self::Icsr,
            0xE000_ED18 => Self::Shpr(0),
            0xE000_ED1C => Self::Shpr(1),
            0xE000_ED20 => Self::Shpr(2),
            _ => return None,
        })
    }

    /// Its word, as a load reads it.
    fn read(self, state: &Armv8mState) -> u32 {
        match self {
            Self::Icsr => icsr(state),
            Self::Shpr(n) => state.shpr[n],
        }
    }

    /// Writes the lanes `lanes` of `word`; `None` where the write is refused, which changes nothing.
    fn write(self, state: &mut Armv8mState, word: u32, lanes: u32) -> Option<()> {
        match self {
            Self::Icsr => state.pending = pended(state.pending, word & lanes)?,
            Self::Shpr(n) => {
                let written = (state.shpr[n] & !lanes) | (word & lanes);
                state.shpr[n] = written & PRIORITIES[n] & state.priority_mask;
            }
        }
        Some(())
    }
}

/// The value of the load at `transfer`, zero-extended: its lanes of the register's word; `None`, a bus fault, for an
/// unprivileged one [DDI0553 rB.z §B8.2 p.267] and where no register is built.
pub(crate) fn read(state: &Armv8mState, transfer: Transfer) -> Option<u32> {
    let register = Register::at(transfer.addr()).filter(|_| privileged(state))?;
    let (lanes, shift) = lanes(transfer);
    Some((register.read(state) & lanes) >> shift)
}

/// The store of `value` at `transfer`: its lanes of the register's word written, and whether an exception is due after
/// it, which the core takes at the boundary after the instruction. `None`, a bus fault that leaves the register as it
/// was [DDI0553 rB.z §B8.2 p.267, RNSWG], for an unprivileged one, where no register is built or it takes no such
/// write, and for the store of an exception's frame, one of the outcomes that [§B8.2 p.267, RRJHJ] allows: only while
/// the core stacks it does the state's `exception` hold a cause or a decision.
pub(crate) fn write(state: &mut Armv8mState, transfer: Transfer, value: u32) -> Option<bool> {
    let stacking = state.exception != u32::from(Exception::None);
    let register = Register::at(transfer.addr()).filter(|_| privileged(state) && !stacking)?;
    let (lanes, shift) = lanes(transfer);
    register.write(state, value << shift, lanes)?;
    Some(pending_exception_details(state).is_some())
}

/// `CurrentModeIsPrivileged()` [DDI0553 rB.z §E2.1.67 p.1949]: in Handler mode, or with CONTROL.nPRIV 0.
const fn privileged(state: &Armv8mState) -> bool {
    state.ipsr != 0 || state.control & NPRIV == 0
}

/// The bits of the word that `transfer` holds, and the lowest of them.
const fn lanes(transfer: Transfer) -> (u32, u32) {
    let shift = 8 * (transfer.addr() & 3);
    let mask = u32::MAX >> (32 - 8 * transfer.width().bytes());
    (mask << shift, shift)
}

/// ICSR as a load reads it [DDI0553 rB.z §D1.2.126 p.1675-1679]: VECTACTIVE, IPSR's number; RETTOBASE, whether one
/// exception alone is active, in Thread mode, where it is UNKNOWN, 0 as on the board; VECTPENDING, the pending
/// exception of the highest priority, whatever the masks and the active handlers; and PENDSVSET and PENDSTSET.
/// PENDNMISET is 0, since nothing pends an NMI; the CLR bits read zero; ISRPENDING is 0, since no interrupt is built;
/// and ISRPREEMPT, UNKNOWN outside Debug state, is 0 as on the board.
fn icsr(state: &Armv8mState) -> u32 {
    let pending = |n: u32, set: u32| if state.pending & 1 << n == 0 { 0 } else { set };
    let base = if state.ipsr != 0 && state.active.is_power_of_two() {
        RETTOBASE
    } else {
        0
    };
    state.ipsr
        | base
        | highest_pending(state).unwrap_or(0) << VECTPENDING
        | pending(PEND_SV, PENDSVSET)
        | pending(SYS_TICK, PENDSTSET)
}

/// The pending bits `pending` after a write of `word` to ICSR: a SET bit pends its exception, a CLR bit clears it, and
/// both together, which leave it UNKNOWN [DDI0553 rB.z §D1.2.126 p.1676-1677], toggle it, as on the board; `None` for a
/// write of 1 to PENDNMISET or PENDNMICLR, which no NMI answers.
fn pended(pending: u32, word: u32) -> Option<u32> {
    if word & (PENDNMISET | PENDNMICLR) != 0 {
        return None;
    }
    let bit = |mask: u32, n: u32| if word & mask == 0 { 0 } else { 1 << n };
    let set = bit(PENDSVSET, PEND_SV) | bit(PENDSTSET, SYS_TICK);
    let clear = bit(PENDSVCLR, PEND_SV) | bit(PENDSTCLR, SYS_TICK);
    Some((pending & !clear) | (set & !(pending & clear)))
}
