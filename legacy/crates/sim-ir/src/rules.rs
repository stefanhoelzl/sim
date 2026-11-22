//! The IR rules (crates/sim-ir/README.md), checked by the [`Builder`](crate::Builder) as each op is appended
//! (one match on the op kind, constant time per value and label it names):
//! - The first op is `InstrStart` at `entry_pc`; no `InstrStart` lies inside a conditional region (between a
//!   `BranchIf` and its still-unbound label).
//! - SSA: every value is defined exactly once, before its uses, and is used only where its definition
//!   dominates: a value defined after a `BranchIf` to label `L` is not visible from `L` on. Conditional regions
//!   may overlap.
//! - Types: see [`Op`]; `F32`/`F64` are reserved; a value is used with its definition's type; a register is
//!   accessed with one type per block.
//! - Labels: branches go forward only; each label is bound at most once and every branch target is bound.
//! - Value and label indices stay below [`MAX_INDEX`].

use crate::RegId;
use crate::op::{BinOp, Op, Terminator, UnOp};
use crate::types::{LabelId, Ty, Val};
use sim_types::{Size, scratch};

/// Value and label indices of a block are below this bound. A front end's blocks have far fewer; the bound
/// limits the check tables of a replayed block with forged sparse indices.
pub const MAX_INDEX: u32 = 1 << 17;

/// A violated rule. `at` is the op index; the terminator has index `ops.len()`.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VerifyError {
    /// The block does not start with `InstrStart { pc: entry_pc, .. }`.
    #[error("block must start with InstrStart at its entry pc")]
    NoEntryInstrStart,
    /// `InstrStart` inside a conditional region.
    #[error("op {at}: InstrStart inside a conditional region")]
    InstrStartInConditional {
        /// Op index.
        at: usize,
    },
    /// A value is defined twice.
    #[error("op {at}: {val:?} defined twice")]
    Redefined {
        /// Op index.
        at: usize,
        /// The value.
        val: Val,
    },
    /// A value is used where no definition is visible.
    #[error("op {at}: {val:?} used before its definition or outside the region that defines it")]
    Undefined {
        /// Op index.
        at: usize,
        /// The value.
        val: Val,
    },
    /// A value has a reserved type.
    #[error("op {at}: {val:?} has a reserved type")]
    ReservedType {
        /// Op index.
        at: usize,
        /// The value.
        val: Val,
    },
    /// A register is accessed with two different types.
    #[error("op {at}: register {reg:?} accessed with a different type")]
    RegType {
        /// Op index.
        at: usize,
        /// The register.
        reg: RegId,
    },
    /// An operand or result type is invalid for the operation.
    #[error("op {at}: {what}")]
    Type {
        /// Op index.
        at: usize,
        /// The violated rule.
        what: &'static str,
    },
    /// A branch to a label that is already bound.
    #[error("op {at}: branch to {label:?} is not forward")]
    BackwardBranch {
        /// Op index.
        at: usize,
        /// The label.
        label: LabelId,
    },
    /// A label is bound twice.
    #[error("op {at}: {label:?} defined twice")]
    LabelRedefined {
        /// Op index.
        at: usize,
        /// The label.
        label: LabelId,
    },
    /// A branch target is never bound.
    #[error("{label:?} is a branch target but never defined")]
    LabelUndefined {
        /// The label.
        label: LabelId,
    },
    /// A label passed to [`Builder::branch_if`](crate::Builder::branch_if) or
    /// [`Builder::bind`](crate::Builder::bind) that the builder did not allocate.
    #[error("op {at}: {label:?} was not allocated by this builder")]
    UnknownLabel {
        /// Op index.
        at: usize,
        /// The label.
        label: LabelId,
    },
    /// A value or label index of [`MAX_INDEX`] or more.
    #[error("op {at}: value or label index {index} is out of range")]
    IndexLimit {
        /// Op index.
        at: usize,
        /// The index.
        index: u32,
    },
}

/// Per value slot: the type it was defined with (kept after it became invisible) and whether its definition
/// is visible at the current position.
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    ty: Option<Ty>,
    visible: bool,
}

/// Per label: the position of its first branch and whether it is bound.
#[derive(Clone, Copy, Debug, Default)]
struct LabelState {
    first_branch: Option<usize>,
    bound: bool,
}

/// The check state of a block under construction: what the ops appended so far define. `at` is the position
/// of the op being checked. The tables are scratch: the builder keeps them per thread between blocks.
#[derive(Clone, Debug, Default)]
pub(crate) struct Rules {
    entry_pc: u32,
    slots: Vec<Slot>,
    /// (slot, position) of the values defined inside an open conditional region, in program order: binding a
    /// label hides those defined after its first branch (values defined outside every region stay visible).
    scoped: Vec<(usize, usize)>,
    labels: Vec<LabelState>,
    /// Labels branched to and not yet bound.
    open: usize,
    /// Per register: the type of its accesses.
    regs: Vec<Option<Ty>>,
}

const fn check(ok: bool, at: usize, what: &'static str) -> Result<(), VerifyError> {
    if ok {
        Ok(())
    } else {
        Err(VerifyError::Type { at, what })
    }
}

fn same(a: Val, b: Val) -> bool {
    a.ty() == b.ty()
}

impl Rules {
    /// Starts the rules of a block at `entry_pc`; the tables must be empty (new or [`Rules::recycle`]d).
    pub(crate) const fn start(&mut self, entry_pc: u32) {
        self.entry_pc = entry_pc;
    }

    /// Empties the tables for the next block, keeping their (bounded) capacity.
    pub(crate) fn recycle(&mut self) {
        scratch::recycle(&mut self.slots);
        scratch::recycle(&mut self.scoped);
        scratch::recycle(&mut self.labels);
        scratch::recycle(&mut self.regs);
        self.open = 0;
    }

    /// Allocates the next label, while its index stays below [`MAX_INDEX`] (`at`: the position of the next op).
    pub(crate) fn new_label(&mut self, at: usize) -> Result<LabelId, VerifyError> {
        let index = u32::try_from(self.labels.len()).unwrap_or(MAX_INDEX);
        if index >= MAX_INDEX {
            return Err(VerifyError::IndexLimit { at, index });
        }
        self.labels.push(LabelState::default());
        Ok(LabelId(index))
    }

    /// Makes the labels of a replayed op known (they were allocated by the builder of the block it comes from).
    pub(crate) fn declare_labels(&mut self, at: usize, op: &Op) -> Result<(), VerifyError> {
        if let Op::Label(label) | Op::BranchIf(_, label) = op {
            if label.0 >= MAX_INDEX {
                return Err(VerifyError::IndexLimit { at, index: label.0 });
            }
            let n = label.0 as usize + 1;
            if self.labels.len() < n {
                self.labels.resize(n, LabelState::default());
            }
        }
        Ok(())
    }

    /// Checks `op` as op `at` of the block, `at` > 0 unless `op` is an `InstrStart` (the builder rejects any
    /// other first op). For replay; the builder's typed methods call the check of their op kind directly.
    pub(crate) fn op(&mut self, at: usize, op: &Op) -> Result<(), VerifyError> {
        match op {
            Op::InstrStart { pc, .. } => self.instr(at, *pc),
            Op::GetReg(d, reg) => self.get_reg(at, *d, *reg),
            Op::SetReg(reg, v) => self.set_reg(at, *reg, *v),
            Op::Const(d, c) => self.constant(at, *d, *c),
            Op::Bin(d, o, a, b) => self.bin(at, *o, *d, [*a, *b]),
            Op::Un(d, o, a) => self.un(at, *o, *d, *a),
            Op::Cmp(d, _, a, b) => self.cmp(at, *d, [*a, *b]),
            Op::Select(d, c, a, b) => self.select(at, *d, [*c, *a, *b]),
            Op::AddCarry {
                res,
                carry: c,
                overflow: o,
                a,
                b,
                carry_in: cin,
            }
            | Op::SubBorrow {
                res,
                borrow: c,
                overflow: o,
                a,
                b,
                borrow_in: cin,
            } => self.carry(at, [*res, *a, *b, *cin], [*c, *o]),
            Op::Load {
                dst, addr, size, ..
            } => self.load(at, *dst, *addr, *size),
            Op::Store {
                addr, val, size, ..
            } => self.store(at, *addr, *val, *size),
            Op::Helper { dst, args, .. } => self.helper(at, *dst, args),
            Op::Label(label) => self.bind(at, *label),
            Op::BranchIf(c, label) => self.branch_if(at, *c, *label),
        }
    }

    // The check of each op kind, in the order operands, labels, types, register, results. `at` > 0 (the first
    // op is an `InstrStart`, checked by `instr`).

    /// `InstrStart { pc, .. }`.
    pub(crate) fn instr(&self, at: usize, pc: u32) -> Result<(), VerifyError> {
        if at == 0 && pc != self.entry_pc {
            Err(VerifyError::NoEntryInstrStart)
        } else if self.open > 0 {
            Err(VerifyError::InstrStartInConditional { at })
        } else {
            Ok(())
        }
    }

    /// `GetReg(d, reg)`.
    pub(crate) fn get_reg(&mut self, at: usize, d: Val, reg: RegId) -> Result<(), VerifyError> {
        self.reg(at, reg, d).and_then(|()| self.def(at, d))
    }

    /// `SetReg(reg, v)`.
    pub(crate) fn set_reg(&mut self, at: usize, reg: RegId, v: Val) -> Result<(), VerifyError> {
        self.use_(at, v).and_then(|()| self.reg(at, reg, v))
    }

    /// `Const(d, c)`.
    pub(crate) fn constant(&mut self, at: usize, d: Val, c: u64) -> Result<(), VerifyError> {
        let fits = c & !d.ty().mask() == 0;
        check(fits, at, "constant does not fit its type").and_then(|()| self.def(at, d))
    }

    /// `Bin(d, op, a, b)`.
    pub(crate) fn bin(
        &mut self,
        at: usize,
        op: BinOp,
        d: Val,
        [a, b]: [Val; 2],
    ) -> Result<(), VerifyError> {
        self.uses(at, &[a, b])
            .and_then(|()| bin_types(at, op, d, a, b))
            .and_then(|()| self.def(at, d))
    }

    /// `Un(d, op, a)`.
    pub(crate) fn un(&mut self, at: usize, op: UnOp, d: Val, a: Val) -> Result<(), VerifyError> {
        self.use_(at, a)
            .and_then(|()| un_types(at, op, d, a))
            .and_then(|()| self.def(at, d))
    }

    /// `Cmp(d, _, a, b)`.
    pub(crate) fn cmp(&mut self, at: usize, d: Val, [a, b]: [Val; 2]) -> Result<(), VerifyError> {
        self.uses(at, &[a, b])
            .and_then(|()| check(same(a, b), at, "operand types differ"))
            .and_then(|()| check(d.ty() == Ty::I1, at, "comparison result must be I1"))
            .and_then(|()| self.def(at, d))
    }

    /// `Select(d, c, a, b)`.
    pub(crate) fn select(
        &mut self,
        at: usize,
        d: Val,
        [c, a, b]: [Val; 3],
    ) -> Result<(), VerifyError> {
        self.uses(at, &[c, a, b])
            .and_then(|()| check(c.ty() == Ty::I1, at, "select condition must be I1"))
            .and_then(|()| {
                let ok = same(d, a) && same(a, b);
                check(ok, at, "operand and result types differ")
            })
            .and_then(|()| self.def(at, d))
    }

    /// `AddCarry` / `SubBorrow` with `[res, a, b, carry/borrow in]` and the flags `[carry/borrow out, overflow]`.
    pub(crate) fn carry(
        &mut self,
        at: usize,
        [res, a, b, cin]: [Val; 4],
        [c, o]: [Option<Val>; 2],
    ) -> Result<(), VerifyError> {
        self.uses(at, &[a, b, cin])
            .and_then(|()| carry_types(at, [res, a, b], [Some(cin), c, o]))
            .and_then(|()| self.def(at, res))
            .and_then(|()| c.map_or(Ok(()), |c| self.def(at, c)))
            .and_then(|()| o.map_or(Ok(()), |o| self.def(at, o)))
    }

    /// `Load { dst, addr, size, .. }`.
    pub(crate) fn load(
        &mut self,
        at: usize,
        dst: Val,
        addr: Val,
        size: Size,
    ) -> Result<(), VerifyError> {
        self.use_(at, addr)
            .and_then(|()| access_types(at, addr, dst, size))
            .and_then(|()| self.def(at, dst))
    }

    /// `Store { addr, val, size, .. }`.
    pub(crate) fn store(
        &self,
        at: usize,
        addr: Val,
        val: Val,
        size: Size,
    ) -> Result<(), VerifyError> {
        self.uses(at, &[addr, val])
            .and_then(|()| access_types(at, addr, val, size))
    }

    /// `Helper { dst, args, .. }`.
    pub(crate) fn helper(
        &mut self,
        at: usize,
        dst: Option<Val>,
        args: &[Val],
    ) -> Result<(), VerifyError> {
        self.uses(at, args)
            .and_then(|()| dst.map_or(Ok(()), |d| self.def(at, d)))
    }

    /// `BranchIf(c, label)`.
    pub(crate) fn branch_if(
        &mut self,
        at: usize,
        c: Val,
        label: LabelId,
    ) -> Result<(), VerifyError> {
        self.use_(at, c)
            .and_then(|()| self.branch(at, label))
            .and_then(|()| check(c.ty() == Ty::I1, at, "branch condition must be I1"))
    }

    /// Checks the terminator `t` of the block made of the `len` ops checked so far.
    pub(crate) fn finish(&self, len: usize, t: &Terminator) -> Result<(), VerifyError> {
        if len == 0 {
            return Err(VerifyError::NoEntryInstrStart);
        }
        if self.open > 0
            && let Some(i) = self
                .labels
                .iter()
                .position(|s| s.first_branch.is_some() && !s.bound)
        {
            return Err(VerifyError::LabelUndefined {
                label: LabelId(i.try_into().unwrap_or(u32::MAX)),
            });
        }
        let Some(v) = t.used() else {
            return Ok(());
        };
        let want = if matches!(t, Terminator::Indirect(_)) {
            Ty::I32
        } else {
            Ty::I1
        };
        self.use_(len, v).and_then(|()| {
            let what = "branch condition must be I1, indirect target I32";
            check(v.ty() == want, len, what)
        })
    }

    fn use_(&self, at: usize, val: Val) -> Result<(), VerifyError> {
        match self.slots.get(val.slot()) {
            Some(s) if s.visible => check(
                s.ty == Some(val.ty()),
                at,
                "value used with a type other than its definition's",
            ),
            _ => Err(VerifyError::Undefined { at, val }),
        }
    }

    fn uses(&self, at: usize, vals: &[Val]) -> Result<(), VerifyError> {
        vals.iter().try_for_each(|v| self.use_(at, *v))
    }

    fn def(&mut self, at: usize, val: Val) -> Result<(), VerifyError> {
        let slot = val.slot();
        if self.slots.get(slot).is_some_and(|s| s.ty.is_some()) {
            return Err(VerifyError::Redefined { at, val });
        }
        if val.index() >= MAX_INDEX {
            return Err(VerifyError::IndexLimit {
                at,
                index: val.index(),
            });
        }
        if !val.ty().is_int() {
            return Err(VerifyError::ReservedType { at, val });
        }
        let defined = Slot {
            ty: Some(val.ty()),
            visible: true,
        };
        if let Some(s) = self.slots.get_mut(slot) {
            *s = defined;
        } else {
            // The builder's own values come in index order (`slot` = the table length); replayed ones may skip.
            if slot > self.slots.len() {
                self.slots.resize(slot, Slot::default());
            }
            self.slots.push(defined);
        }
        if self.open > 0 {
            self.scoped.push((slot, at));
        }
        Ok(())
    }

    fn label(&mut self, at: usize, label: LabelId) -> Result<&mut LabelState, VerifyError> {
        self.labels
            .get_mut(label.0 as usize)
            .ok_or(VerifyError::UnknownLabel { at, label })
    }

    fn branch(&mut self, at: usize, label: LabelId) -> Result<(), VerifyError> {
        let s = self.label(at, label)?;
        if s.bound {
            return Err(VerifyError::BackwardBranch { at, label });
        }
        if s.first_branch.is_none() {
            s.first_branch = Some(at);
            self.open += 1;
        }
        Ok(())
    }

    /// `Label(label)`.
    pub(crate) fn bind(&mut self, at: usize, label: LabelId) -> Result<(), VerifyError> {
        let s = self.label(at, label)?;
        if s.bound {
            return Err(VerifyError::LabelRedefined { at, label });
        }
        s.bound = true;
        if let Some(branch) = s.first_branch {
            self.open -= 1;
            // Values defined after the branch do not dominate its label nor anything after it.
            while let Some(&(slot, _)) = self.scoped.last().filter(|(_, pos)| *pos > branch) {
                self.slots[slot].visible = false;
                self.scoped.pop();
            }
        }
        Ok(())
    }

    fn reg(&mut self, at: usize, reg: RegId, v: Val) -> Result<(), VerifyError> {
        let i = usize::from(reg.0);
        if self.regs.len() <= i {
            self.regs.resize(i + 1, None);
        }
        let ty = *self.regs[i].get_or_insert(v.ty());
        if ty == v.ty() {
            Ok(())
        } else {
            Err(VerifyError::RegType { at, reg })
        }
    }
}

fn bin_types(at: usize, op: BinOp, d: Val, a: Val, b: Val) -> Result<(), VerifyError> {
    check(
        same(d, a) && same(a, b),
        at,
        "operand and result types differ",
    )?;
    let logical = matches!(op, BinOp::And | BinOp::Or | BinOp::Xor);
    check(
        logical || d.ty() != Ty::I1,
        at,
        "only And, Or, Xor operate on I1",
    )
}

/// `AddCarry` / `SubBorrow`: `[res, a, b]` and the flags `[carry/borrow in, carry/borrow out, overflow]`.
fn carry_types(
    at: usize,
    [res, a, b]: [Val; 3],
    flags: [Option<Val>; 3],
) -> Result<(), VerifyError> {
    check(
        same(res, a) && same(a, b),
        at,
        "operand and result types differ",
    )?;
    check(res.ty() != Ty::I1, at, "carry arithmetic needs I8..I64")?;
    let flags_i1 = flags.iter().flatten().all(|f| f.ty() == Ty::I1);
    check(flags_i1, at, "carry in/out and overflow must be I1")
}

/// A memory access: an I32 address and a value at least as wide as the access.
fn access_types(at: usize, addr: Val, v: Val, size: Size) -> Result<(), VerifyError> {
    check(addr.ty() == Ty::I32, at, "address must be I32")?;
    check(
        v.ty().bits() >= size.bits(),
        at,
        "value narrower than the access size",
    )
}

fn un_types(at: usize, op: UnOp, d: Val, a: Val) -> Result<(), VerifyError> {
    let (from, to) = (a.ty().bits(), d.ty().bits());
    match op {
        UnOp::ZeroExtend | UnOp::SignExtend => check(to > from, at, "extension must widen"),
        UnOp::Truncate => check(to < from, at, "truncation must narrow"),
        _ => {
            check(same(d, a), at, "operand and result types differ")?;
            check(op == UnOp::Not || from > 1, at, "only Not operates on I1")?;
            match op {
                UnOp::ByteSwap => check(from >= 16, at, "byte swap needs I16, I32 or I64"),
                UnOp::SatSigned(n) => check(
                    (1..=from).contains(&u32::from(n)),
                    at,
                    "saturation width out of range",
                ),
                UnOp::SatUnsigned(n) => {
                    check(u32::from(n) < from, at, "saturation width out of range")
                }
                _ => Ok(()),
            }
        }
    }
}
