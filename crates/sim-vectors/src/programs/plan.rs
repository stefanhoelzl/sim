//! The programs by hand, each with the blocks that it needs, its claim, and the manual's statements that it shows.
//!
//! A claim comes from the manual at the citations of its statements, never from a run on the board.

use super::case::WRITTEN;
use super::claim::{
    Claim,
    Word::{self, InHandler, InThread, Is},
};
use crate::format::programs::{
    End,
    Need::{self, Line, Nvic, Scb, Sleep, Systick},
};

/// A program of `inputs/<group>/<name>.s`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Program {
    /// Its group.
    pub(crate) group: &'static str,
    /// Its name in the group.
    pub(crate) name: &'static str,
    /// The blocks it needs.
    pub(crate) needs: &'static [Need],
    /// Whether it moves a stack out of the stack window, which `inputs` refuses of any other.
    pub(crate) leaves_stack: bool,
    /// Its claim; none where the manual leaves the outcome open.
    pub(crate) claim: Option<Claim<'static>>,
    /// The labels of the manual's statements that it shows [DDI0553 rB.z].
    pub(crate) shows: &'static [&'static str],
}

/// The claim of a program that ends at BKPT 0 with `log`.
const fn claim(log: &'static [Word]) -> Claim<'static> {
    Claim {
        end: End::Bkpt(0),
        log,
    }
}

/// The claim of a program that ends asleep with `log`.
const fn asleep(log: &'static [Word]) -> Claim<'static> {
    Claim {
        end: End::Sleep,
        log,
    }
}

/// `ICSR`'s fields [DDI0553 rB.z §D1.2.126 p.1676-1679].
const PENDSVSET: u32 = 1 << 28;
const PENDSTSET: u32 = 1 << 26;
const ISRPENDING: u32 = 1 << 22;
const RETTOBASE: u32 = 1 << 11;
/// VECTPENDING of the exception `n`; VECTACTIVE is the number alone.
const fn pending(n: u32) -> u32 {
    n << 12
}

/// The exception numbers.
const PENDSV: u32 = 14;
const SYSTICK: u32 = 15;
const IRQ11: u32 = 16 + 11;
const IRQ12: u32 = 16 + 12;
const IRQ13: u32 = 16 + 13;
const IRQ49: u32 = 16 + 49;
const IRQ125: u32 = 16 + 125;
/// The bits of the interrupts 11 and 49 in their registers of the NVIC.
const BIT11: u32 = 1 << 11;
const BIT49: u32 = 1 << 17;

/// `EXC_RETURN` of a basic frame: from Thread mode on the main or on the process stack, and from Handler mode
/// [DDI0553 rB.z §D1.2.96 p.1628-1629].
const FROM_MAIN: Word = Is(0xFFFF_FFB8);
const FROM_PROCESS: Word = Is(0xFFFF_FFBC);
const FROM_HANDLER: Word = Is(0xFFFF_FFB0);

/// The main stack pointer in a handler of Thread mode on the main stack: a frame of 8 words under the stack's top.
const ONE_FRAME: Word = Is(0x2001_D000 - 0x20);

/// `SYST_CSR`: ENABLE, TICKINT, CLKSOURCE, and COUNTFLAG [DDI0553 rB.z §D1.2.241 p.1854-1855].
const ENABLE: u32 = 1;
const TICKINT: u32 = 1 << 1;
const CLKSOURCE: u32 = 1 << 2;
const COUNTFLAG: u32 = 1 << 16;

/// The designed programs, group by group.
pub(crate) const PROGRAMS: [Program; 29] = [
    Program {
        group: "pend",
        name: "clear",
        needs: &[Scb],
        leaves_stack: false,
        claim: Some(claim(&[
            InThread(PENDSVSET | PENDSTSET | pending(PENDSV)),
            InThread(PENDSTSET | pending(SYSTICK)),
            InThread(0),
            Is(1),
        ])),
        shows: &["ITRJJ", "IBNJG", "RKFRF"],
    },
    Program {
        group: "pend",
        name: "pendsv",
        needs: &[Scb],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x14),
            InHandler(RETTOBASE | PENDSV),
            FROM_MAIN,
            // The frame: R0 to R3, R12, LR, and the xPSR, T alone.
            Is(0x1020_3040),
            Is(0x1121_3141),
            Is(PENDSVSET),
            Is(1),
            Is(0x1222_3242),
            Is(0x1323_3343),
            Is(1 << 24),
            Is(2),
        ])),
        shows: &["RKLWH", "IGHGW", "RWYWW"],
    },
    Program {
        group: "pend",
        name: "pendsv-process",
        needs: &[Scb],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x14),
            InHandler(RETTOBASE | PENDSV),
            FROM_PROCESS,
            Is(0x1020_3040),
            Is(0x1121_3141),
            Is(PENDSVSET),
            Is(1),
            Is(0x1222_3242),
            Is(0x1323_3343),
            // T, and SPREALIGN [DDI0553 rB.z §D1.2.221 p.1818].
            Is(1 << 24 | 1 << 9),
            Is(2),
        ])),
        shows: &["RKLWH", "RWYWW"],
    },
    Program {
        group: "pend",
        name: "systick",
        needs: &[Scb],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x15),
            InHandler(RETTOBASE | SYSTICK),
            FROM_MAIN,
            Is(2),
        ])),
        shows: &["RKLWH"],
    },
    Program {
        group: "preempt",
        name: "equal",
        needs: &[Scb, Nvic],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x1C),
            Is(0x1C1),
            InHandler(ISRPENDING | pending(IRQ11) | RETTOBASE | IRQ12),
            Is(0x1B),
            InHandler(ISRPENDING | pending(IRQ13) | RETTOBASE | IRQ11),
            Is(0x1D),
            InHandler(RETTOBASE | IRQ13),
            Is(2),
        ])),
        shows: &["RRKCQ", "RCQRV"],
    },
    Program {
        group: "preempt",
        name: "higher",
        needs: &[Scb, Nvic],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x1C),
            InHandler(RETTOBASE | IRQ12),
            FROM_MAIN,
            ONE_FRAME,
            Is(0x1C1),
            Is(0x1B),
            InHandler(PENDSVSET | pending(PENDSV) | IRQ11),
            FROM_HANDLER,
            Is(0x1C2),
            InHandler(PENDSVSET | pending(PENDSV) | RETTOBASE | IRQ12),
            Is(0x14),
            InHandler(RETTOBASE | PENDSV),
            FROM_MAIN,
            ONE_FRAME,
            Is(2),
        ])),
        shows: &["RRKCQ", "RFKXX", "RVLDB", "INCDS"],
    },
    Program {
        group: "order",
        name: "priority-number",
        needs: &[Scb, Nvic],
        leaves_stack: false,
        claim: Some(claim(&[
            InThread(PENDSVSET | PENDSTSET | ISRPENDING | pending(IRQ11)),
            Is(1),
            Is(0x1B),
            InHandler(PENDSVSET | PENDSTSET | ISRPENDING | pending(IRQ125) | RETTOBASE | IRQ11),
            ONE_FRAME,
            Is(0x8D),
            InHandler(PENDSVSET | PENDSTSET | pending(PENDSV) | RETTOBASE | IRQ125),
            ONE_FRAME,
            Is(0x14),
            InHandler(PENDSTSET | pending(SYSTICK) | RETTOBASE | PENDSV),
            ONE_FRAME,
            Is(0x15),
            InHandler(RETTOBASE | SYSTICK),
            ONE_FRAME,
            Is(2),
        ])),
        shows: &["RCQRV", "RFKXX"],
    },
    Program {
        group: "enable",
        name: "clear",
        needs: &[Nvic],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(BIT11),
            Is(0),
            Is(1),
            Is(BIT11),
            Is(0),
            Is(2),
            Is(BIT11),
        ])),
        shows: &["RCCVJ", "RXNQW", "IBLWR"],
    },
    Program {
        group: "enable",
        name: "waits",
        needs: &[Scb, Nvic],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(2),
            Is(BIT11),
            InThread(ISRPENDING),
            Is(0x1B),
            Is(0),
            InHandler(RETTOBASE | IRQ11),
            Is(3),
            Is(0),
            Is(BIT11),
        ])),
        shows: &["RCCVJ", "RXNQW", "IBLWR"],
    },
    Program {
        group: "line",
        name: "active",
        needs: &[Nvic, Line],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x31),
            Is(1),
            Is(0x311),
            Is(BIT49),
            Is(0x312),
            Is(0),
            Is(0x31),
            Is(2),
            Is(2),
            Is(0),
        ])),
        shows: &["RGYCN", "IWTFS", "ICTFJ"],
    },
    Program {
        group: "line",
        name: "disabled",
        needs: &[Nvic, Line],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(0x10),
            Is(0),
            Is(0x11),
            Is(BIT49),
            Is(0x12),
            Is(BIT49),
            Is(0x13),
            Is(BIT49),
            Is(0x14),
            Is(0),
            Is(0x15),
            Is(BIT49),
        ])),
        shows: &["RGYCN", "IBLWR"],
    },
    Program {
        group: "line",
        name: "held",
        needs: &[Nvic, Line],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x31),
            Is(1),
            Is(0),
            Is(0x31),
            Is(2),
            Is(0),
            Is(2),
            Is(0),
        ])),
        shows: &["RGYCN", "IWTFS"],
    },
    Program {
        group: "line",
        name: "level",
        needs: &[Scb, Nvic, Line],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x31),
            Is(0),
            InHandler(RETTOBASE | IRQ49),
            Is(0x311),
            Is(0),
            Is(2),
            Is(0),
        ])),
        shows: &["RGYCN", "IWTFS"],
    },
    Program {
        group: "line",
        name: "pulse",
        needs: &[Nvic, Line],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x31),
            Is(1),
            Is(0),
            Is(0x311),
            Is(BIT49),
            Is(0x31),
            Is(2),
            Is(0),
            Is(2),
            Is(0),
        ])),
        shows: &["RGYCN", "IWTFS", "ICTFJ"],
    },
    Program {
        group: "wfi",
        name: "asleep",
        needs: &[Sleep],
        leaves_stack: false,
        claim: Some(asleep(&[Is(1)])),
        shows: &["RHRMJ"],
    },
    Program {
        group: "wfi",
        name: "masked",
        needs: &[Scb, Sleep],
        leaves_stack: false,
        claim: Some(claim(&[Is(1), Is(2), Is(0x14), Is(3)])),
        shows: &["RHRMJ"],
    },
    Program {
        group: "wfi",
        name: "systick",
        needs: &[Scb, Systick, Sleep],
        leaves_stack: false,
        claim: Some(claim(&[Is(1), Is(0x15), Is(2)])),
        shows: &["RHRMJ", "IVDJQ"],
    },
    Program {
        group: "wfe",
        name: "event",
        needs: &[Sleep],
        leaves_stack: false,
        claim: Some(claim(&[Is(1), Is(2)])),
        shows: &["RHDXV"],
    },
    Program {
        group: "wfe",
        name: "masked",
        needs: &[Scb, Sleep],
        leaves_stack: false,
        claim: Some(asleep(&[Is(1)])),
        shows: &["RHDXV", "RNNDK"],
    },
    Program {
        group: "wfe",
        name: "systick",
        needs: &[Scb, Systick, Sleep],
        leaves_stack: false,
        claim: Some(claim(&[Is(1), Is(0x15), Is(2)])),
        shows: &["RNNDK"],
    },
    Program {
        group: "event",
        name: "entry-return",
        needs: &[Scb, Sleep],
        leaves_stack: false,
        claim: Some(claim(&[Is(1), Is(0x14), Is(0x141), Is(2)])),
        shows: &["RBPBR", "RHDXV"],
    },
    Program {
        group: "wraps",
        name: "countflag",
        needs: &[Scb, Systick],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(10),
            Is(COUNTFLAG | CLKSOURCE | ENABLE),
            Is(CLKSOURCE | ENABLE),
            InThread(0),
        ])),
        shows: &["IVHDT"],
    },
    Program {
        group: "wraps",
        name: "cvr-clears",
        needs: &[Scb, Systick],
        leaves_stack: false,
        claim: Some(claim(&[Is(CLKSOURCE), Is(0)])),
        shows: &["IVHDT"],
    },
    Program {
        group: "wraps",
        name: "exceptions",
        needs: &[Scb, Systick],
        leaves_stack: false,
        claim: Some(claim(&[Is(10), Is(COUNTFLAG | CLKSOURCE), Is(CLKSOURCE)])),
        shows: &["IVHDT", "IVDJQ"],
    },
    Program {
        group: "reload0",
        name: "from-zero",
        needs: &[Scb, Systick],
        leaves_stack: false,
        claim: Some(claim(&[Is(0), Is(CLKSOURCE | TICKINT | ENABLE), Is(0)])),
        shows: &["RTLGK"],
    },
    Program {
        group: "reload0",
        name: "running",
        needs: &[Scb, Systick],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(0x15),
            Is(1),
            Is(COUNTFLAG | CLKSOURCE | TICKINT | ENABLE),
            Is(0),
            Is(CLKSOURCE | TICKINT | ENABLE),
            Is(0),
            Is(1),
        ])),
        shows: &["RTLGK", "IVHDT", "IVDJQ"],
    },
    Program {
        group: "cvr-write",
        name: "running",
        needs: &[Scb, Systick],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            InThread(0),
            Is(CLKSOURCE | TICKINT | ENABLE),
            Is(2),
        ])),
        shows: &["RTTFT"],
    },
    Program {
        group: "faultmask",
        name: "return",
        needs: &[Scb],
        leaves_stack: false,
        claim: Some(claim(&[
            Is(1),
            Is(0x14),
            Is(1),
            Is(0x141),
            Is(0x15),
            Is(0),
            Is(2),
            Is(0),
        ])),
        shows: &["RSKBJ"],
    },
    Program {
        group: "frame",
        name: "svc",
        needs: &[Nvic],
        leaves_stack: true,
        claim: None,
        shows: &["RRJHJ", "RNSWG"],
    },
];

/// The program that a return from the System Control Space needs, whose outcome goes to the human before a replay
/// follows it, as `frame/svc`'s.
pub(crate) const OPEN: [Program; 1] = [Program {
    group: "unframe",
    name: "svc",
    needs: &[Nvic],
    leaves_stack: true,
    claim: None,
    shows: &["RRJHJ"],
}];

/// The groups, in the programs' order: those by hand, then those that the plan writes.
pub(crate) fn groups() -> Vec<&'static str> {
    let hand = PROGRAMS.iter().chain(&OPEN).map(|p| p.group);
    let mut groups: Vec<&str> = hand.chain(WRITTEN).collect();
    groups.dedup();
    groups
}

#[cfg(test)]
mod tests;
