//! Loads and stores. Every access comes before the register writes and the base writeback, so a fault leaves the
//! registers as before the instruction. The accesses that DDI0553 requires aligned whatever `CCR.UNALIGN_TRP` says
//! check the alignment: LDM, STM, LDRD, STRD, the exclusives, LDA, STL [DDI0553 rB.z §B7.6 p.228].

use sim::ir::{Extend as Ext, Value};
use sim::memory::{Align, Width};

use super::ops::Ops;
use super::{B, Ctx, End, read, skip, slot, write};
use crate::instr::{Access, Address, Exclusive, Multiple, Offset, Reg};
use crate::slots::Armv8mSlot as S;

/// The address of the access, and the base's new value if the instruction writes it back.
fn address<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    addr: Address,
) -> (Value<'t>, Option<Value<'t>>) {
    // The pc as a base is the literal base, Align(PC, 4).
    let base = if addr.rn == Reg::PC {
        ir.k(ctx.pc() & !3)
    } else {
        ir.get(slot(addr.rn))
    };
    let offset = match addr.offset {
        Offset::Imm(offset) => ir.k(offset.cast_unsigned()),
        Offset::Reg { rm, shift } => {
            let index = read(ir, ctx, rm);
            ir.shli(index, shift.into())
        }
    };
    let offset_addr = ir.add(base, offset);
    let access = if addr.index { offset_addr } else { base };
    (access, addr.wback.then_some(offset_addr))
}

/// `LoadWritePC`: EPSR.T from bit 0, the branch to the rest [DDI0553 rB.z §E2.1.272 p.2034]
/// [DDI0553 rB.z §C1.4.7 p.471].
pub(super) fn load_write_pc<'t>(ir: &mut B<'_, 't>, value: Value<'t>) -> End<'t> {
    let t = ir.andi(value, 1);
    ir.set(S::T, t);
    End::Pc(ir.andi(value, !1))
}

/// A single load. With writeback into the loaded register, the loaded value stays [100230 r1p0-08 §C.11 p.126].
pub(super) fn load<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    access: Access,
    rt: Reg,
    addr: Address,
) -> End<'t> {
    let (at, wback) = address(ir, ctx, addr);
    let extend = if access.signed { Ext::Sign } else { Ext::Zero };
    let value = ir.load(at, access.width, extend, Align::Any);
    if let Some(base) = wback {
        write(ir, addr.rn, base);
    }
    if rt == Reg::PC {
        load_write_pc(ir, value)
    } else {
        write(ir, rt, value);
        End::Next
    }
}

/// A single store. With writeback of the stored register, the initial value is stored [100230 r1p0-08 §C.11 p.127].
pub(super) fn store<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    access: Access,
    rt: Reg,
    addr: Address,
) -> End<'t> {
    let value = ir.get(slot(rt));
    let (at, wback) = address(ir, ctx, addr);
    ir.store(at, value, access.width, Align::Any);
    if let Some(base) = wback {
        write(ir, addr.rn, base);
    }
    End::Next
}

/// LDRD.
pub(super) fn load_dual<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    rt: Reg,
    rt2: Reg,
    addr: Address,
) -> End<'t> {
    let (at, wback) = address(ir, ctx, addr);
    let first = ir.load(at, Width::W32, Ext::Zero, Align::Natural);
    let at2 = ir.addi(at, 4);
    let second = ir.load(at2, Width::W32, Ext::Zero, Align::Natural);
    if let Some(base) = wback {
        write(ir, addr.rn, base);
    }
    write(ir, rt, first);
    write(ir, rt2, second);
    End::Next
}

/// STRD.
pub(super) fn store_dual<'t>(
    ir: &mut B<'_, 't>,
    ctx: &Ctx<'_, '_>,
    rt: Reg,
    rt2: Reg,
    addr: Address,
) -> End<'t> {
    let (first, second) = (ir.get(slot(rt)), ir.get(slot(rt2)));
    let (at, wback) = address(ir, ctx, addr);
    ir.store(at, first, Width::W32, Align::Natural);
    let at2 = ir.addi(at, 4);
    ir.store(at2, second, Width::W32, Align::Natural);
    if let Some(base) = wback {
        write(ir, addr.rn, base);
    }
    End::Next
}

/// The registers of a list, ascending.
fn registers(regs: u16) -> impl Iterator<Item = Reg> {
    (0..16).filter(move |r| regs & (1 << r) != 0).map(Reg::new)
}

/// The first address of a load or store multiple, and the base after it.
fn span<'t>(ir: &mut B<'_, 't>, m: Multiple) -> (Value<'t>, Value<'t>) {
    let base = ir.get(slot(m.rn));
    let bytes = 4 * m.regs.count_ones();
    if m.before {
        let start = ir.addi(base, bytes.wrapping_neg());
        (start, start)
    } else {
        (base, ir.addi(base, bytes))
    }
}

/// LDM, LDMDB, POP. No register is a NOP; with writeback of a loaded base, the loaded value stays
/// [100230 r1p0-08 §C.4 p.122].
pub(super) fn load_multiple<'t>(ir: &mut B<'_, 't>, m: Multiple) -> End<'t> {
    if m.regs == 0 {
        return End::Next;
    }
    let (start, end) = span(ir, m);
    let mut values = Vec::new();
    for (k, r) in (0..).zip(registers(m.regs)) {
        let at = ir.addi(start, 4 * k);
        values.push((r, ir.load(at, Width::W32, Ext::Zero, Align::Natural)));
    }
    if m.wback {
        write(ir, m.rn, end);
    }
    let mut ending = End::Next;
    for (r, value) in values {
        if r == Reg::PC {
            ending = load_write_pc(ir, value);
        } else {
            write(ir, r, value);
        }
    }
    ending
}

/// STM, STMDB, PUSH. No register is a NOP; a stored base is stored with its initial value
/// [100230 r1p0-08 §C.4 p.122].
pub(super) fn store_multiple<'t>(ir: &mut B<'_, 't>, m: Multiple) -> End<'t> {
    if m.regs == 0 {
        return End::Next;
    }
    let values: Vec<Value<'t>> = registers(m.regs).map(|r| ir.get(slot(r))).collect();
    let (start, end) = span(ir, m);
    for (k, value) in (0..).zip(values) {
        let at = ir.addi(start, 4 * k);
        ir.store(at, value, Width::W32, Align::Natural);
    }
    if m.wback {
        write(ir, m.rn, end);
    }
    End::Next
}

/// LDREX, LDAEX: the load, then the monitor exclusive (`SetExclusiveMonitors` [DDI0553 rB.z §E2.1.373 p.2072]);
/// the M33's monitor tags no address [100230 r1p0-08 §C.9 p.125].
pub(super) fn load_exclusive<'t>(ir: &mut B<'_, 't>, x: Exclusive) -> End<'t> {
    let base = ir.get(slot(x.rn));
    let at = ir.addi(base, x.imm);
    let value = ir.load(at, x.width, Ext::Zero, Align::Natural);
    write(ir, x.rt, value);
    let exclusive = ir.k(1);
    ir.set(S::Exclusive, exclusive);
    End::Next
}

/// STREX, STLEX (`ExclusiveMonitorsPass` [DDI0553 rB.z §E2.1.125 p.1976]): the alignment check first, whatever the
/// monitor; an open monitor fails the store with status 1; else the store, status 0, and the monitor open.
pub(super) fn store_exclusive<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, x: Exclusive) -> End<'t> {
    let base = ir.get(slot(x.rn));
    let at = ir.addi(base, x.imm);
    ir.load(at, x.width, Ext::Zero, Align::Natural);
    let monitor = ir.get(S::Exclusive);
    let fails = ir.eqi(monitor, 0);
    let status = ir.get(slot(x.rd));
    let one = ir.k(1);
    let status = ir.select(fails, one, status);
    write(ir, x.rd, status);
    skip(ir, ctx, fails);
    let value = ir.get(slot(x.rt));
    ir.store(at, value, x.width, Align::Natural);
    let zero = ir.k(0);
    write(ir, x.rd, zero);
    ir.set(S::Exclusive, zero);
    End::Next
}

/// LDA, LDAB, LDAH.
pub(super) fn load_acquire<'t>(ir: &mut B<'_, 't>, width: Width, rt: Reg, rn: Reg) -> End<'t> {
    let at = ir.get(slot(rn));
    let value = ir.load(at, width, Ext::Zero, Align::Natural);
    write(ir, rt, value);
    End::Next
}

/// STL, STLB, STLH.
pub(super) fn store_release<'t>(ir: &mut B<'_, 't>, width: Width, rt: Reg, rn: Reg) -> End<'t> {
    let at = ir.get(slot(rn));
    let value = ir.get(slot(rt));
    ir.store(at, value, width, Align::Natural);
    End::Next
}

/// CLREX: the monitor open (`ClearExclusiveLocal` [DDI0553 rB.z §E2.1.51 p.1943]).
pub(super) fn clrex<'t>(ir: &mut B<'_, 't>) -> End<'t> {
    let open = ir.k(0);
    ir.set(S::Exclusive, open);
    End::Next
}
