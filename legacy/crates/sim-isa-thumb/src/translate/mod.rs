//! Translation of decoded instructions into IR blocks.
//!
//! - One `InstrStart` per instruction with its cycles: the [`CostClass`] of the instruction through the core's
//!   [`CostTable`].
//! - Instructions inside an IT block run in a conditional region (`BranchIf` over the instruction when its
//!   condition fails). A conditional direct branch becomes `Terminator::Branch`; a conditional indirect
//!   branch stores its target in the `r15` state field inside the region and selects it afterwards.
//! - ITSTATE at block entry is a translation input (the entry state); every instruction that changes it writes the new value (after the
//!   instruction, so a fault sees the faulting instruction's state; `SVC` advances it first).
//! - A block ends at a branch, a trap, a wait, after `MSR`/`CPS`/`ISB`/`SEV` (at the end of the enclosing IT
//!   block), after `max_instrs` instructions, or before an IT block that would not fit.

mod alu;
mod ctrl;
mod emit;
mod fp;
mod mem;
mod mul;
mod simd;

use sim_ir::{Terminator, Ty, Val};
use sim_isa::{BlockStart, TranslateError, Translation};

use crate::costs::{CostClass, CostTable};
use crate::decode::{decode, is_wide};
use crate::fp::FpOp;
use crate::ids::{Gpr, StateReg, Trap, UsageFault, Wait, Width};
use crate::instr::{Decoded, DpOp, DspMul, Fp, Hint, Instr};
use crate::isa::Config;
use crate::it::ItState;
use emit::{Emit, Skip};

/// How an instruction continues.
#[derive(Clone, Copy)]
enum Flow {
    /// With the next instruction (or at the target recorded by a PC write).
    Next,
    /// With the next instruction, in a new block.
    Stop,
    /// At a constant address.
    Jump(u32),
    /// At `target` if `cond`, else with the next instruction (`B<cond>`, `CBZ`).
    Branch {
        cond: Val,
        target: u32,
    },
    Trap(Trap),
    Wait(Wait),
}

/// Translates the block at `start.pc`, entered with ITSTATE `start.entry`, under `cfg` (see
/// [`crate::Thumb`]): at most `max_instrs` (at least 1) instructions; `fetch` reads the halfword at an
/// address (`None`: not fetchable); `costs` gives the cycles of each instruction.
pub(crate) fn translate(
    costs: CostTable,
    fetch: &mut dyn FnMut(u32) -> Option<u16>,
    start: BlockStart<ItState>,
    cfg: Config,
    max_instrs: u32,
) -> Result<Translation, TranslateError> {
    let BlockStart { pc, entry: it } = start;
    if !cfg.thumb {
        return invalid_state(costs, pc);
    }
    let mut t = Translator {
        costs,
        em: Emit::new(pc, cfg),
        pc,
        it,
        stop: false,
    };
    let mut count = 0;
    let exit = loop {
        let decoded = match fetch_decode(fetch, t.pc, t.it) {
            Ok(d) => d,
            Err(addr) if count == 0 => return Err(TranslateError::Fetch { addr }),
            Err(_) => break Terminator::Jump(t.pc),
        };
        if count > 0 && !t.fits(decoded.instr, max_instrs - count) {
            break Terminator::Jump(t.pc);
        }
        count += 1;
        if let Some(exit) = t.instruction(decoded) {
            break exit;
        }
        if count >= max_instrs || (t.stop && !t.it.in_block()) {
            break Terminator::Jump(t.pc);
        }
    };
    let len = t.pc.wrapping_sub(pc);
    translation(t.em, exit, len, t.it)
}

/// The block at `pc` with `EPSR.T` = 0: no instruction is fetched, the first one raises INVSTATE.
fn invalid_state(costs: CostTable, pc: u32) -> Result<Translation, TranslateError> {
    let mut em = Emit::new(pc, Config::RESET);
    em.instr(pc, costs.cycles(CostClass::Exception));
    let trap = Trap::Usage(UsageFault::InvState).id();
    translation(em, Terminator::Trap(trap), 0, ItState::NONE)
}

/// The block of `em` ending in `exit`, covering `len` guest bytes, with ITSTATE `it` after its last instruction
/// (`Translation::leaves_default`: outside an IT block); a violated IR rule (a translator bug) is
/// [`TranslateError::Invalid`].
fn translation(
    em: Emit,
    exit: Terminator,
    len: u32,
    it: ItState,
) -> Result<Translation, TranslateError> {
    em.finish(exit)
        .map(|block| Translation {
            block,
            len,
            leaves_default: !it.in_block(),
        })
        .map_err(TranslateError::Invalid)
}

/// Fetches and decodes the instruction at `pc`; `Err` holds the address that could not be fetched.
fn fetch_decode(
    fetch: &mut dyn FnMut(u32) -> Option<u16>,
    pc: u32,
    it: ItState,
) -> Result<Decoded, u32> {
    let hw1 = fetch(pc).ok_or(pc)?;
    let hw2 = if is_wide(hw1) {
        let addr = pc.wrapping_add(2);
        fetch(addr).ok_or(addr)?
    } else {
        0
    };
    Ok(decode(hw1, hw2, it.in_block()))
}

struct Translator {
    /// The cycles per instruction class of the core.
    costs: CostTable,
    em: Emit,
    /// Address of the next instruction.
    pc: u32,
    /// ITSTATE before the next instruction.
    it: ItState,
    /// An instruction that changes state later instructions depend on asked to end the block.
    stop: bool,
}

impl Translator {
    /// Whether `instr` fits into `room` more instructions: an IT block is kept in one block.
    fn fits(&self, instr: Instr, room: u32) -> bool {
        match instr {
            Instr::It { state } if !self.it.in_block() => ItState::new(state).remaining() < room,
            _ => true,
        }
    }

    /// Translates one instruction; returns the block exit if it ends the block.
    fn instruction(&mut self, d: Decoded) -> Option<Terminator> {
        let it = self.it;
        let instr = it_rule(d.instr, it);
        let next = self.pc.wrapping_add(d.width.bytes());
        self.em.instr(self.pc, self.costs.cycles(cost(instr)));
        let after = it_after(instr, it);
        if instr == Instr::Svc {
            self.write_it(it, after);
        }
        let cond = it.cond().filter(|_| !matches!(instr, Instr::Bkpt { .. }));
        let region = cond.map(|c| {
            let pass = alu::cond_holds(&mut self.em, c);
            let fail = self.em.not(pass);
            (pass, self.em.skip_if(fail))
        });
        let flow = body(&mut self.em, instr, next, d.width);
        let (flow, pass) = match region {
            Some((pass, skip)) => (self.close_region(skip, flow), Some(pass)),
            None => (flow, None),
        };
        if instr != Instr::Svc {
            self.write_it(it, after);
        }
        self.it = after;
        self.pc = next;
        self.exit(flow, pass, next)
    }

    /// Converts flows that a conditional region cannot express, then closes the region.
    fn close_region(&mut self, skip: Skip, flow: Flow) -> Flow {
        let flow = match flow {
            Flow::Trap(trap) => {
                self.em.trap(trap);
                Flow::Next
            }
            // A conditional WFI/WFE completes immediately (an architecturally allowed spurious wake-up).
            Flow::Wait(_) => Flow::Stop,
            other => other,
        };
        self.em.end_skip(skip);
        flow
    }

    fn write_it(&mut self, before: ItState, after: ItState) {
        if before != after {
            let v = self.em.c(Ty::I8, u64::from(after.bits()));
            self.em.put(StateReg::ItState, v);
        }
    }

    fn exit(&mut self, flow: Flow, pass: Option<Val>, next: u32) -> Option<Terminator> {
        match flow {
            Flow::Next => self.indirect(pass, next),
            Flow::Stop => {
                self.stop = true;
                None
            }
            Flow::Jump(target) => Some(match pass {
                Some(cond) => Terminator::Branch {
                    cond,
                    taken: target,
                    not_taken: next,
                },
                None => Terminator::Jump(target),
            }),
            Flow::Branch { cond, target } => Some(Terminator::Branch {
                cond,
                taken: target,
                not_taken: next,
            }),
            Flow::Trap(trap) => Some(Terminator::Trap(trap.id())),
            Flow::Wait(wait) => Some(Terminator::Wait(wait.id())),
        }
    }

    /// The `Indirect` exit of an instruction that wrote the PC.
    fn indirect(&mut self, pass: Option<Val>, next: u32) -> Option<Terminator> {
        let target = self.em.take_target()?;
        let target = match pass {
            Some(cond) => {
                let fallthrough = self.em.c32(next);
                self.em.select(cond, target, fallthrough)
            }
            None => target,
        };
        Some(Terminator::Indirect(target))
    }
}

/// The ITSTATE after `instr`: set by `IT`; unchanged by a trap that is taken at the instruction (`BKPT` is
/// unconditional; an UNDEFINED instruction that fails its condition is a NOP and advances).
fn it_after(instr: Instr, it: ItState) -> ItState {
    match instr {
        Instr::It { state } => ItState::new(state),
        Instr::Bkpt { .. } => it,
        Instr::Undefined | Instr::Fp(Fp::Undefined) | Instr::NoCp if it.cond().is_none() => it,
        _ => it.advance(),
    }
}

/// IT block rules of the M33 (100230 r1p0-08 §C.7): `IT`, `B<cond>`, `CBZ`/`CBNZ` and `CPS` inside an IT
/// block, and PC-writing instructions other than the last of an IT block, are UNDEFINED.
fn it_rule(instr: Instr, it: ItState) -> Instr {
    if !it.in_block() {
        return instr;
    }
    let forbidden = matches!(
        instr,
        Instr::It { .. } | Instr::B { cond: Some(_), .. } | Instr::Cbz { .. } | Instr::Cps { .. }
    );
    if forbidden || (writes_pc(instr) && !it.last()) {
        Instr::Undefined
    } else {
        instr
    }
}

/// Whether `instr` branches.
fn writes_pc(instr: Instr) -> bool {
    match instr {
        Instr::B { .. }
        | Instr::Bl { .. }
        | Instr::Bx { .. }
        | Instr::Blx { .. }
        | Instr::TableBranch { .. } => true,
        Instr::Dp(dp) => {
            dp.rd == Gpr::PC && !matches!(dp.op, DpOp::Tst | DpOp::Teq | DpOp::Cmp | DpOp::Cmn)
        }
        Instr::Load { rt, .. } => rt == Gpr::PC,
        Instr::LoadMultiple { regs, .. } => regs & 0x8000 != 0,
        _ => false,
    }
}

/// Emits the operation of `instr` (`next` = address of the following instruction).
fn body(em: &mut Emit, instr: Instr, next: u32, width: Width) -> Flow {
    match instr {
        Instr::Dp(d) => alu::dp(em, d),
        Instr::Adr { rd, offset } => alu::adr(em, rd, offset),
        Instr::Movt { rd, imm } => alu::movt(em, rd, imm),
        Instr::Bits { op, rd, rm } => alu::bits(em, op, rd, rm),
        Instr::Extend(x) => alu::extend(em, x),
        Instr::BitInsert { rd, rn, lsb, width } => alu::bit_insert(em, rd, rn, lsb, width),
        Instr::BitExtract(x) => alu::bit_extract(em, x),
        Instr::Sat(s) => alu::sat(em, s),
        Instr::Sat16 {
            signed,
            rd,
            rn,
            bits,
        } => alu::sat16(em, signed, rd, rn, bits),
        Instr::QArith { op, rd, rm, rn } => alu::qarith(em, op, rd, rm, rn),
        Instr::Sel { rd, rn, rm } => alu::sel(em, rd, rn, rm),
        Instr::Pkh(p) => alu::pkh(em, p),
        Instr::Parallel(p) => simd::parallel(em, p),
        Instr::Mul { flags, rd, rn, rm } => mul::mul(em, flags, rd, rn, rm),
        Instr::MulAcc(x) => mul::mul_acc(em, x),
        Instr::MulLong(x) => mul::mul_long(em, x),
        Instr::DspMul(x) => mul::dsp_mul(em, x),
        Instr::Usad8 { rd, rn, rm, ra } => mul::usad8(em, rd, rn, rm, ra),
        Instr::Div { signed, rd, rn, rm } => mul::div(em, signed, rd, rn, rm),
        Instr::Load { access, rt, addr } => mem::load(em, access, rt, addr),
        Instr::Store { access, rt, addr } => mem::store(em, access, rt, addr),
        Instr::LoadDual { rt, rt2, addr } => mem::load_dual(em, rt, rt2, addr),
        Instr::StoreDual { rt, rt2, addr } => mem::store_dual(em, rt, rt2, addr),
        Instr::LoadMultiple {
            rn,
            regs,
            wback,
            before,
        } => mem::load_multiple(em, rn, regs, wback, before),
        Instr::StoreMultiple {
            rn,
            regs,
            wback,
            before,
        } => mem::store_multiple(em, rn, regs, wback, before),
        Instr::LoadExcl { size, rt, rn, imm } => mem::load_excl(em, size, rt, rn, imm),
        Instr::StoreExcl(x) => mem::store_excl(em, x),
        Instr::AcquireRelease {
            store,
            size,
            rt,
            rn,
        } => mem::acquire_release(em, store, size, rt, rn),
        Instr::Clrex => mem::clrex(em),
        Instr::TableBranch { half, rn, rm } => mem::table_branch(em, half, rn, rm),
        Instr::It { .. } => {}
        Instr::Fp(f) => return fp::fp(em, f),
        other => return control(em, other, next, width),
    }
    Flow::Next
}

/// Branches, system instructions, hints and traps.
fn control(em: &mut Emit, instr: Instr, next: u32, width: Width) -> Flow {
    match instr {
        Instr::B { cond, offset } => ctrl::b(em, cond, offset),
        Instr::Bl { offset } => ctrl::bl(em, offset, next),
        Instr::Bx { rm } => ctrl::bx(em, rm, None),
        Instr::Blx { rm } => ctrl::bx(em, rm, Some(next)),
        Instr::Cbz {
            nonzero,
            rn,
            offset,
        } => ctrl::cbz(em, nonzero, rn, offset),
        Instr::Mrs { rd, sysm } => ctrl::mrs(em, rd, sysm),
        Instr::Msr { rn, sysm, mask } => ctrl::msr(em, rn, sysm, mask),
        Instr::Cps { disable, i, f } => ctrl::cps(em, disable, i, f),
        Instr::Hint(h) => ctrl::hint(em, h, width),
        Instr::Barrier(b) => ctrl::barrier(b),
        Instr::Svc => Flow::Trap(Trap::Svc),
        Instr::Bkpt { imm } => Flow::Trap(Trap::Bkpt(imm)),
        Instr::NoCp => Flow::Trap(Trap::Usage(UsageFault::NoCp)),
        _ => Flow::Trap(Trap::Undefined),
    }
}

/// The cost class of `instr`.
fn cost(instr: Instr) -> CostClass {
    match instr {
        Instr::Mul { .. }
        | Instr::DspMul(DspMul { ra: None, .. })
        | Instr::Usad8 { ra: None, .. } => CostClass::Multiply,
        Instr::MulAcc(_) | Instr::DspMul(_) | Instr::Usad8 { .. } => CostClass::MultiplyAccumulate,
        Instr::MulLong(_) => CostClass::MultiplyLong,
        Instr::Div { .. } => CostClass::Divide,
        Instr::Load { rt: Gpr::PC, .. } => CostClass::LoadPc,
        Instr::Load { .. } | Instr::AcquireRelease { store: false, .. } => CostClass::Load,
        Instr::Store { .. } | Instr::AcquireRelease { .. } => CostClass::Store,
        Instr::LoadDual { .. } => CostClass::LoadDual,
        Instr::StoreDual { .. } => CostClass::StoreDual,
        Instr::LoadMultiple { regs, .. } => CostClass::LoadMultiple(list_len(regs)),
        Instr::StoreMultiple { regs, .. } => CostClass::StoreMultiple(list_len(regs)),
        Instr::LoadExcl { .. } => CostClass::LoadExclusive,
        Instr::StoreExcl(_) => CostClass::StoreExclusive,
        Instr::B { .. }
        | Instr::Bl { .. }
        | Instr::Bx { .. }
        | Instr::Blx { .. }
        | Instr::Cbz { .. } => CostClass::Branch,
        Instr::TableBranch { .. } => CostClass::TableBranch,
        Instr::It { .. } => CostClass::It,
        Instr::Mrs { .. } | Instr::Msr { .. } | Instr::Cps { .. } => CostClass::System,
        Instr::Barrier(_) | Instr::Clrex => CostClass::Barrier,
        Instr::Hint(Hint::Wfi | Hint::Wfe) => CostClass::Wait,
        Instr::Hint(_) => CostClass::Hint,
        Instr::Svc | Instr::Bkpt { .. } | Instr::Undefined | Instr::NoCp => CostClass::Exception,
        Instr::Fp(f) => fp_cost(f),
        _ if writes_pc(instr) => CostClass::AluPc,
        _ => CostClass::Alu,
    }
}

/// Number of registers in a list (0..=16).
fn list_len(regs: u16) -> u8 {
    u8::try_from(regs.count_ones()).unwrap_or(u8::MAX)
}

/// The cost class of an FP instruction (fp-and-stack-limit.md "Details and edge cases"): `VLDR`/`VSTR` like `LDR`/`LDRD`,
/// `VLDM`/`VSTM` like `LDM` per word, `VDIV`/`VSQRT` and the multiply-accumulates their own, the rest one cycle.
fn fp_cost(f: Fp) -> CostClass {
    match f {
        Fp::Transfer { store, regs, .. } => match (store, regs.count) {
            (false, 1) => CostClass::Load,
            (false, _) => CostClass::LoadDual,
            (true, 1) => CostClass::Store,
            (true, _) => CostClass::StoreDual,
        },
        Fp::Multiple {
            store: false, regs, ..
        } => CostClass::LoadMultiple(regs.count),
        Fp::Multiple { regs, .. } => CostClass::StoreMultiple(regs.count),
        Fp::Binary { op: FpOp::Div, .. } | Fp::Monadic { op: FpOp::Sqrt, .. } => {
            CostClass::FpDivide
        }
        Fp::MulAdd { .. } => CostClass::FpMac,
        Fp::Undefined => CostClass::Exception,
        _ => CostClass::FpData,
    }
}
