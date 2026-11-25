//! The lowering of a decoded instruction to the ops of the IR.
//!
//! Each instruction: the condition check, which on failure advances ITSTATE and branches to the next instruction;
//! the body, which writes its registers, ITSTATE, and a base writeback only after its last memory access, so that a
//! fault leaves the state as before the instruction [DDI0553 rB.z §C1.3.5 p.464] [DDI0553 rB.z §B3.27.5 p.132]; then
//! the advanced ITSTATE and the transfer.

mod alu;
mod bits;
mod branch;
mod class;
mod mem;
mod mul;
mod ops;
mod system;

pub(crate) use class::class;

use sim::ir::{InstrBuilder, Label, Value};

use crate::costs::Costs;
use crate::instr::{Instr, Reg};
use crate::it::{ItState, Test};
use crate::slots::{Armv8mSlot as S, Exception};
use ops::Ops;

/// The builder of one instruction.
type B<'u, 't> = InstrBuilder<'u, 't, S>;

/// What the lowering of an instruction knows besides the instruction.
pub(crate) struct Ctx<'c, 'u> {
    /// The instruction's address.
    pub(crate) addr: u32,
    /// The instruction's length in bytes.
    pub(crate) len: u32,
    /// ITSTATE before the instruction: part of the translation key.
    pub(crate) itstate: ItState,
    pub(crate) costs: &'c Costs,
    /// The implemented bits of BASEPRI.
    pub(crate) basepri_mask: u32,
    /// The instructions of the unit so far, by address: the targets a direct branch can reach inside the unit.
    pub(crate) labels: &'c [(u32, Label<'u>)],
}

impl Ctx<'_, '_> {
    /// The value a read of the pc gives: the instruction's address plus 4 [DDI0553 rB.z §B3.3 p.72].
    const fn pc(&self) -> u32 {
        self.addr.wrapping_add(4)
    }

    /// The address of the next instruction.
    const fn next(&self) -> u32 {
        self.addr.wrapping_add(self.len)
    }
}

/// Whether the unit can go on after an instruction: whether it can fall through to the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    Continues,
    Leaves,
}

/// How the body of an instruction ends.
#[derive(Clone, Copy)]
enum End<'t> {
    /// At the next instruction.
    Next,
    /// A write of the pc: a refill, then the run goes on at the value.
    Pc(Value<'t>),
    /// A direct branch to the address, taken: a refill. The flow says whether the branch was conditional.
    Direct(u32, Flow),
    /// A sync at the next instruction, ITSTATE advanced.
    Sync,
    /// An exception the instruction raises at its own address, ITSTATE not advanced.
    Raise,
}

/// Lowers `instr` into `ir`.
pub(crate) fn lower<'u>(ir: &mut B<'u, '_>, ctx: &Ctx<'_, 'u>, instr: Instr) -> Flow {
    let unconditional = matches!(instr, Instr::Bkpt | Instr::UndefinedInIt);
    let cond = ctx.itstate.cond();
    if !unconditional && let Some(test) = cond.test() {
        let fails = fails(ir, test, cond.inverted());
        skip(ir, ctx, fails);
    }
    let end = body(ir, ctx, instr);
    finish(ir, ctx, end)
}

/// The body of `instr`: one arm per decoded instruction, so a new instruction can't go unlowered.
#[expect(
    clippy::too_many_lines,
    reason = "a dispatch table: one arm per variant of the decoded instruction, exhaustive"
)]
fn body<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, instr: Instr) -> End<'t> {
    match instr {
        Instr::Dp(dp) => alu::data_processing(ir, ctx, dp),
        Instr::Adr { rd, offset } => alu::adr(ir, ctx, rd, offset),
        Instr::Movt { rd, imm } => alu::movt(ir, rd, imm),
        Instr::Mul { flags, rd, rn, rm } => {
            mul::mul(ir, flags, rd, rn, rm);
            End::Next
        }
        Instr::MulAcc(m) => {
            mul::mul_acc(ir, m);
            End::Next
        }
        Instr::MulLong(m) => {
            mul::long(ir, m);
            End::Next
        }
        Instr::DspMul(m) => {
            mul::dsp(ir, m);
            End::Next
        }
        Instr::Usad8 { rd, rn, rm, ra } => {
            mul::usad8(ir, rd, rn, rm, ra);
            End::Next
        }
        Instr::Div { signed, rd, rn, rm } => {
            mul::div(ir, signed, rd, rn, rm);
            End::Next
        }
        Instr::Bits { op, rd, rm } => {
            bits::bits(ir, op, rd, rm);
            End::Next
        }
        Instr::Extend(e) => {
            bits::extend(ir, e);
            End::Next
        }
        Instr::BitInsert { rd, rn, lsb, width } => {
            bits::bit_insert(ir, rd, rn, lsb, width);
            End::Next
        }
        Instr::BitExtract(e) => {
            bits::bit_extract(ir, e);
            End::Next
        }
        Instr::Sat(s) => {
            bits::sat(ir, s);
            End::Next
        }
        Instr::Sat16 {
            signed,
            rd,
            rn,
            bits,
        } => {
            bits::sat16(ir, signed, rd, rn, bits);
            End::Next
        }
        Instr::QArith(q) => {
            bits::q_arith(ir, q);
            End::Next
        }
        Instr::Parallel(p) => {
            bits::parallel(ir, p);
            End::Next
        }
        Instr::Sel { rd, rn, rm } => {
            bits::sel(ir, rd, rn, rm);
            End::Next
        }
        Instr::Pkh(p) => {
            bits::pkh(ir, p);
            End::Next
        }
        Instr::Load { access, rt, addr } => mem::load(ir, ctx, access, rt, addr),
        Instr::Store { access, rt, addr } => mem::store(ir, ctx, access, rt, addr),
        Instr::LoadDual { rt, rt2, addr } => mem::load_dual(ir, ctx, rt, rt2, addr),
        Instr::StoreDual { rt, rt2, addr } => mem::store_dual(ir, ctx, rt, rt2, addr),
        Instr::LoadMultiple(m) => mem::load_multiple(ir, m),
        Instr::StoreMultiple(m) => mem::store_multiple(ir, m),
        Instr::LoadExclusive(x) => mem::load_exclusive(ir, x),
        Instr::StoreExclusive(x) => mem::store_exclusive(ir, ctx, x),
        Instr::LoadAcquire { width, rt, rn } => mem::load_acquire(ir, width, rt, rn),
        Instr::StoreRelease { width, rt, rn } => mem::store_release(ir, width, rt, rn),
        Instr::Clrex => mem::clrex(ir),
        Instr::TableBranch { half, rn, rm } => branch::table_branch(ir, ctx, half, rn, rm),
        Instr::B { cond, offset } => branch::b(ir, ctx, cond, offset),
        Instr::Bl { offset } => branch::bl(ir, ctx, offset),
        Instr::Bx { rm } => branch::bx(ir, ctx, rm),
        Instr::Blx { rm } => branch::blx(ir, ctx, rm),
        Instr::Cbz {
            nonzero,
            rn,
            offset,
        } => branch::cbz(ir, ctx, nonzero, rn, offset),
        Instr::It { state } => system::it(ir, state),
        Instr::Mrs { rd, reg } => system::mrs(ir, rd, reg),
        Instr::Msr { rn, reg, mask } => system::msr(ir, rn, reg, mask, ctx.basepri_mask),
        Instr::Cps {
            disable,
            i: primask,
            f,
        } => system::cps(ir, disable, primask, f),
        Instr::Hint(hint) => system::hint(ir, hint),
        Instr::Barrier => End::Next,
        Instr::Svc => system::svc(ir),
        Instr::Bkpt => system::bkpt(ir),
        Instr::NoCp => system::raise(ir, Exception::NoCp),
        Instr::Undefined | Instr::UndefinedInIt => system::raise(ir, Exception::UndefInstr),
    }
}

/// The one instruction of a unit translated under EPSR.T 0: INVSTATE [DDI0553 rB.z §B3.5.2 p.75].
pub(crate) fn invalid_state<'u>(ir: &mut B<'u, '_>, ctx: &Ctx<'_, 'u>) -> Flow {
    let end = system::raise(ir, Exception::InvState);
    finish(ir, ctx, end)
}

/// The advanced ITSTATE, then the transfer.
fn finish<'u, 't>(ir: &mut B<'u, 't>, ctx: &Ctx<'_, 'u>, end: End<'t>) -> Flow {
    if !matches!(end, End::Raise) && ctx.itstate.in_block() {
        let advanced = ir.k(u32::from(ctx.itstate.advance().bits()));
        ir.set(S::ItState, advanced);
    }
    match end {
        End::Next => Flow::Continues,
        End::Pc(target) => {
            refill(ir, ctx);
            ir.goto(target);
            Flow::Leaves
        }
        End::Direct(target, flow) => {
            refill(ir, ctx);
            direct(ir, ctx, target);
            flow
        }
        End::Sync => {
            let next = ir.k(ctx.next());
            ir.sync(next);
            Flow::Leaves
        }
        End::Raise => {
            let own = ir.k(ctx.addr);
            ir.sync(own);
            Flow::Leaves
        }
    }
}

/// Continues at `target`: inside the unit if it holds the target, else out of it.
fn direct<'u>(ir: &mut B<'u, '_>, ctx: &Ctx<'_, 'u>, target: u32) {
    if let Some(&(_, label)) = ctx.labels.iter().find(|&&(addr, _)| addr == target) {
        let always = ir.k(1);
        ir.branch(always, label);
    } else {
        let target = ir.k(target);
        ir.goto(target);
    }
}

/// Charges the pipeline refill of a taken branch or a write of the pc.
fn refill(ir: &mut B<'_, '_>, ctx: &Ctx<'_, '_>) {
    let cycles = ir.k(ctx.costs.refill());
    ir.charge(cycles);
}

/// Skips the rest of the instruction if `fails` holds: ITSTATE advances, and the run goes on at the next one.
fn skip<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, fails: Value<'t>) {
    if ctx.itstate.in_block() {
        let advanced = ir.k(u32::from(ctx.itstate.advance().bits()));
        let current = ir.k(u32::from(ctx.itstate.bits()));
        let itstate = ir.select(fails, advanced, current);
        ir.set(S::ItState, itstate);
    }
    ir.branch_next(fails);
}

/// 1 if the condition of `test`, inverted if `inverted`, fails, else 0 (`ConditionHolds`
/// [DDI0553 rB.z §E2.1.56 p.1945]).
fn fails<'t>(ir: &mut B<'_, 't>, test: Test, inverted: bool) -> Value<'t> {
    let holds = match test {
        Test::Eq => ir.get(S::Z),
        Test::Cs => ir.get(S::C),
        Test::Mi => ir.get(S::N),
        Test::Vs => ir.get(S::V),
        Test::Hi => {
            let (c, z) = (ir.get(S::C), ir.get(S::Z));
            let not_z = ir.not1(z);
            ir.and(c, not_z)
        }
        Test::Ge => n_equals_v(ir),
        Test::Gt => {
            let z = ir.get(S::Z);
            let not_z = ir.not1(z);
            let ge = n_equals_v(ir);
            ir.and(not_z, ge)
        }
    };
    if inverted { holds } else { ir.not1(holds) }
}

fn n_equals_v<'t>(ir: &mut B<'_, 't>) -> Value<'t> {
    let (n, v) = (ir.get(S::N), ir.get(S::V));
    ir.eq(n, v)
}

/// The slot of a register other than the pc: the callers route the pc themselves.
const fn slot(r: Reg) -> S {
    match r.index() {
        0 => S::R0,
        1 => S::R1,
        2 => S::R2,
        3 => S::R3,
        4 => S::R4,
        5 => S::R5,
        6 => S::R6,
        7 => S::R7,
        8 => S::R8,
        9 => S::R9,
        10 => S::R10,
        11 => S::R11,
        12 => S::R12,
        13 => S::Sp,
        _ => S::Lr,
    }
}

/// The value of `r`; the pc reads as the instruction's address plus 4.
fn read<'t>(ir: &mut B<'_, 't>, ctx: &Ctx<'_, '_>, r: Reg) -> Value<'t> {
    if r == Reg::PC {
        ir.k(ctx.pc())
    } else {
        ir.get(slot(r))
    }
}

/// Writes `v` into `r`, not the pc; SP keeps bits 1:0 zero [DDI0553 rB.z §B3.8 p.79] [100230 r1p0-08 §C.3 p.121].
fn write<'t>(ir: &mut B<'_, 't>, r: Reg, v: Value<'t>) {
    if r == Reg::SP {
        let aligned = ir.andi(v, !3);
        ir.set(S::Sp, aligned);
    } else {
        ir.set(slot(r), v);
    }
}

/// Writes N and Z of `result`.
fn set_nz<'t>(ir: &mut B<'_, 't>, result: Value<'t>) {
    let n = ir.lshri(result, 31);
    let z = ir.eqi(result, 0);
    ir.set(S::N, n);
    ir.set(S::Z, z);
}

/// Whether the privileged state: Handler mode or CONTROL.nPRIV 0 (`CurrentModeIsPrivileged`
/// [DDI0553 rB.z §E2.1.82 p.1951]); 1 or 0.
fn privileged<'t>(ir: &mut B<'_, 't>) -> Value<'t> {
    let ipsr = ir.get(S::Ipsr);
    let thread = ir.eqi(ipsr, 0);
    let control = ir.get(S::Control);
    let npriv = ir.andi(control, 1);
    let unprivileged = ir.and(thread, npriv);
    ir.not1(unprivileged)
}
