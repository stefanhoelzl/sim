//! The described test ISA: 32-bit instructions whose first halfword's top byte is the opcode, a pc of its own,
//! a mode word, and sixteen registers. Each instruction does what one instruction of the IR suite's test ISA did,
//! so that its cases keep their outcomes; operands that don't fit an encoding are indices into [`CONSTANTS`].

use super::cases::BINARY;
use crate::desc::__private::{Group, HALFWORDS, Plan, Tables, Wide, table16};
use crate::desc::{
    Bits, Bool, CoreState, Decode, Decoded, Instruction, InstructionEntry, Ir, IrType, Isa, Reg,
    RegNotPc, Slot, Word, encoding, instruction, ir,
};
use crate::memory::{Align, Width};

/// The state of the test ISA.
#[derive(CoreState)]
pub struct TestState {
    /// The address of the instruction, which `step` stores.
    this_instr: Word,
    /// The mode: a word some instructions test.
    mode: Word,
    /// The registers; R15 is the pc, during an operation the next instruction's address.
    r: [Word; 16],
}

/// The test ISA.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestIsa;

/// The operations of [`Binary`] and [`BinaryRegisters`], named as the IR suite's ops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum TestOp {
    /// `a + b`.
    Add,
    /// `a - b`.
    Sub,
    /// `a & b`.
    And,
    /// `a | b`.
    Or,
    /// `a ^ b`.
    Xor,
    /// `a << b`.
    Shl,
    /// `a >> b`, logical.
    Lshr,
    /// `a >> b`, arithmetic.
    Ashr,
    /// `a == b`.
    Eq,
    /// `a < b`, unsigned.
    LtU,
    /// `a < b`, signed.
    LtS,
    /// The low word of `a * b`.
    Mul,
    /// The high word of `a * b`, unsigned.
    MulHiU,
    /// The high word of `a * b`, signed.
    MulHiS,
    /// `a / b`, unsigned.
    DivU,
    /// `a / b`, signed.
    DivS,
}

impl TestOp {
    /// Every op, in encoding order.
    pub const ALL: [Self; 16] = [
        Self::Add,
        Self::Sub,
        Self::And,
        Self::Or,
        Self::Xor,
        Self::Shl,
        Self::Lshr,
        Self::Ashr,
        Self::Eq,
        Self::LtU,
        Self::LtS,
        Self::Mul,
        Self::MulHiU,
        Self::MulHiS,
        Self::DivU,
        Self::DivS,
    ];

    /// The op of a 4-bit field.
    const fn from_field(op: u32) -> Self {
        Self::ALL[(op & 0xF) as usize]
    }
}

impl IrType for TestOp {
    const BITS: u32 = 4;

    fn to_word(self) -> u32 {
        self as u32
    }
}

/// Where the cases store their results: in the zeroed half of the data (`DATA_BASE + 0x400`).
pub const OUT: u32 = super::super::DATA_BASE + 0x400;

/// The other constants the cases use, beside the operands of [`BINARY`].
const EXTRA: [u32; 42] = [
    0,
    1,
    2,
    3,
    4,
    8,
    12,
    5,
    7,
    9,
    16,
    0x11,
    0x22,
    0x55,
    0x77,
    0xA,
    0xB,
    0xC,
    0xAB,
    0xCD,
    0x8000_0000,
    0xFFFF_FFFF,
    0x8765_4321,
    super::super::DATA_BASE,
    super::super::DATA_BASE + 1,
    super::super::DATA_BASE + 2,
    super::super::DATA_BASE + 0x40,
    super::super::DATA_BASE + 0x41,
    super::super::DATA_BASE + 0x42,
    super::super::DATA_BASE + 0x43,
    OUT,
    OUT + 9,
    OUT + 18,
    OUT + 27,
    OUT + 32,
    OUT + 41,
    OUT + 50,
    OUT + 59,
    OUT + 64,
    OUT + 73,
    OUT + 82,
    OUT + 91,
];

/// The number of constants.
const COUNT: usize = 256;

/// The constant a missing value's index names, at the table's end: a case that needs a value the table lacks gives
/// a wrong outcome, not a silent right one.
pub const MISSING: u32 = 0xDEAD_BEEF;

/// The constants an 8-bit field indexes: the operands of [`BINARY`], then [`EXTRA`], each once, then [`MISSING`].
pub const CONSTANTS: [u32; COUNT] = constants();

/// The table [`CONSTANTS`], computed: a test computes it at run time.
#[must_use]
pub const fn constants() -> [u32; COUNT] {
    let mut table = [0; COUNT];
    let mut n = 0;
    let mut op = 0;
    while op < BINARY.len() {
        let triples = BINARY[op].1;
        let mut t = 0;
        while t < triples.len() {
            n = add(&mut table, n, triples[t].0);
            n = add(&mut table, n, triples[t].1);
            t += 1;
        }
        op += 1;
    }
    let mut e = 0;
    while e < EXTRA.len() {
        n = add(&mut table, n, EXTRA[e]);
        e += 1;
    }
    table[COUNT - 1] = MISSING;
    table
}

/// Adds `value` to the first `n` entries of `table` if it isn't there; the new count.
const fn add(table: &mut [u32; COUNT], n: usize, value: u32) -> usize {
    let mut i = 0;
    while i < n {
        if table[i] == value {
            return n;
        }
        i += 1;
    }
    table[n] = value;
    n + 1
}

/// The index of `value` in [`CONSTANTS`], or of [`MISSING`].
#[must_use]
pub fn constant(value: u32) -> u32 {
    let missing = COUNT - 1;
    let index = CONSTANTS[..missing]
        .iter()
        .position(|&c| c == value)
        .unwrap_or(missing);
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// The constant of an 8-bit field.
const fn constant_word(index: u32) -> Word {
    Word::new(CONSTANTS[(index & 0xFF) as usize])
}

/// The result word `k` of a case.
const fn out(index: u32) -> Word {
    Word::new(OUT + 4 * index)
}

static TABLE16: [u16; HALFWORDS] = table16(TestIsa::INSTRUCTIONS);
#[expect(
    clippy::large_const_arrays,
    reason = "the plan is const-evaluated only: it sizes the statics of the tables"
)]
const PLAN: Plan = Plan::new(TestIsa::INSTRUCTIONS);
static FIRST: [u16; PLAN.span()] = PLAN.first();
static GROUPS: [Group; PLAN.group_count()] = PLAN.groups();
static POOL: [u16; PLAN.pool_len()] = PLAN.pool(TestIsa::INSTRUCTIONS);

/// The decoder of the test ISA.
pub static TABLES: Tables<TestIsa> = Tables::new(
    TestIsa::INSTRUCTIONS,
    &TABLE16,
    Wide::new(&PLAN, &FIRST, &GROUPS, &POOL),
);

/// The kinds of exception the test ISA raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum TestException {
    /// An UNDEFINED instruction.
    Undefined = 1,
}

impl IrType for TestException {
    const BITS: u32 = 1;

    fn to_word(self) -> u32 {
        self as u32
    }
}

impl Isa for TestIsa {
    type State = TestState;
    type Exception = TestException;

    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &[
        &<Binary as Instruction>::ENTRY,
        &<SetPair as Instruction>::ENTRY,
        &<BinaryRegisters as Instruction>::ENTRY,
        &<SelectConstant as Instruction>::ENTRY,
        &<SelectRegister as Instruction>::ENTRY,
        &<Set as Instruction>::ENTRY,
        &<Load as Instruction>::ENTRY,
        &<Store as Instruction>::ENTRY,
        &<SetThenLoad as Instruction>::ENTRY,
        &<Increment as Instruction>::ENTRY,
        &<BranchIfLess as Instruction>::ENTRY,
        &<Branch as Instruction>::ENTRY,
        &<SetUnless as Instruction>::ENTRY,
        &<BranchIfZero as Instruction>::ENTRY,
        &<SetAndBranch as Instruction>::ENTRY,
        &<BranchUnlessEqual as Instruction>::ENTRY,
        &<ReadPc as Instruction>::ENTRY,
        &<ReadPcAndBranch as Instruction>::ENTRY,
        &<StorePcThenLoad as Instruction>::ENTRY,
        &<ModeFlip as Instruction>::ENTRY,
        &<SetMode as Instruction>::ENTRY,
        &<SetByMode as Instruction>::ENTRY,
        &<UndefinedInstruction as Instruction>::ENTRY,
        &<UnpredictableInstruction as Instruction>::ENTRY,
        &<Nop as Instruction>::ENTRY,
    ];

    const PC: Slot<Word> = TestState::R.slot(Reg::new(15));

    const UNDEFINED: TestException = TestException::Undefined;

    /// The instruction's address stored, the pc moved to the next one in memory, then the operation, which may
    /// branch.
    #[ir]
    fn step(&self, operation: Ir<TestIsa, (), ()>, length: Word) {
        self.state.this_instr = self.state.r[15];
        self.state.r[15] = self.state.r[15] + length;
        operation();
    }

    /// The pc and the mode 0.
    #[ir]
    fn reset(&self) {
        self.state.r[15] = 0;
        self.state.mode = 0;
    }

    /// Every instruction is 32 bits long.
    fn length(first_halfword: u16) -> Width {
        let _ = first_halfword;
        Width::W32
    }
}

impl TestIsa {
    /// The next instruction is at `target`.
    #[ir]
    fn branch_to(&self, target: Word) {
        self.state.r[15] = target;
    }

    /// `a op b`.
    #[ir]
    fn binary(&self, op: TestOp, a: Word, b: Word) -> Word {
        if op == TestOp::Add {
            a + b
        } else if op == TestOp::Sub {
            a - b
        } else if op == TestOp::And {
            a & b
        } else if op == TestOp::Or {
            a | b
        } else if op == TestOp::Xor {
            a ^ b
        } else if op == TestOp::Shl {
            a << b
        } else if op == TestOp::Lshr {
            a >> b
        } else if op == TestOp::Ashr {
            asr(a, b)
        } else if op == TestOp::Eq {
            word(a == b)
        } else if op == TestOp::LtU {
            word(a < b)
        } else if op == TestOp::LtS {
            word(less_signed(a, b))
        } else if op == TestOp::Mul {
            a * b
        } else if op == TestOp::MulHiU {
            mul_high_unsigned(a, b)
        } else if op == TestOp::MulHiS {
            mul_high_signed(a, b)
        } else if op == TestOp::DivU {
            div_unsigned(a, b)
        } else {
            div_signed(a, b)
        }
    }

    /// The zero-extended value at `address` of the width field `width` (0: a byte, 1: a halfword, else a word).
    #[ir]
    fn load_width(&self, address: Word, width: Bits<2>, natural: Bool) -> Word {
        if width == 0 {
            if natural {
                load(address, Width::W8, Align::Natural)
            } else {
                load(address, Width::W8, Align::Any)
            }
        } else if width == 1 {
            if natural {
                load(address, Width::W16, Align::Natural)
            } else {
                load(address, Width::W16, Align::Any)
            }
        } else if natural {
            load(address, Width::W32, Align::Natural)
        } else {
            load(address, Width::W32, Align::Any)
        }
    }

    /// `value` of the width field `width`, sign-extended.
    #[ir]
    fn extend(&self, value: Word, width: Bits<2>) -> Word {
        let shift = if width == 0 {
            24
        } else if width == 1 {
            16
        } else {
            0
        };
        asr(value << shift, shift)
    }

    /// Writes `value` at `address` with the width field `width`.
    #[ir]
    fn store_width(&self, address: Word, value: Word, width: Bits<2>, natural: Bool) {
        if width == 0 {
            if natural {
                store(address, value, Width::W8, Align::Natural);
            } else {
                store(address, value, Width::W8, Align::Any);
            }
        } else if width == 1 {
            if natural {
                store(address, value, Width::W16, Align::Natural);
            } else {
                store(address, value, Width::W16, Align::Any);
            }
        } else if natural {
            store(address, value, Width::W32, Align::Natural);
        } else {
            store(address, value, Width::W32, Align::Any);
        }
    }
}

/// Stores `a op b` at `out`; `a` and `b` are constants.
#[derive(Clone, Copy, Debug)]
struct Binary {
    op: TestOp,
    a: Word,
    b: Word,
    out: Word,
}

#[instruction(isa = TestIsa)]
impl Binary {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        store(
            self.out,
            isa.binary(self.op, self.a, self.b),
            Width::W32,
            Align::Natural,
        );
    }

    #[encoding(0b11100000, op[4], a[8], b[8], k[4])]
    fn t1(op: u32, a: u32, b: u32, k: u32) -> Decoded<Self> {
        Ok(Self {
            op: TestOp::from_field(op),
            a: constant_word(a),
            b: constant_word(b),
            out: out(k),
        })
    }
}

/// Sets two registers to constants.
#[derive(Clone, Copy, Debug)]
struct SetPair {
    d: RegNotPc,
    a: Word,
    e: RegNotPc,
    b: Word,
}

#[instruction(isa = TestIsa)]
impl SetPair {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = self.a;
        isa.state.r[self.e] = self.b;
    }

    #[encoding(0b11100001, d[4], a[8], e[4], b[8])]
    fn t1(d: u32, a: u32, e: u32, b: u32) -> Decoded<Self> {
        let (Some(d), Some(e)) = (RegNotPc::new(d), RegNotPc::new(e)) else {
            return Err(Decode::Unpredictable);
        };
        Ok(Self {
            d,
            a: constant_word(a),
            e,
            b: constant_word(b),
        })
    }
}

/// Stores `r[n] op r[m]` at `out`.
#[derive(Clone, Copy, Debug)]
struct BinaryRegisters {
    op: TestOp,
    n: Reg,
    m: Reg,
    out: Word,
}

#[instruction(isa = TestIsa)]
impl BinaryRegisters {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        let result = isa.binary(self.op, isa.state.r[self.n], isa.state.r[self.m]);
        store(self.out, result, Width::W32, Align::Natural);
    }

    #[encoding(0b11100010, op[4], n[4], m[4], k[12])]
    fn t1(op: u32, n: u32, m: u32, k: u32) -> Decoded<Self> {
        Ok(Self {
            op: TestOp::from_field(op),
            n: Reg::new(n),
            m: Reg::new(m),
            out: out(k),
        })
    }
}

/// Stores 7 at `out` if the constant `cond` isn't 0, else 9.
#[derive(Clone, Copy, Debug)]
struct SelectConstant {
    cond: Word,
    out: Word,
}

#[instruction(isa = TestIsa)]
impl SelectConstant {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        let value = if self.cond != 0 { 7 } else { 9 };
        store(self.out, value, Width::W32, Align::Natural);
    }

    #[encoding(0b11100011, c[8], k[16])]
    fn t1(c: u32, k: u32) -> Decoded<Self> {
        Ok(Self {
            cond: constant_word(c),
            out: out(k),
        })
    }
}

/// Stores 7 at `out` if `r[n]` isn't 0, else 9.
#[derive(Clone, Copy, Debug)]
struct SelectRegister {
    n: Reg,
    out: Word,
}

#[instruction(isa = TestIsa)]
impl SelectRegister {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        let value = if isa.state.r[self.n] != 0 { 7 } else { 9 };
        store(self.out, value, Width::W32, Align::Natural);
    }

    #[encoding(0b11100100, n[4], k[20])]
    fn t1(n: u32, k: u32) -> Decoded<Self> {
        Ok(Self {
            n: Reg::new(n),
            out: out(k),
        })
    }
}

/// Sets a register to a constant; register 15 is UNPREDICTABLE.
#[derive(Clone, Copy, Debug)]
struct Set {
    d: RegNotPc,
    value: Word,
}

#[instruction(isa = TestIsa)]
impl Set {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = self.value;
    }

    #[encoding(0b11100101, d[4], v[8], 0b000000000000)]
    fn t1(d: u32, v: u32) -> Decoded<Self> {
        let d = RegNotPc::new(d).ok_or(Decode::Unpredictable)?;
        Ok(Self {
            d,
            value: constant_word(v),
        })
    }
}

/// Stores at `out` the value of `width` at the constant `address`, sign-extended if `signed`, its alignment checked
/// if `natural`.
#[derive(Clone, Copy, Debug)]
struct Load {
    address: Word,
    width: Bits<2>,
    signed: Bool,
    natural: Bool,
    out: Word,
}

#[instruction(isa = TestIsa)]
impl Load {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        let raw = isa.load_width(self.address, self.width, self.natural);
        let value = if self.signed {
            isa.extend(raw, self.width)
        } else {
            raw
        };
        store(self.out, value, Width::W32, Align::Natural);
    }

    #[encoding(0b11100110, a[8], w[2], s[1], al[1], k[12])]
    fn t1(a: u32, w: u32, s: u32, al: u32, k: u32) -> Decoded<Self> {
        Ok(Self {
            address: constant_word(a),
            width: Bits::new(w),
            signed: Bool::new(s == 1),
            natural: Bool::new(al == 1),
            out: out(k),
        })
    }
}

/// Writes the constant `value` of `width` at the constant `address`, its alignment checked if `natural`.
#[derive(Clone, Copy, Debug)]
struct Store {
    address: Word,
    value: Word,
    width: Bits<2>,
    natural: Bool,
}

#[instruction(isa = TestIsa)]
impl Store {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.store_width(self.address, self.value, self.width, self.natural);
    }

    #[encoding(0b11100111, a[8], v[8], w[2], al[1], 0b00000)]
    fn t1(a: u32, v: u32, w: u32, al: u32) -> Decoded<Self> {
        Ok(Self {
            address: constant_word(a),
            value: constant_word(v),
            width: Bits::new(w),
            natural: Bool::new(al == 1),
        })
    }
}

/// Sets `r[d]` to a constant, then `r[t]` to the aligned word at the constant `address`.
#[derive(Clone, Copy, Debug)]
struct SetThenLoad {
    d: RegNotPc,
    value: Word,
    t: RegNotPc,
    address: Word,
}

#[instruction(isa = TestIsa)]
impl SetThenLoad {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = self.value;
        isa.state.r[self.t] = load(self.address, Width::W32, Align::Natural);
    }

    #[encoding(0b11101000, d[4], v[8], t[4], a[8])]
    fn t1(d: u32, v: u32, t: u32, a: u32) -> Decoded<Self> {
        let (Some(d), Some(t)) = (RegNotPc::new(d), RegNotPc::new(t)) else {
            return Err(Decode::Unpredictable);
        };
        Ok(Self {
            d,
            value: constant_word(v),
            t,
            address: constant_word(a),
        })
    }
}

/// Adds 1 to `r[d]`.
#[derive(Clone, Copy, Debug)]
struct Increment {
    d: RegNotPc,
}

#[instruction(isa = TestIsa)]
impl Increment {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = isa.state.r[self.d] + 1;
    }

    #[encoding(0b11101001, d[4], 0b00000000000000000000)]
    fn t1(d: u32) -> Decoded<Self> {
        Ok(Self {
            d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?,
        })
    }
}

/// Branches to `target` if `r[n] < limit`, unsigned.
#[derive(Clone, Copy, Debug)]
struct BranchIfLess {
    n: Reg,
    limit: Word,
    target: Word,
}

#[instruction(isa = TestIsa)]
impl BranchIfLess {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        if isa.state.r[self.n] < self.limit {
            isa.branch_to(self.target);
        }
    }

    #[encoding(0b11101010, n[4], limit[8], target[12])]
    fn t1(n: u32, limit: u32, target: u32) -> Decoded<Self> {
        Ok(Self {
            n: Reg::new(n),
            limit: Word::new(limit),
            target: Word::new(target),
        })
    }
}

/// Branches to the constant `target`.
#[derive(Clone, Copy, Debug)]
struct Branch {
    target: Word,
}

#[instruction(isa = TestIsa)]
impl Branch {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.branch_to(self.target);
    }

    #[encoding(0b11101011, t[8], 0b0000000000000000)]
    fn t1(t: u32) -> Decoded<Self> {
        Ok(Self {
            target: constant_word(t),
        })
    }
}

/// Sets `r[d]` to a constant unless the constant `cond` isn't 0.
#[derive(Clone, Copy, Debug)]
struct SetUnless {
    cond: Word,
    d: RegNotPc,
    value: Word,
}

#[instruction(isa = TestIsa)]
impl SetUnless {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        if self.cond == 0 {
            isa.state.r[self.d] = self.value;
        }
    }

    #[encoding(0b11101100, c[8], d[4], v[8], 0b0000)]
    fn t1(c: u32, d: u32, v: u32) -> Decoded<Self> {
        Ok(Self {
            cond: constant_word(c),
            d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?,
            value: constant_word(v),
        })
    }
}

/// Branches to `target` if `r[n]` is 0.
#[derive(Clone, Copy, Debug)]
struct BranchIfZero {
    n: Reg,
    target: Word,
}

#[instruction(isa = TestIsa)]
impl BranchIfZero {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        if isa.state.r[self.n] == 0 {
            isa.branch_to(self.target);
        }
    }

    #[encoding(0b11101101, n[4], target[20])]
    fn t1(n: u32, target: u32) -> Decoded<Self> {
        Ok(Self {
            n: Reg::new(n),
            target: Word::new(target),
        })
    }
}

/// Sets `r[d]` to a constant and branches to `target`.
#[derive(Clone, Copy, Debug)]
struct SetAndBranch {
    d: RegNotPc,
    value: Word,
    target: Word,
}

#[instruction(isa = TestIsa)]
impl SetAndBranch {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = self.value;
        isa.branch_to(self.target);
    }

    #[encoding(0b11101110, d[4], v[8], target[12])]
    fn t1(d: u32, v: u32, target: u32) -> Decoded<Self> {
        Ok(Self {
            d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?,
            value: constant_word(v),
            target: Word::new(target),
        })
    }
}

/// Branches to `target` unless `r[n]` is `value`.
#[derive(Clone, Copy, Debug)]
struct BranchUnlessEqual {
    n: Reg,
    value: Word,
    target: Word,
}

#[instruction(isa = TestIsa)]
impl BranchUnlessEqual {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        if isa.state.r[self.n] != self.value {
            isa.branch_to(self.target);
        }
    }

    #[encoding(0b11101111, n[4], v[8], target[12])]
    fn t1(n: u32, v: u32, target: u32) -> Decoded<Self> {
        Ok(Self {
            n: Reg::new(n),
            value: Word::new(v),
            target: Word::new(target),
        })
    }
}

/// Sets `r[d]` to the instruction's address.
#[derive(Clone, Copy, Debug)]
struct ReadPc {
    d: RegNotPc,
}

#[instruction(isa = TestIsa)]
impl ReadPc {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = isa.state.this_instr;
    }

    #[encoding(0b11110000, d[4], 0b00000000000000000000)]
    fn t1(d: u32) -> Decoded<Self> {
        Ok(Self {
            d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?,
        })
    }
}

/// Sets `r[d]` to the instruction's address and branches to `target`.
#[derive(Clone, Copy, Debug)]
struct ReadPcAndBranch {
    d: RegNotPc,
    target: Word,
}

#[instruction(isa = TestIsa)]
impl ReadPcAndBranch {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = isa.state.this_instr;
        isa.branch_to(self.target);
    }

    #[encoding(0b11110001, d[4], target[20])]
    fn t1(d: u32, target: u32) -> Decoded<Self> {
        Ok(Self {
            d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?,
            target: Word::new(target),
        })
    }
}

/// Stores the instruction's address at the constant `at`, then loads the byte at the constant `from`.
#[derive(Clone, Copy, Debug)]
struct StorePcThenLoad {
    at: Word,
    from: Word,
}

#[instruction(isa = TestIsa)]
impl StorePcThenLoad {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        store(self.at, isa.state.this_instr, Width::W32, Align::Natural);
        load(self.from, Width::W8, Align::Any);
    }

    #[encoding(0b11110010, a[8], f[8], 0b00000000)]
    fn t1(a: u32, f: u32) -> Decoded<Self> {
        Ok(Self {
            at: constant_word(a),
            from: constant_word(f),
        })
    }
}

/// In mode 0, sets mode 1 and branches to itself; else sets `r[0]` to a constant and branches to `target`.
#[derive(Clone, Copy, Debug)]
struct ModeFlip {
    value: Word,
    target: Word,
}

#[instruction(isa = TestIsa)]
impl ModeFlip {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        if isa.state.mode == 0 {
            isa.state.mode = 1;
            isa.branch_to(isa.state.this_instr);
        } else {
            isa.state.r[0] = self.value;
            isa.branch_to(self.target);
        }
    }

    #[encoding(0b11110011, v[8], target[16])]
    fn t1(v: u32, target: u32) -> Decoded<Self> {
        Ok(Self {
            value: constant_word(v),
            target: Word::new(target),
        })
    }
}

/// Sets the mode to a constant.
#[derive(Clone, Copy, Debug)]
struct SetMode {
    value: Word,
}

#[instruction(isa = TestIsa)]
impl SetMode {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.mode = self.value;
    }

    #[encoding(0b11110100, v[8], 0b0000000000000000)]
    fn t1(v: u32) -> Decoded<Self> {
        Ok(Self {
            value: constant_word(v),
        })
    }
}

/// Sets `r[d]` to the constant `zero` in mode 0, else to the constant `one`.
#[derive(Clone, Copy, Debug)]
struct SetByMode {
    d: RegNotPc,
    zero: Word,
    one: Word,
}

#[instruction(isa = TestIsa)]
impl SetByMode {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        isa.state.r[self.d] = if isa.state.mode == 0 {
            self.zero
        } else {
            self.one
        };
    }

    #[encoding(0b11110101, d[4], z[8], o[8], 0b0000)]
    fn t1(d: u32, z: u32, o: u32) -> Decoded<Self> {
        Ok(Self {
            d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?,
            zero: constant_word(z),
            one: constant_word(o),
        })
    }
}

/// UNDEFINED.
#[derive(Clone, Copy, Debug)]
struct UndefinedInstruction {}

#[instruction(isa = TestIsa)]
impl UndefinedInstruction {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        raise(TestException::Undefined);
    }

    #[encoding(0b11110110, 0b000000000000000000000000)]
    fn t1() -> Decoded<Self> {
        Ok(Self {})
    }
}

/// UNPREDICTABLE.
#[derive(Clone, Copy, Debug)]
struct UnpredictableInstruction {}

#[instruction(isa = TestIsa)]
impl UnpredictableInstruction {
    #[ir]
    fn operation(&self, isa: &TestIsa) {
        unpredictable();
    }

    #[encoding(0b11110111, 0b000000000000000000000000)]
    fn t1() -> Decoded<Self> {
        Ok(Self {})
    }
}

/// Does nothing; the low 24 bits are free.
#[derive(Clone, Copy, Debug)]
struct Nop {}

#[instruction(isa = TestIsa)]
impl Nop {
    #[ir]
    fn operation(&self, isa: &TestIsa) {}

    #[encoding(0b11111111, free[24])]
    fn t1(free: u32) -> Decoded<Self> {
        let _ = free;
        Ok(Self {})
    }
}
