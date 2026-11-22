//! Branches, system instructions, hints and traps.

use sim_ir::CmpOp;

use super::Flow;
use super::alu::cond_holds;
use super::emit::Emit;
use super::mem::bx_write_pc;
use crate::ids::{Gpr, Helper, Wait, Width};
use crate::instr::{Barrier, Hint};
use crate::it::Cond;

/// The PC-relative target `PC + offset`.
fn target(em: &Emit, offset: i32) -> u32 {
    em.pc_value().wrapping_add_signed(offset)
}

/// `B` (T1/T3 carry their own condition).
pub(super) fn b(em: &mut Emit, cond: Option<Cond>, offset: i32) -> Flow {
    let to = target(em, offset);
    match cond {
        Some(c) => Flow::Branch {
            cond: cond_holds(em, c),
            target: to,
        },
        None => Flow::Jump(to),
    }
}

/// `LR = next | 1` (the return address of `BL`/`BLX`).
fn link(em: &mut Emit, next: u32) {
    let lr = em.c32(next | 1);
    em.set_reg(Gpr::LR, lr);
}

pub(super) fn bl(em: &mut Emit, offset: i32, next: u32) -> Flow {
    link(em, next);
    Flow::Jump(target(em, offset))
}

/// `BX` (`link` = false) and `BLX` (register).
pub(super) fn bx(em: &mut Emit, rm: Gpr, next: Option<u32>) -> Flow {
    let to = em.reg(rm);
    if let Some(next) = next {
        link(em, next);
    }
    bx_write_pc(em, to);
    Flow::Next
}

/// `CBZ`, `CBNZ`.
pub(super) fn cbz(em: &mut Emit, nonzero: bool, rn: Gpr, offset: u32) -> Flow {
    let v = em.reg(rn);
    let op = if nonzero { CmpOp::Ne } else { CmpOp::Eq };
    Flow::Branch {
        cond: em.cmp_imm(op, v, 0),
        target: em.pc_value().wrapping_add(offset),
    }
}

pub(super) fn mrs(em: &mut Emit, rd: Gpr, sysm: u8) -> Flow {
    let sysm = em.c32(sysm.into());
    let v = em.call_ret(Helper::ReadSpecial, &[sysm]);
    em.set_reg(rd, v);
    Flow::Next
}

pub(super) fn msr(em: &mut Emit, rn: Gpr, sysm: u8, mask: u8) -> Flow {
    let sel = em.c32(u32::from(sysm) | u32::from(mask) << 8);
    let v = em.reg(rn);
    em.call(Helper::WriteSpecial, &[sel, v]);
    Flow::Stop
}

pub(super) fn cps(em: &mut Emit, disable: bool, i: bool, f: bool) -> Flow {
    let bits = em.c32(u32::from(disable) | u32::from(i) << 1 | u32::from(f) << 2);
    em.call(Helper::ChangeProcessorState, &[bits]);
    Flow::Stop
}

pub(super) fn hint(em: &mut Emit, h: Hint, width: Width) -> Flow {
    match h {
        Hint::Nop => Flow::Next,
        Hint::Sev => {
            em.call(Helper::SendEvent, &[]);
            Flow::Next
        }
        Hint::Wfi => Flow::Wait(Wait::Interrupt(width)),
        Hint::Wfe => Flow::Wait(Wait::Event(width)),
    }
}

pub(super) const fn barrier(b: Barrier) -> Flow {
    match b {
        Barrier::Data => Flow::Next,
        Barrier::Instruction => Flow::Stop,
    }
}
