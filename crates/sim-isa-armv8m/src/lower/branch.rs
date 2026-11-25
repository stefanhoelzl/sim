//! Branches. A direct branch goes inside the unit where the unit holds its target, else out of it; BX, BLX, and the
//! loads of the pc write EPSR.T from bit 0 and go on at the target with bit 0 clear [DDI0553 rB.z §C1.4.7 p.471].

use sim::ir::Extend;
use sim::memory::{Align, Width};

use super::mem::load_write_pc;
use super::ops::Ops;
use super::{B, Ctx, End, Flow, fails, read, slot};
use crate::instr::Reg;
use crate::it::Cond;
use crate::slots::Armv8mSlot as S;

/// B; a condition of the encoding (T1, T3, outside an IT block) lets the unit go on after the branch.
pub(super) fn b<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, cond: Cond, offset: i32) -> End<'t> {
    let target = ctx.pc().wrapping_add_signed(offset);
    if let Some(test) = cond.test() {
        let fails = fails(ir, test, cond.inverted());
        ir.branch_next(fails);
        End::Direct(target, Flow::Continues)
    } else {
        End::Direct(target, Flow::Leaves)
    }
}

/// The return address of BL and BLX: the next instruction, in Thumb state.
fn link(ir: &mut B<'_, '_>, ctx: &Ctx<'_, '_>) {
    let ret = ir.k(ctx.next() | 1);
    ir.set(S::Lr, ret);
}

pub(super) fn bl<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, offset: i32) -> End<'t> {
    link(ir, ctx);
    End::Direct(ctx.pc().wrapping_add_signed(offset), Flow::Leaves)
}

/// BX (`BXWritePC`).
pub(super) fn bx<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, rm: Reg) -> End<'t> {
    let target = read(ir, ctx, rm);
    load_write_pc(ir, target)
}

/// BLX (register): the target is read before LR is written.
pub(super) fn blx<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, rm: Reg) -> End<'t> {
    let target = read(ir, ctx, rm);
    link(ir, ctx);
    load_write_pc(ir, target)
}

/// CBZ, CBNZ: the unit goes on after them.
pub(super) fn cbz<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    nonzero: bool,
    rn: Reg,
    offset: u32,
) -> End<'t> {
    let value = ir.get(slot(rn));
    let zero = ir.eqi(value, 0);
    let fails = if nonzero { zero } else { ir.not1(zero) };
    ir.branch_next(fails);
    End::Direct(ctx.pc().wrapping_add(offset), Flow::Continues)
}

/// TBB, TBH: the pc plus twice the table's entry.
pub(super) fn table_branch<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    half: bool,
    rn: Reg,
    rm: Reg,
) -> End<'t> {
    let base = read(ir, ctx, rn);
    let index = ir.get(slot(rm));
    let (index, width) = if half {
        (ir.shli(index, 1), Width::W16)
    } else {
        (index, Width::W8)
    };
    let at = ir.add(base, index);
    let entry = ir.load(at, width, Extend::Zero, Align::Any);
    let offset = ir.shli(entry, 1);
    let target = ir.addi(offset, ctx.pc());
    End::Pc(target)
}
