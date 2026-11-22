//! The emitter: an IR [`Builder`] plus a cache of the state registers read or written in the block, so that
//! registers and flags flow between instructions as SSA values instead of state loads.
//!
//! Cache rules: a cached value is valid where it dominates. Entering a conditional region keeps the cache;
//! leaving it restores the cache from before the region, minus the registers written inside it. A helper
//! that may write state invalidates everything.

use sim_ir::{
    AccessKind, BinOp, Block, Builder, CmpOp, LabelId, Size, Terminator, Ty, UnOp, Val, VerifyError,
};

use crate::ids::{FpCheckKind, Gpr, Helper, StateReg, Trap, UsageFault};
use crate::isa::Config;

const REGS: usize = StateReg::COUNT;
const ALL_WRITTEN: u64 = (1 << REGS) - 1;

/// An open conditional region, returned by [`Emit::skip_if`] and consumed by [`Emit::end_skip`].
#[must_use]
pub(super) struct Skip {
    label: LabelId,
    saved: [Option<Val>; REGS],
    /// The registers written inside the enclosing region so far (`None`: not inside one).
    outer: Option<u64>,
    /// [`Emit::fp_checked`] at the region's start: a check inside the region does not count after it.
    fp_checked: bool,
}

/// Proof that the SP write of a writeback form was checked against the stack limit before the instruction's
/// first access ([`Emit::writeback_check`], [`Emit::sp_limit_check`]). Not `Copy`, and only those two construct
/// it, so [`Emit::set_base`] cannot be reached without a check (fp-and-stack-limit.md "Stack limits").
#[must_use]
pub(super) struct SpChecked(());

pub(super) struct Emit {
    b: Builder,
    /// The translation configuration (which optional traps are checked).
    cfg: Config,
    cache: [Option<Val>; REGS],
    /// Of the innermost open region (the outer ones are kept by their [`Skip`] tokens): bit per `StateReg` id
    /// written inside it.
    written: Option<u64>,
    /// Address of the current instruction.
    pc: u32,
    /// Branch target written to the PC outside a conditional region.
    target: Option<Val>,
    /// A branch target was written to the PC state field inside a conditional region.
    target_in_state: bool,
    /// An FP check ([`Emit::fp_check`]) dominates the current position.
    fp_checked: bool,
}

const fn slot(r: StateReg) -> usize {
    r.id().0 as usize
}

impl Emit {
    pub(super) fn new(entry: u32, cfg: Config) -> Self {
        Self {
            b: Builder::new(entry),
            cfg,
            cache: [None; REGS],
            written: None,
            pc: entry,
            target: None,
            target_in_state: false,
            fp_checked: false,
        }
    }

    /// The block; a violated IR rule is a translator bug.
    pub(super) fn finish(self, exit: Terminator) -> Result<Block, VerifyError> {
        self.b.finish(exit)
    }

    /// Starts the instruction at `pc`.
    pub(super) fn instr(&mut self, pc: u32, cycles: u16) {
        self.pc = pc;
        self.b.instr(pc, cycles);
    }

    /// `PC` as read by the current instruction (its address + 4).
    pub(super) const fn pc_value(&self) -> u32 {
        self.pc.wrapping_add(4)
    }

    pub(super) fn get(&mut self, r: StateReg) -> Val {
        if let Some(v) = self.cache[slot(r)] {
            return v;
        }
        let v = self.b.get_reg(r.ty(), r.id());
        self.cache[slot(r)] = Some(v);
        v
    }

    pub(super) fn put(&mut self, r: StateReg, v: Val) {
        self.b.set_reg(r.id(), v);
        self.cache[slot(r)] = Some(v);
        if let Some(written) = self.written.as_mut() {
            *written |= 1 << slot(r);
        }
    }

    /// `R[r]`; the PC reads as the instruction address + 4.
    pub(super) fn reg(&mut self, r: Gpr) -> Val {
        if r == Gpr::PC {
            self.c32(self.pc_value())
        } else {
            self.get(StateReg::Gpr(r))
        }
    }

    /// `R[r] = v`: SP bits 1:0 are RAZ/WI (100230 r1p0-08 §C.3); a PC write is a simple branch
    /// (`BranchWritePC`, bit 0 ignored). An SP write is a data-processing write: the new value is checked
    /// against the stack limit first ([`Emit::sp_limit_check`]). The other ways to write SP name their check:
    /// [`Emit::set_base`] (writeback) and [`Emit::set_sp_loaded`] (`LDR SP`).
    pub(super) fn set_reg(&mut self, r: Gpr, v: Val) {
        match r {
            Gpr::SP => {
                let v = self.and_imm(v, !3);
                let _checked = self.sp_limit_check(v);
                self.put(StateReg::Gpr(r), v);
            }
            Gpr::PC => {
                let target = self.and_imm(v, !1);
                self.branch_to(target);
            }
            _ => self.put(StateReg::Gpr(r), v),
        }
    }

    /// The base register of a writeback form: `r = v` once `checked` shows that SP, if `r` is SP, was
    /// checked ([`Emit::writeback_check`]) before the instruction's first access.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the proof is consumed so that one check serves one write"
    )]
    pub(super) fn set_base(&mut self, r: Gpr, v: Val, checked: SpChecked) {
        let _ = checked;
        if r == Gpr::SP {
            let v = self.and_imm(v, !3);
            self.put(StateReg::Gpr(r), v);
        } else {
            self.set_reg(r, v);
        }
    }

    /// `LDR SP, ..`: the loaded value is not checked against the limit (`IMPLEMENTATION DEFINED`,
    /// [DDI0553 rB.z §B3.21 p.116, RBRLT]; fp-and-stack-limit.md "Decisions"). The MSR to SP is a core helper, not
    /// code of the front-end.
    pub(super) fn set_sp_loaded(&mut self, v: Val) {
        let v = self.and_imm(v, !3);
        self.put(StateReg::Gpr(Gpr::SP), v);
    }

    /// Checks `value`, the new SP, against the active stack limit (`RSPCheck` [DDI0553 rB.z §E2.1.356
    /// p.2067]): with [`Config::stack_limits`] set, a compare against `Splim` and a not-taken branch over a
    /// [`Helper::StackCheck`] call, which raises STKOF (nothing written, nothing accessed) unless the
    /// limit is ignored. Without it no code: all limits are 0. The check must be emitted before the
    /// instruction's first access and state write.
    pub(super) fn sp_limit_check(&mut self, value: Val) -> SpChecked {
        if self.cfg.stack_limits {
            let limit = self.get(StateReg::Splim);
            let above = self.cmp(CmpOp::GeUnsigned, value, limit);
            let skip = self.skip_if(above);
            self.call(Helper::StackCheck, &[value]);
            self.end_skip(skip);
        }
        SpChecked(())
    }

    /// The check of a writeback form with base `rn`, moving it from `old` to `new`: the lower of the two,
    /// so that every access lies at or above the checked value (fp-and-stack-limit.md "Stack limits"). Only SP is
    /// checked.
    pub(super) fn writeback_check(&mut self, rn: Gpr, old: Val, new: Val) -> SpChecked {
        if rn != Gpr::SP || !self.cfg.stack_limits {
            return SpChecked(());
        }
        let new = self.and_imm(new, !3);
        let moves_down = self.cmp(CmpOp::LtUnsigned, new, old);
        let lower = self.select(moves_down, new, old);
        self.sp_limit_check(lower)
    }

    /// Records the target of an indirect branch.
    pub(super) fn branch_to(&mut self, target: Val) {
        if self.written.is_none() {
            self.target = Some(target);
        } else {
            self.put(StateReg::Gpr(Gpr::PC), target);
            self.target_in_state = true;
        }
    }

    /// The target recorded by [`Emit::branch_to`] in this instruction (read back from the PC state field if
    /// it was written inside a region, which must be closed by now).
    pub(super) fn take_target(&mut self) -> Option<Val> {
        if std::mem::take(&mut self.target_in_state) {
            return Some(self.get(StateReg::Gpr(Gpr::PC)));
        }
        self.target.take()
    }

    pub(super) fn c32(&mut self, x: u32) -> Val {
        self.b.constant(Ty::I32, u64::from(x))
    }

    pub(super) fn c(&mut self, ty: Ty, x: u64) -> Val {
        self.b.constant(ty, x)
    }

    pub(super) fn bin(&mut self, op: BinOp, a: Val, b: Val) -> Val {
        self.b.bin(op, a, b)
    }

    /// `a op imm` with `imm` of `a`'s type.
    pub(super) fn bin_imm(&mut self, op: BinOp, a: Val, imm: u64) -> Val {
        let k = self.b.constant(a.ty(), imm & a.ty().mask());
        self.b.bin(op, a, k)
    }

    pub(super) fn and_imm(&mut self, a: Val, imm: u32) -> Val {
        self.bin_imm(BinOp::And, a, u64::from(imm))
    }

    pub(super) fn un(&mut self, op: UnOp, a: Val) -> Val {
        self.b.un(op, a)
    }

    pub(super) fn convert(&mut self, op: UnOp, ty: Ty, a: Val) -> Val {
        self.b.convert(op, ty, a)
    }

    pub(super) fn cmp(&mut self, op: CmpOp, a: Val, b: Val) -> Val {
        self.b.cmp(op, a, b)
    }

    pub(super) fn cmp_imm(&mut self, op: CmpOp, a: Val, imm: u64) -> Val {
        let k = self.b.constant(a.ty(), imm);
        self.b.cmp(op, a, k)
    }

    pub(super) fn select(&mut self, c: Val, t: Val, f: Val) -> Val {
        self.b.select(c, t, f)
    }

    pub(super) fn add_carry(&mut self, a: Val, b: Val, cin: Val) -> (Val, Val, Val) {
        self.b.add_carry(a, b, cin)
    }

    pub(super) fn sub_borrow(&mut self, a: Val, b: Val, bin: Val) -> (Val, Val, Val) {
        self.b.sub_borrow(a, b, bin)
    }

    pub(super) fn not(&mut self, a: Val) -> Val {
        self.b.un(UnOp::Not, a)
    }

    /// Bit `n` of `a` as `I1`.
    pub(super) fn bit(&mut self, a: Val, n: u32) -> Val {
        let shifted = if n == 0 {
            a
        } else {
            self.bin_imm(BinOp::LShr, a, u64::from(n))
        };
        self.convert(UnOp::Truncate, Ty::I1, shifted)
    }

    /// A load; `kind` is the access kind and the unprivileged flag (`LDRT` and its kin), as `Builder::load`.
    pub(super) fn load(
        &mut self,
        addr: Val,
        size: Size,
        signed: bool,
        kind: (AccessKind, bool),
    ) -> Val {
        if signed {
            self.b.load_signed(Ty::I32, addr, size, kind)
        } else {
            self.b.load(Ty::I32, addr, size, kind)
        }
    }

    /// A store; `kind` as for [`Emit::load`] (`STRT` and its kin set the flag).
    pub(super) fn store(&mut self, addr: Val, v: Val, size: Size, kind: (AccessKind, bool)) {
        self.b.store(addr, v, size, kind);
    }

    /// The translation configuration.
    pub(super) const fn config(&self) -> Config {
        self.cfg
    }

    /// Calls `h`; a state-writing helper invalidates the cache.
    pub(super) fn call(&mut self, h: Helper, args: &[Val]) {
        self.b.call(h.id(), args);
        self.after_helper(h);
    }

    pub(super) fn call_ret(&mut self, h: Helper, args: &[Val]) -> Val {
        let v = self.b.call_ret(Ty::I32, h.id(), args);
        self.after_helper(h);
        v
    }

    /// Calls `h`, which returns an `I64`.
    pub(super) fn call_wide(&mut self, h: Helper, args: &[Val]) -> Val {
        let v = self.b.call_ret(Ty::I64, h.id(), args);
        self.after_helper(h);
        v
    }

    /// The FP check of an FP instruction (fp-and-stack-limit.md "First FP instruction of a block"): `fp_ready` tested, [`Helper::FpCheck`]
    /// called if it is 0. Emitted only where no earlier check of the block dominates; an `Execute` check counts
    /// for the later FP instructions (everything that can clear `fp_ready` ends the block first), a `CpOnly`
    /// one does not (it leaves `fp_ready` as it is, and the instruction traps).
    pub(super) fn fp_check(&mut self, kind: FpCheckKind) {
        if self.fp_checked {
            return;
        }
        let ready = self.get(StateReg::FpReady);
        let ready = self.cmp_imm(CmpOp::Ne, ready, 0);
        let skip = self.skip_if(ready);
        let arg = self.c(Ty::I32, kind.arg());
        self.call(Helper::FpCheck, &[arg]);
        self.end_skip(skip);
        self.fp_checked = kind == FpCheckKind::Execute;
    }

    fn after_helper(&mut self, h: Helper) {
        if h.writes_state() {
            self.cache = [None; REGS];
            if let Some(written) = self.written.as_mut() {
                *written = ALL_WRITTEN;
            }
        }
    }

    /// Opens a region skipped when `cond` is 1.
    pub(super) fn skip_if(&mut self, cond: Val) -> Skip {
        let label = self.b.label();
        self.b.branch_if(cond, label);
        Skip {
            label,
            saved: self.cache,
            outer: self.written.replace(0),
            fp_checked: self.fp_checked,
        }
    }

    /// Closes the innermost region (opened by [`Emit::skip_if`]).
    #[expect(
        clippy::needless_pass_by_value,
        reason = "the region token is consumed so that a region cannot be closed twice"
    )]
    pub(super) fn end_skip(&mut self, skip: Skip) {
        let Skip {
            label,
            saved,
            outer,
            fp_checked,
        } = skip;
        self.b.bind(label);
        let written = std::mem::replace(&mut self.written, outer).unwrap_or(ALL_WRITTEN);
        self.cache = saved;
        self.fp_checked = fp_checked;
        for (i, entry) in self.cache.iter_mut().enumerate() {
            if written & 1 << i != 0 {
                *entry = None;
            }
        }
        if let Some(outer) = self.written.as_mut() {
            *outer |= written;
        }
    }

    /// Raises `trap` at the current instruction ([`Helper::Trap`], for traps on run-time conditions).
    pub(super) fn trap(&mut self, trap: Trap) {
        let id = self.c32(u32::from(trap.id().0));
        self.call(Helper::Trap, &[id]);
    }

    /// Raises `UsageFault` UNALIGNED when `addr` is not a multiple of `size` (alignment checks).
    pub(super) fn check_aligned(&mut self, addr: Val, size: Size) {
        if size == Size::Byte {
            return;
        }
        let low = self.and_imm(addr, size.bytes() - 1);
        let aligned = self.cmp_imm(CmpOp::Eq, low, 0);
        let skip = self.skip_if(aligned);
        self.trap(Trap::Usage(UsageFault::Unaligned));
        self.end_skip(skip);
    }
}
