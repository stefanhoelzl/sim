//! Random well-formed blocks for property tests: raw random tuples
//! are interpreted through the [`Builder`] so that every generated block is well-formed (operands
//! are picked from the visible values of the right type; conditional regions close before the next
//! instruction). A [`Space`] says what the blocks may reference: the test machine's registers, cost
//! classes, memory map and special helpers.
#![expect(
    clippy::cast_possible_truncation,
    reason = "seeds are reduced modulo small bounds before casting"
)]
#![expect(
    clippy::many_single_char_names,
    reason = "raw seeds are x, y, z; operands a, b, c like in the IR formulas"
)]

use proptest::prelude::*;

use sim_ir::testgen::{forged_val, mix};
use sim_ir::{
    AccessKind, BinOp, Block, Builder, CmpOp, DivByZero, DivOverflow, DivSemantics, HelperId,
    LabelId, MAX_INDEX, Op, RegId, Size, Terminator, TrapId, Ty, UnOp, Val, VerifyError, WaitKind,
};

/// One raw edit of an op sequence: (kind, two seeds).
pub(crate) type Edit = (u8, u64, u64);

/// One raw op: (kind, three seeds).
pub(crate) type Raw = (u8, u64, u64, u64);

/// The raw data of one block: the raw ops of each instruction, plus a raw terminator.
pub(crate) type Program = (Vec<Vec<Raw>>, (u8, u64));

/// What generated blocks may reference.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Space {
    /// Entry PC; instruction `i` is at `entry + 2 * i`.
    pub(crate) entry: u32,
    /// The type of register `RegId(i)` (blocks use exactly these registers).
    pub(crate) reg_types: &'static [Ty],
    /// Instruction cycles `1 ..= max_cycles` are used.
    pub(crate) max_cycles: u16,
    /// Address patterns `(base, offset mask)`: an access address is `base + (seed & mask)`, as a constant
    /// or computed at run time, or any 32-bit value. List a pattern twice to make it more frequent.
    pub(crate) addresses: &'static [(u32, u32)],
    /// Helpers the test environment treats specially (faulting, exit-requesting), each called with
    /// probability 1/16; the other calls go to `HelperId(0 .. 4)`.
    pub(crate) special_helpers: &'static [HelperId],
    /// At most this many instructions per block and ops per instruction.
    pub(crate) max_instrs: usize,
    /// At most this many raw ops per instruction.
    pub(crate) max_ops: usize,
}

impl Space {
    /// Random programs for [`Space::build`].
    pub(crate) fn program(&self) -> impl Strategy<Value = Program> + use<> {
        let instr = prop::collection::vec(any::<Raw>(), 1..=self.max_ops);
        (
            prop::collection::vec(instr, 1..=self.max_instrs),
            any::<(u8, u64)>(),
        )
    }

    /// Builds a block from raw random data.
    ///
    /// # Errors
    /// None for programs of [`Space::program`]: generated blocks are well-formed (the result is
    /// the builder's, so a generator bug shows up as a test failure).
    pub(crate) fn build(&self, (instrs, (k, x)): &Program) -> Result<Block, VerifyError> {
        let (k, x) = (*k, *x);
        let mut g = Gen {
            space: self,
            b: Builder::new(self.entry),
            pool: Vec::new(),
            regions: Vec::new(),
        };
        for (i, ops) in instrs.iter().enumerate() {
            let cycles = (mix(x ^ i as u64) % u64::from(self.max_cycles)) as u16 + 1;
            g.b.instr(self.entry + 2 * i as u32, cycles);
            for op in ops {
                g.op(*op);
            }
            while !g.regions.is_empty() {
                g.close_region();
            }
        }
        let exit = match k % 5 {
            0 => Terminator::Jump(x as u32),
            1 => Terminator::Branch {
                cond: g.pick(Ty::I1, x),
                taken: 0x200,
                not_taken: 0x300,
            },
            2 => Terminator::Indirect(g.pick(Ty::I32, x)),
            3 => Terminator::Trap(TrapId((x % 8) as u16)),
            _ => Terminator::Wait(WaitKind(1)),
        };
        g.b.finish(exit)
    }
}

/// Random edits for [`edited`].
pub(crate) fn edits() -> impl Strategy<Value = Vec<Edit>> {
    prop::collection::vec(any::<Edit>(), 1..=3)
}

/// The ops and the terminator of `block` after `edits`: a raw op sequence for [`Block::replay`] that may break
/// any IR rule. An edit drops, duplicates, swaps or inserts an op, or replaces a value (by an arbitrary index
/// and type, rarely a forged index of at least [`MAX_INDEX`]), a label or the terminator's operand. Instruction
/// starts, the types of register accesses, cycles and helpers stay as they are, so an accepted sequence
/// of a [`Space::build`] block runs in the space's test machine.
#[must_use]
pub(crate) fn edited(block: &Block, edits: &[Edit]) -> (Vec<Op>, Terminator) {
    let mut e = Editor::new(block);
    for &edit in edits {
        e.edit(edit);
    }
    (e.ops, e.exit)
}

/// An op sequence under random edits; `vals` and `labels` bound the indices of the original block.
struct Editor {
    ops: Vec<Op>,
    exit: Terminator,
    vals: u32,
    labels: u32,
}

impl Editor {
    fn new(block: &Block) -> Self {
        let (mut vals, mut labels) = (0, 0);
        for op in block.ops() {
            op.for_each_def(|v| vals = vals.max(v.index() + 1));
            if let Op::Label(l) | Op::BranchIf(_, l) = op {
                labels = labels.max(l.0 + 1);
            }
        }
        Self {
            ops: block.ops().to_vec(),
            exit: block.exit(),
            vals,
            labels,
        }
    }

    fn starts(&self, at: usize) -> bool {
        matches!(self.ops.get(at), Some(Op::InstrStart { .. }))
    }

    /// A value replacing `old`: an index around the block's (rarely a forged one), of `old`'s type if `keep_ty`
    /// and mostly otherwise.
    fn raw(&self, old: Val, keep_ty: bool, x: u64) -> Val {
        let index = if x.is_multiple_of(61) {
            MAX_INDEX + (x >> 8) as u32 % 2
        } else {
            (x >> 8) as u32 % (self.vals + 2)
        };
        let ty = if keep_ty || !x.is_multiple_of(4) {
            old.ty()
        } else {
            choose(&ANY, x >> 40)
        };
        forged_val(index, ty)
    }

    fn edit(&mut self, (k, x, y): Edit) {
        let at = (x % self.ops.len() as u64) as usize;
        match k % 7 {
            0 if !self.starts(at) => {
                self.ops.remove(at);
            }
            1 if !self.starts(at) => self.ops.insert(at, self.ops[at].clone()),
            2 if !self.starts(at) && at + 1 < self.ops.len() && !self.starts(at + 1) => {
                self.ops.swap(at, at + 1);
            }
            3 => self.value(at, y),
            4 => self.label(at, y),
            5 => {
                let v = self.raw(forged_val(0, choose(&ALL, y >> 4)), false, y);
                let fits = if y.is_multiple_of(3) {
                    u64::MAX
                } else {
                    v.ty().mask()
                };
                self.ops.insert(at, Op::Const(v, mix(y) & fits));
            }
            6 => self.exit(y),
            _ => {}
        }
    }

    /// Replaces a value of op `at` (registers keep their types).
    fn value(&mut self, at: usize, y: u64) {
        let keep_ty = matches!(self.ops[at], Op::GetReg(..) | Op::SetReg(..));
        let mut op = self.ops[at].clone();
        if let Some(v) = vals_mut(&mut op).into_iter().nth((y % 4) as usize) {
            *v = self.raw(*v, keep_ty, y);
        }
        self.ops[at] = op;
    }

    /// Replaces the label of op `at`, if it has one.
    fn label(&mut self, at: usize, y: u64) {
        let forged = y.is_multiple_of(61);
        let id = if forged {
            MAX_INDEX
        } else {
            (y % u64::from(self.labels + 2)) as u32
        };
        if let Op::Label(l) | Op::BranchIf(_, l) = &mut self.ops[at] {
            *l = LabelId(id);
        }
    }

    /// Replaces the terminator's operand, or the terminator by an indirect branch.
    fn exit(&mut self, y: u64) {
        self.exit = match self.exit {
            Terminator::Branch {
                cond,
                taken,
                not_taken,
            } => Terminator::Branch {
                cond: self.raw(cond, false, y),
                taken,
                not_taken,
            },
            Terminator::Indirect(v) => Terminator::Indirect(self.raw(v, false, y)),
            _ => Terminator::Indirect(self.raw(forged_val(0, Ty::I32), false, y)),
        };
    }
}

/// The values of `op`, results first.
fn vals_mut(op: &mut Op) -> Vec<&mut Val> {
    match op {
        Op::GetReg(v, _) | Op::SetReg(_, v) | Op::Const(v, _) | Op::BranchIf(v, _) => vec![v],
        Op::Un(d, _, a)
        | Op::Load {
            dst: d, addr: a, ..
        }
        | Op::Store {
            addr: d, val: a, ..
        } => vec![d, a],
        Op::Bin(d, _, a, b) | Op::Cmp(d, _, a, b) => vec![d, a, b],
        Op::Select(d, c, a, b) => vec![d, c, a, b],
        Op::AddCarry {
            res,
            carry: c,
            overflow: o,
            a,
            b,
            carry_in: i,
        }
        | Op::SubBorrow {
            res,
            borrow: c,
            overflow: o,
            a,
            b,
            borrow_in: i,
        } => [res, a, b, i]
            .into_iter()
            .chain(c.as_mut())
            .chain(o.as_mut())
            .collect(),
        Op::Helper { dst, args, .. } => dst.iter_mut().chain(args.iter_mut()).collect(),
        Op::InstrStart { .. } | Op::Label(_) => Vec::new(),
    }
}

const ALL: [Ty; 5] = [Ty::I1, Ty::I8, Ty::I16, Ty::I32, Ty::I64];
/// Every type, the reserved ones included.
const ANY: [Ty; 7] = [Ty::I1, Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::F32, Ty::F64];
const WIDE: [Ty; 4] = [Ty::I8, Ty::I16, Ty::I32, Ty::I64];
const DIV: [DivSemantics; 2] = [
    DivSemantics {
        by_zero: DivByZero::Zero,
        overflow: DivOverflow::Wrap,
    },
    DivSemantics {
        by_zero: DivByZero::AllOnes,
        overflow: DivOverflow::Saturate,
    },
];
const BIN: [BinOp; 25] = [
    BinOp::Add,
    BinOp::Sub,
    BinOp::Mul,
    BinOp::MulHiSigned,
    BinOp::MulHiUnsigned,
    BinOp::MulHiSignedUnsigned,
    BinOp::DivUnsigned(DivByZero::Zero),
    BinOp::DivUnsigned(DivByZero::AllOnes),
    BinOp::DivSigned(DIV[0]),
    BinOp::DivSigned(DIV[1]),
    BinOp::RemUnsigned(DivByZero::Dividend),
    BinOp::RemSigned(DIV[0]),
    BinOp::RemSigned(DIV[1]),
    BinOp::And,
    BinOp::Or,
    BinOp::Xor,
    BinOp::Shl,
    BinOp::LShr,
    BinOp::AShr,
    BinOp::RotR,
    BinOp::RotL,
    BinOp::SatAddSigned,
    BinOp::SatAddUnsigned,
    BinOp::SatSubSigned,
    BinOp::SatSubUnsigned,
];
const CMP: [CmpOp; 10] = [
    CmpOp::Eq,
    CmpOp::Ne,
    CmpOp::LtSigned,
    CmpOp::LeSigned,
    CmpOp::GtSigned,
    CmpOp::GeSigned,
    CmpOp::LtUnsigned,
    CmpOp::LeUnsigned,
    CmpOp::GtUnsigned,
    CmpOp::GeUnsigned,
];
const SIZES: [Size; 3] = [Size::Byte, Size::Half, Size::Word];
const KINDS: [(AccessKind, bool); 4] = [
    (AccessKind::Data, false),
    (AccessKind::Stack, false),
    (AccessKind::VectorFetch, false),
    (AccessKind::Data, true),
];

fn choose<T: Copy>(items: &[T], seed: u64) -> T {
    items[(seed % items.len() as u64) as usize]
}

struct Gen<'a> {
    space: &'a Space,
    b: Builder,
    pool: Vec<Val>,
    regions: Vec<(LabelId, usize)>,
}

impl Gen<'_> {
    /// A visible value of type `ty`, or a fresh constant (small values are frequent: shifts, divisors).
    fn pick(&mut self, ty: Ty, seed: u64) -> Val {
        let cands: Vec<Val> = self.pool.iter().copied().filter(|v| v.ty() == ty).collect();
        if cands.is_empty() || seed.is_multiple_of(5) {
            let value = match seed % 7 {
                0 | 1 => (seed >> 8) % 40,
                2 => ty.mask() >> 1,
                3 => 1 << (ty.bits() - 1),
                4 => ty.mask(),
                _ => mix(seed),
            };
            let c = self.b.constant(ty, value & ty.mask());
            self.pool.push(c);
            c
        } else {
            choose(&cands, seed / 5)
        }
    }

    fn def(&mut self, v: Val) {
        self.pool.push(v);
    }

    /// An access address: any visible or random value, or an address pattern as a constant or as a sum
    /// computed at run time (never a constant, so never specialized).
    fn addr(&mut self, x: u64, y: u64) -> Val {
        let patterns = self.space.addresses;
        let choice = x % (patterns.len() as u64 + 2);
        if choice == 0 {
            return self.pick(Ty::I32, y);
        }
        let (base, mask) = if choice == 1 {
            choose(patterns, y >> 8)
        } else {
            patterns[(choice - 2) as usize]
        };
        let off = u64::from(mask) & y;
        let a = if choice == 1 {
            let base = self.b.constant(Ty::I32, u64::from(base));
            let off = self.b.constant(Ty::I32, off);
            self.b.bin(BinOp::Add, base, off)
        } else {
            self.b
                .constant(Ty::I32, u64::from(base.wrapping_add(off as u32)))
        };
        self.def(a);
        a
    }

    fn op(&mut self, (k, x, y, z): Raw) {
        let regs = self.space.reg_types;
        let reg = RegId((x % regs.len() as u64) as u16);
        let reg_ty = regs[usize::from(reg.0)];
        match k % 21 {
            0 | 14 | 18 => {
                let v = self.b.get_reg(reg_ty, reg);
                self.def(v);
            }
            1 | 19 => {
                let v = self.pick(reg_ty, y);
                self.b.set_reg(reg, v);
            }
            2 => {
                let ty = choose(&ALL, x);
                let v = self.pick(ty, y.wrapping_mul(5));
                self.def(v);
            }
            3 | 20 => self.bin(x, y, z),
            4 => self.un(x, y, z),
            5 => self.convert(x, y, z),
            6 => {
                let ty = choose(&ALL, x);
                let (a, b) = (self.pick(ty, z), self.pick(ty, mix(z)));
                let v = self.b.cmp(choose(&CMP, y), a, b);
                self.def(v);
            }
            7 => {
                let ty = choose(&ALL, x);
                let c = self.pick(Ty::I1, y);
                let (a, b) = (self.pick(ty, z), self.pick(ty, mix(z)));
                let v = self.b.select(c, a, b);
                self.def(v);
            }
            8 | 9 => self.carry(k % 21 == 8, x, y, z),
            10..=13 => self.memory(k % 21, x, y, z),
            15 => self.helper(x, y, z),
            16 => {
                let c = self.pick(Ty::I1, x);
                let l = self.b.label();
                self.b.branch_if(c, l);
                self.regions.push((l, self.pool.len()));
            }
            _ => self.close_region(),
        }
    }

    fn bin(&mut self, x: u64, y: u64, z: u64) {
        let ty = choose(&ALL, x);
        let op = if ty == Ty::I1 {
            choose(&[BinOp::And, BinOp::Or, BinOp::Xor], y)
        } else {
            choose(&BIN, y)
        };
        let (a, b) = (self.pick(ty, z), self.pick(ty, mix(z)));
        let v = self.b.bin(op, a, b);
        self.def(v);
    }

    fn convert(&mut self, x: u64, y: u64, z: u64) {
        let (from, to) = (choose(&ALL, x), choose(&ALL, y));
        let op = match from.bits().cmp(&to.bits()) {
            std::cmp::Ordering::Less => choose(&[UnOp::ZeroExtend, UnOp::SignExtend], z),
            std::cmp::Ordering::Greater => UnOp::Truncate,
            std::cmp::Ordering::Equal => return,
        };
        let a = self.pick(from, z);
        let v = self.b.convert(op, to, a);
        self.def(v);
    }

    fn carry(&mut self, add: bool, x: u64, y: u64, z: u64) {
        let ty = choose(&WIDE, x);
        let (a, b, c) = (
            self.pick(ty, z),
            self.pick(ty, mix(z)),
            self.pick(Ty::I1, y),
        );
        let (r, f1, f2) = if add {
            self.b.add_carry(a, b, c)
        } else {
            self.b.sub_borrow(a, b, c)
        };
        for v in [r, f1, f2] {
            self.def(v);
        }
    }

    /// Types at least as wide as an access of `size`.
    fn wide_for(size: Size) -> Vec<Ty> {
        WIDE.iter()
            .copied()
            .filter(|t| t.bits() >= size.bits())
            .collect()
    }

    fn memory(&mut self, k: u8, x: u64, y: u64, z: u64) {
        let size = choose(&SIZES, y);
        let a = self.addr(x, z);
        let kind = choose(&KINDS, z >> 8);
        if k % 2 == 1 {
            let v = self.pick(choose(&Self::wide_for(size), y >> 4), mix(y));
            self.b.store(a, v, size, kind);
            return;
        }
        let ty = choose(&Self::wide_for(size), z);
        let v = if y.is_multiple_of(2) {
            self.b.load_signed(ty, a, size, kind)
        } else {
            self.b.load(ty, a, size, kind)
        };
        self.def(v);
    }

    fn helper(&mut self, x: u64, y: u64, z: u64) {
        let id = self
            .space
            .special_helpers
            .get((y % 16) as usize)
            .copied()
            .unwrap_or(HelperId((y % 4) as u16));
        let args: Vec<Val> = (0..x % 4)
            .map(|i| self.pick(choose(&ALL, z ^ i), mix(z + i)))
            .collect();
        if x.is_multiple_of(2) {
            self.b.call(id, &args);
        } else {
            let v = self.b.call_ret(choose(&ALL, z), id, &args);
            self.def(v);
        }
    }

    fn un(&mut self, x: u64, y: u64, z: u64) {
        let ty = choose(&ALL, x);
        let w = ty.bits() as u8;
        let op = if ty == Ty::I1 {
            UnOp::Not
        } else {
            let n = (y % u64::from(w)) as u8;
            let ops = [
                UnOp::Not,
                UnOp::Neg,
                UnOp::Clz,
                UnOp::BitReverse,
                UnOp::SatSigned(n + 1),
                UnOp::SatUnsigned(n),
            ];
            if ty == Ty::I8 {
                choose(&ops, z)
            } else {
                choose(&[ops.as_slice(), &[UnOp::ByteSwap]].concat(), z)
            }
        };
        let a = self.pick(ty, mix(z));
        let v = self.b.un(op, a);
        self.def(v);
    }

    fn close_region(&mut self) {
        if let Some((l, visible)) = self.regions.pop() {
            self.b.bind(l);
            self.pool.truncate(visible);
        }
    }
}
