//! The description language (`sim::desc`): the value types, the slots, the builder and its ops, each construct of
//! `#[ir]` against the IR it must give, the roots built at run time, and decoding through compile-time tables, on a
//! probe ISA of this file and on the described test ISA.

#![expect(
    clippy::many_single_char_names,
    reason = "the tests name IR values as the pseudocode does (x, y, c, k)"
)]

use sim::desc::__private::ops;
use sim::desc::__private::{
    BinOp, Builder, CAPACITY, DEPTH, Encoding, Group, HALFWORDS, MAX_ARGS, MAX_ENCODINGS, Node, Op,
    Pattern, Plan, Record, Tables, table16,
};
use sim::desc::{
    Bits, Bool, CoreState, Decode, Decoded, Instruction, InstructionEntry, Ir, IrType, Isa, Reg,
    RegNotPc, Slot, Word, encoding, instruction, ir,
};
use sim::memory::{Align, Width};

/// A node.
const fn node(op: Op, width: u8, (a, b, c): (u16, u16, u16)) -> Node {
    Node { op, width, a, b, c }
}

/// A constant node of `width`.
const fn konst(value: u32, width: u8) -> Node {
    node(Op::Const(value), width, (0, 0, 0))
}

/// A binary node.
const fn binary(op: BinOp, width: u8, a: u16, b: u16) -> Node {
    node(Op::Binary(op), width, (a, b, 0))
}

// ---- The value types ----

#[test]
fn a_word_holds_32_bits() {
    assert_eq!(Word::new(0xDEAD_BEEF).get(), 0xDEAD_BEEF);
    assert_eq!(u32::from(Word::from(7)), 7);
    assert_eq!(Word::new(0xFFFF_FFFF).to_word(), 0xFFFF_FFFF);
    assert_eq!(Word::BITS, 32);
}

#[test]
fn a_bool_is_one_bit() {
    assert!(Bool::new(true).get());
    assert!(!bool::from(Bool::from(false)));
    assert_eq!(
        (Bool::new(true).to_word(), Bool::new(false).to_word()),
        (1, 0)
    );
    assert_eq!(Bool::BITS, 1);
}

#[test]
fn bits_are_masked_to_their_width() {
    assert_eq!(Bits::<4>::new(0x1F).get(), 0xF);
    assert_eq!(u32::from(Bits::<8>::new(0x1FF)), 0xFF);
    assert_eq!(Bits::<32>::new(0xFFFF_FFFF).to_word(), 0xFFFF_FFFF);
    assert_eq!(Bits::<1>::new(2).get(), 0);
    assert_eq!(Bits::<5>::BITS, 5);
}

#[test]
fn a_register_number_is_four_bits() {
    assert_eq!(Reg::new(13).number(), 13);
    assert_eq!(Reg::new(0x1F).number(), 15);
    assert_eq!(Reg::new(15).to_word(), 15);
    assert_eq!(Reg::BITS, 4);
}

#[test]
fn a_register_other_than_the_pc_excludes_15() {
    assert_eq!(RegNotPc::new(14).map(RegNotPc::number), Some(14));
    assert_eq!(RegNotPc::new(15), None);
    assert_eq!(RegNotPc::new(0x1F), None);
    assert_eq!(RegNotPc::new(0x10).map(RegNotPc::number), Some(0));
    let r = RegNotPc::new(3).unwrap();
    assert_eq!((Reg::from(r).number(), r.to_word()), (3, 3));
    assert_eq!(RegNotPc::BITS, 4);
}

// ---- The probe ISA: one construct per helper ----

/// The probe's state.
#[derive(CoreState)]
struct ProbeState {
    flag: Bool,
    word: Word,
    it: Bits<8>,
    r: [Word; 16],
    shift: Shift,
}

/// A field type of the probe: an ISA's enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Shift {
    Lsl,
    Lsr,
    Asr,
}

impl IrType for Shift {
    const BITS: u32 = 2;

    fn to_word(self) -> u32 {
        self as u32
    }
}

#[derive(Clone, Copy, Debug)]
struct Probe;

impl Isa for Probe {
    type State = ProbeState;
    type Exception = ProbeException;

    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] =
        &[&<Move as Instruction>::ENTRY, &<Wide as Instruction>::ENTRY];

    const PC: Slot<Word> = ProbeState::R.slot(Reg::new(15));

    const UNDEFINED: ProbeException = ProbeException::Undefined;

    #[ir]
    fn step(&self, operation: Ir<Probe, (), ()>, length: Word) {
        if self.state.flag {
            operation();
        }
        self.state.word = length;
    }

    #[ir]
    fn reset(&self) {
        self.state.word = 0;
    }

    fn length(first_halfword: u16) -> Width {
        if first_halfword >= 0xF000 {
            Width::W32
        } else {
            Width::W16
        }
    }
}

/// The probe's kinds of exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum ProbeException {
    Undefined = 2,
}

impl IrType for ProbeException {
    const BITS: u32 = 2;

    fn to_word(self) -> u32 {
        self as u32
    }
}

/// Copies a register; register 15 as the destination is UNPREDICTABLE.
#[derive(Clone, Copy, Debug)]
struct Move {
    d: RegNotPc,
    m: Reg,
}

#[instruction(isa = Probe)]
impl Move {
    #[ir]
    fn operation(&self, isa: &Probe) {
        isa.state.r[self.d] = isa.state.r[self.m];
    }

    #[encoding(0b01000110, Rm[4], Rd[4])]
    fn t1(Rm: u32, Rd: u32) -> Decoded<Self> {
        Ok(Self {
            d: RegNotPc::new(Rd).ok_or(Decode::Unpredictable)?,
            m: Reg::new(Rm),
        })
    }
}

/// A 32-bit instruction: adds an immediate to the probe's word; a zero immediate is UNDEFINED.
#[derive(Clone, Copy, Debug)]
struct Wide {
    imm: Word,
}

#[instruction(isa = Probe)]
impl Wide {
    #[ir]
    fn operation(&self, isa: &Probe) {
        isa.state.word = isa.state.word + self.imm;
    }

    #[encoding(0b1111000011110000, 0b0000, imm12[12])]
    fn t1(imm12: u32) -> Decoded<Self> {
        if imm12 == 0 {
            return Err(Decode::Undefined);
        }
        Ok(Self {
            imm: Word::new(imm12),
        })
    }
}

impl Probe {
    #[ir]
    fn let_and_add(&self, x: Word) -> Word {
        let y = x + 1;
        y
    }

    #[ir]
    fn operators(&self, x: Word, y: Word) -> Word {
        (x - y) * (x & y) | (x ^ y) << (x >> y)
    }

    #[ir]
    fn negation(&self, x: Word, c: Bool) -> Bool {
        let n = -x;
        !c && (n == 0) || c
    }

    #[ir]
    fn comparisons(&self, x: Word, y: Word) -> (Bool, Bool, Bool, Bool, Bool) {
        (x != y, x < y, x <= y, x > y, x >= y)
    }

    #[ir]
    fn builtins(&self, x: Word, c: Bool) -> Word {
        asr(x, 4) + word(c) + word(bits::<4>(x)) + word(less_signed(x, x))
    }

    #[ir]
    fn wide_arithmetic(&self, x: Word, y: Word) -> (Word, Word, Word, Word) {
        (
            mul_high_unsigned(x, y),
            mul_high_signed(x, y),
            div_unsigned(x, y),
            div_signed(x, y),
        )
    }

    #[ir]
    fn state_read_and_write(&self) {
        self.state.word = self.state.word + 1;
        self.state.it = 0x1F;
    }

    #[ir]
    fn register_file(&self, n: Reg, d: RegNotPc) {
        self.state.r[d] = self.state.r[n];
        self.state.r[14] = 0;
    }

    #[ir]
    fn memory(&self, address: Word) {
        let value = load(address, Width::W16, Align::Natural);
        store(address, value, Width::W8, Align::Any);
    }

    #[ir]
    fn if_statement(&self, c: Bool) {
        if c {
            self.state.word = 1;
        }
    }

    #[ir]
    fn if_else_statement(&self, c: Bool) {
        if c {
            self.state.word = 1;
        } else {
            self.state.word = 2;
        }
    }

    #[ir]
    fn else_if_chain(&self, x: Word) {
        if x == 0 {
            self.state.word = 1;
        } else if x == 1 {
            self.state.word = 2;
        }
    }

    #[ir]
    fn select(&self, c: Bool, x: Word) -> Word {
        if c { x } else { 7 }
    }

    #[ir]
    fn if_value_through_variables(&self, c: Bool, address: Word) -> Word {
        if c {
            load(address, Width::W32, Align::Any)
        } else {
            address
        }
    }

    #[ir]
    fn tuple_values(&self, c: Bool, x: Word) -> (Word, Bool) {
        let (a, b) = if c { (x, c) } else { self.pair(x) };
        (a, b)
    }

    #[ir]
    fn pair(&self, x: Word) -> (Word, Bool) {
        (x + 1, x == 0)
    }

    #[ir]
    fn mutable(&self, x: Word) -> Word {
        let mut y = x;
        y = y + 1;
        y
    }

    #[ir]
    fn unrolled(&self) {
        for i in 0..2 {
            self.state.r[i] = i;
        }
    }

    #[ir]
    fn helper_call(&self, x: Word) -> Word {
        self.let_and_add(x)
    }

    #[ir]
    fn enum_constant(&self) -> Bool {
        self.state.shift = Shift::Asr;
        self.state.shift == Shift::Lsr
    }

    #[ir]
    fn exceptions(&self, c: Bool) {
        if c {
            raise(ProbeException::Undefined);
        } else {
            unpredictable();
        }
    }

    #[ir]
    fn block_and_parentheses(&self, x: Word) -> Word {
        let y = {
            let z = (x);
            z
        };
        y
    }
}

/// A free helper, without an ISA.
#[ir]
fn free_helper(x: Word) -> Word {
    x + x
}

#[test]
fn a_let_names_a_value_and_a_literal_is_a_constant_of_the_context_type() {
    let mut b = Builder::new();
    let x = ops::lit(&mut b, 5);
    let y = Probe::let_and_add(&mut b, x);
    assert_eq!(
        b.nodes(),
        [konst(5, 32), konst(1, 32), binary(BinOp::Add, 32, 0, 1)]
    );
    assert_eq!(y.index(), 2);
}

#[test]
fn the_operators_are_binary_nodes_in_evaluation_order() {
    let mut b = Builder::new();
    let (x, y) = (ops::lit(&mut b, 1), ops::lit(&mut b, 2));
    Probe::operators(&mut b, x, y);
    assert_eq!(
        b.nodes()[2..],
        [
            binary(BinOp::Sub, 32, 0, 1),
            binary(BinOp::And, 32, 0, 1),
            binary(BinOp::Mul, 32, 2, 3),
            binary(BinOp::Xor, 32, 0, 1),
            binary(BinOp::Shr, 32, 0, 1),
            binary(BinOp::Shl, 32, 5, 6),
            binary(BinOp::Or, 32, 4, 7),
        ]
    );
}

#[test]
fn negation_subtracts_from_zero_and_the_logical_operators_are_and_and_or() {
    let mut b = Builder::new();
    let (x, c) = (ops::lit(&mut b, 1), ops::lit::<Bool>(&mut b, 1));
    Probe::negation(&mut b, x, c);
    assert_eq!(
        b.nodes()[2..],
        [
            konst(0, 32),
            binary(BinOp::Sub, 32, 2, 0),
            node(Op::Not, 1, (1, 0, 0)),
            konst(0, 32),
            binary(BinOp::Eq, 1, 3, 5),
            binary(BinOp::And, 1, 4, 6),
            binary(BinOp::Or, 1, 7, 1),
        ]
    );
}

#[test]
fn greater_comparisons_swap_their_operands() {
    let mut b = Builder::new();
    let (x, y) = (ops::lit(&mut b, 1), ops::lit(&mut b, 2));
    Probe::comparisons(&mut b, x, y);
    assert_eq!(
        b.nodes()[2..],
        [
            binary(BinOp::Ne, 1, 0, 1),
            binary(BinOp::Less, 1, 0, 1),
            binary(BinOp::LessEqual, 1, 0, 1),
            binary(BinOp::Less, 1, 1, 0),
            binary(BinOp::LessEqual, 1, 1, 0),
        ]
    );
}

#[test]
fn the_built_in_functions_are_ops() {
    let mut b = Builder::new();
    let (x, c) = (ops::lit(&mut b, 0x1234), ops::lit::<Bool>(&mut b, 1));
    Probe::builtins(&mut b, x, c);
    assert_eq!(
        b.nodes()[2..],
        [
            konst(4, 32),
            binary(BinOp::Asr, 32, 0, 2),
            binary(BinOp::Add, 32, 3, 1),
            konst(0xF, 32),
            binary(BinOp::And, 4, 0, 5),
            binary(BinOp::Add, 32, 4, 6),
            binary(BinOp::LessSigned, 1, 0, 0),
            binary(BinOp::Add, 32, 7, 8),
        ]
    );
}

#[test]
fn the_wide_arithmetic_functions_are_ops() {
    let mut b = Builder::new();
    let (x, y) = (ops::lit(&mut b, 1), ops::lit(&mut b, 2));
    Probe::wide_arithmetic(&mut b, x, y);
    assert_eq!(
        b.nodes()[2..],
        [
            binary(BinOp::MulHighUnsigned, 32, 0, 1),
            binary(BinOp::MulHighSigned, 32, 0, 1),
            binary(BinOp::DivUnsigned, 32, 0, 1),
            binary(BinOp::DivSigned, 32, 0, 1),
        ]
    );
}

#[test]
fn the_state_is_read_and_written_by_slot() {
    let (word, it) = (ProbeState::WORD.index(), ProbeState::IT.index());
    let (word, it) = (u16::try_from(word).unwrap(), u16::try_from(it).unwrap());
    let mut b = Builder::new();
    Probe::state_read_and_write(&mut b);
    assert_eq!(
        b.nodes(),
        [
            node(Op::Get(word), 32, (0, 0, 0)),
            konst(1, 32),
            binary(BinOp::Add, 32, 0, 1),
            node(Op::Set(word), 0, (2, 0, 0)),
            konst(0x1F, 8),
            node(Op::Set(it), 0, (4, 0, 0)),
        ]
    );
}

#[test]
fn a_register_file_is_indexed_by_a_register_number() {
    let base = ProbeState::R.base();
    let mut b = Builder::new();
    let n = ops::lit::<Reg>(&mut b, 3);
    let d = ops::lit::<RegNotPc>(&mut b, 4);
    Probe::register_file(&mut b, n, d);
    assert_eq!(
        b.nodes(),
        [
            konst(3, 4),
            konst(4, 4),
            node(Op::GetRegister(base), 32, (0, 0, 0)),
            node(Op::SetRegister(base), 0, (1, 2, 0)),
            konst(14, 4),
            konst(0, 32),
            node(Op::SetRegister(base), 0, (4, 5, 0)),
        ]
    );
}

#[test]
fn loads_and_stores_carry_their_width_and_alignment() {
    let mut b = Builder::new();
    let address = ops::lit(&mut b, 0x100);
    Probe::memory(&mut b, address);
    assert_eq!(
        b.nodes(),
        [
            konst(0x100, 32),
            node(Op::Load(Width::W16, Align::Natural), 32, (0, 0, 0)),
            node(Op::Store(Width::W8, Align::Any), 0, (0, 1, 0)),
        ]
    );
}

#[test]
fn an_if_statement_is_a_branch_to_its_end() {
    let word = u16::try_from(ProbeState::WORD.index()).unwrap();
    let mut b = Builder::new();
    let c = ops::lit::<Bool>(&mut b, 1);
    Probe::if_statement(&mut b, c);
    assert_eq!(
        b.nodes(),
        [
            konst(1, 1),
            node(Op::If, 0, (0, 0, 4)),
            konst(1, 32),
            node(Op::Set(word), 0, (2, 0, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
        ]
    );
}

#[test]
fn an_else_closes_the_taken_branch() {
    let word = u16::try_from(ProbeState::WORD.index()).unwrap();
    let mut b = Builder::new();
    let c = ops::lit::<Bool>(&mut b, 1);
    Probe::if_else_statement(&mut b, c);
    assert_eq!(
        b.nodes(),
        [
            konst(1, 1),
            node(Op::If, 0, (0, 0, 4)),
            konst(1, 32),
            node(Op::Set(word), 0, (2, 0, 0)),
            node(Op::Else, 0, (0, 0, 7)),
            konst(2, 32),
            node(Op::Set(word), 0, (5, 0, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
        ]
    );
}

#[test]
fn an_else_if_nests_in_the_else_branch() {
    let word = u16::try_from(ProbeState::WORD.index()).unwrap();
    let mut b = Builder::new();
    let x = ops::lit(&mut b, 1);
    Probe::else_if_chain(&mut b, x);
    assert_eq!(
        b.nodes(),
        [
            konst(1, 32),
            konst(0, 32),
            binary(BinOp::Eq, 1, 0, 1),
            node(Op::If, 0, (2, 0, 6)),
            konst(1, 32),
            node(Op::Set(word), 0, (4, 0, 0)),
            node(Op::Else, 0, (0, 0, 13)),
            konst(1, 32),
            binary(BinOp::Eq, 1, 0, 7),
            node(Op::If, 0, (8, 0, 12)),
            konst(2, 32),
            node(Op::Set(word), 0, (10, 0, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
        ]
    );
}

#[test]
fn an_if_value_of_plain_branches_is_a_select() {
    let mut b = Builder::new();
    let (c, x) = (ops::lit::<Bool>(&mut b, 1), ops::lit(&mut b, 3));
    let v = Probe::select(&mut b, c, x);
    assert_eq!(
        b.nodes()[2..],
        [konst(7, 32), node(Op::Select, 32, (0, 1, 2))]
    );
    assert_eq!(v.index(), 3);
}

#[test]
fn an_if_value_with_a_call_goes_through_a_variable() {
    let mut b = Builder::new();
    let (c, address) = (ops::lit::<Bool>(&mut b, 1), ops::lit(&mut b, 0x40));
    let v = Probe::if_value_through_variables(&mut b, c, address);
    assert_eq!(
        b.nodes()[2..],
        [
            node(Op::Var, 32, (0, 0, 0)),
            node(Op::If, 0, (0, 0, 6)),
            node(Op::Load(Width::W32, Align::Any), 32, (1, 0, 0)),
            node(Op::VarSet, 0, (2, 4, 0)),
            node(Op::Else, 0, (0, 0, 8)),
            node(Op::VarSet, 0, (2, 1, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
            node(Op::VarGet, 32, (2, 0, 0)),
        ]
    );
    assert_eq!(v.index(), 9);
}

#[test]
fn a_tuple_value_goes_through_one_variable_per_element() {
    let mut b = Builder::new();
    let (c, x) = (ops::lit::<Bool>(&mut b, 1), ops::lit(&mut b, 3));
    let (a, f) = Probe::tuple_values(&mut b, c, x);
    assert_eq!(
        b.nodes()[2..],
        [
            node(Op::Var, 32, (0, 0, 0)),
            node(Op::Var, 1, (0, 0, 0)),
            node(Op::If, 0, (0, 0, 7)),
            node(Op::VarSet, 0, (2, 1, 0)),
            node(Op::VarSet, 0, (3, 0, 0)),
            node(Op::Else, 0, (0, 0, 14)),
            konst(1, 32),
            binary(BinOp::Add, 32, 1, 8),
            konst(0, 32),
            binary(BinOp::Eq, 1, 1, 10),
            node(Op::VarSet, 0, (2, 9, 0)),
            node(Op::VarSet, 0, (3, 11, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
            node(Op::VarGet, 32, (2, 0, 0)),
            node(Op::VarGet, 1, (3, 0, 0)),
        ]
    );
    assert_eq!((a.index(), f.index()), (15, 16));
}

#[test]
fn a_let_mut_is_a_variable() {
    let mut b = Builder::new();
    let x = ops::lit(&mut b, 3);
    let y = Probe::mutable(&mut b, x);
    assert_eq!(
        b.nodes()[1..],
        [
            node(Op::Var, 32, (0, 0, 0)),
            node(Op::VarSet, 0, (1, 0, 0)),
            node(Op::VarGet, 32, (1, 0, 0)),
            konst(1, 32),
            binary(BinOp::Add, 32, 3, 4),
            node(Op::VarSet, 0, (1, 5, 0)),
            node(Op::VarGet, 32, (1, 0, 0)),
        ]
    );
    assert_eq!(y.index(), 7);
}

#[test]
fn a_for_loop_is_unrolled_with_its_index_a_constant() {
    let base = ProbeState::R.base();
    let mut b = Builder::new();
    Probe::unrolled(&mut b);
    assert_eq!(
        b.nodes(),
        [
            konst(0, 4),
            konst(0, 32),
            node(Op::SetRegister(base), 0, (0, 1, 0)),
            konst(1, 4),
            konst(1, 32),
            node(Op::SetRegister(base), 0, (3, 4, 0)),
        ]
    );
}

#[test]
fn a_helper_is_inlined_into_its_caller() {
    let mut b = Builder::new();
    let x = ops::lit(&mut b, 5);
    let y = Probe::helper_call(&mut b, x);
    assert_eq!(
        b.nodes(),
        [konst(5, 32), konst(1, 32), binary(BinOp::Add, 32, 0, 1)]
    );
    assert_eq!(y.index(), 2);
    let mut b = Builder::new();
    let x = ops::lit(&mut b, 5);
    free_helper(&mut b, x);
    assert_eq!(b.nodes(), [konst(5, 32), binary(BinOp::Add, 32, 0, 0)]);
}

#[test]
fn an_enum_constant_is_a_constant_of_its_type() {
    assert_eq!(Shift::Lsl.to_word(), 0);
    let shift = u16::try_from(ProbeState::SHIFT.index()).unwrap();
    let mut b = Builder::new();
    Probe::enum_constant(&mut b);
    assert_eq!(
        b.nodes(),
        [
            konst(Shift::Asr as u32, 2),
            node(Op::Set(shift), 0, (0, 0, 0)),
            node(Op::Get(shift), 2, (0, 0, 0)),
            konst(Shift::Lsr as u32, 2),
            binary(BinOp::Eq, 1, 2, 3),
        ]
    );
}

#[test]
fn undefined_and_unpredictable_are_nodes() {
    let mut b = Builder::new();
    let c = ops::lit::<Bool>(&mut b, 0);
    Probe::exceptions(&mut b, c);
    assert_eq!(
        b.nodes()[1..],
        [
            node(Op::If, 0, (0, 0, 4)),
            konst(ProbeException::Undefined as u32, 2),
            node(Op::Raise, 0, (2, 0, 0)),
            node(Op::Else, 0, (0, 0, 6)),
            node(Op::Unpredictable, 0, (0, 0, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
        ]
    );
}

#[test]
fn blocks_and_parentheses_add_no_nodes() {
    let mut b = Builder::new();
    let x = ops::lit(&mut b, 5);
    let y = Probe::block_and_parentheses(&mut b, x);
    assert_eq!((b.nodes(), y.index()), (&[konst(5, 32)][..], 0));
}

// ---- The roots ----

#[test]
fn a_step_calls_its_ir_argument_and_reads_its_value_input() {
    let flag = u16::try_from(ProbeState::FLAG.index()).unwrap();
    let word = u16::try_from(ProbeState::WORD.index()).unwrap();
    assert_eq!(
        Probe::STEP.nodes(),
        [
            node(Op::Input(0), 32, (0, 0, 0)),
            node(Op::Get(flag), 1, (0, 0, 0)),
            node(Op::If, 0, (1, 0, 4)),
            node(Op::Call(0), 0, (0, 0, 0)),
            node(Op::EndIf, 0, (0, 0, 0)),
            node(Op::Set(word), 0, (0, 0, 0)),
        ]
    );
    assert_eq!(Probe::length(0xF0F0), Width::W32);
    assert_eq!(Probe::length(0x4600), Width::W16);
    assert_eq!(Probe::PC.index(), ProbeState::R.base() as usize + 15);
    assert_eq!(Probe::UNDEFINED.to_word(), 2);
}

#[test]
fn an_operation_reads_its_fields_as_arguments() {
    let base = ProbeState::R.base();
    assert_eq!(
        <Move as Instruction>::OPERATION.nodes(),
        [
            node(Op::Arg(0), 4, (0, 0, 0)),
            node(Op::Arg(1), 4, (0, 0, 0)),
            node(Op::GetRegister(base), 32, (1, 0, 0)),
            node(Op::SetRegister(base), 0, (0, 2, 0)),
        ]
    );
}

#[test]
fn every_root_builds_the_same_nodes_at_run_time() {
    let roots = [
        Probe::STEP.erase_input(),
        Probe::RESET,
        <Move as Instruction>::OPERATION.erase_input(),
        <Wide as Instruction>::OPERATION.erase_input(),
    ];
    for root in roots {
        assert_ne!(root.nodes().len(), 0);
        assert_eq!(root.build(), root.nodes());
    }
}

#[test]
fn an_entry_holds_the_name_the_operation_and_the_encodings() {
    let entry = &<Move as Instruction>::ENTRY;
    assert_eq!(entry.name(), "Move");
    assert_eq!(
        entry.operation().nodes(),
        <Move as Instruction>::OPERATION.nodes()
    );
    let names: Vec<_> = entry
        .encodings()
        .iter()
        .map(sim::desc::__private::Encoding::name)
        .collect();
    assert_eq!(names, ["T1"]);
    assert_eq!(
        entry.encodings()[0].pattern(),
        Pattern::new(0xFF00, 0x4600, 16)
    );
}

// ---- The builder ----

#[test]
fn shrink_gives_the_built_nodes() {
    let mut b = Builder::new();
    assert!(b.is_empty());
    let x = ops::lit::<Word>(&mut b, 1);
    ops::add(&mut b, x, x);
    assert_eq!((b.len(), b.is_empty()), (2, false));
    assert_eq!(
        b.shrink::<2>(),
        [konst(1, 32), binary(BinOp::Add, 32, 0, 0)]
    );
    assert_eq!(Builder::default().len(), 0);
}

#[test]
#[should_panic(expected = "shrink")]
fn shrink_to_another_length_panics() {
    let mut b = Builder::new();
    ops::lit::<Word>(&mut b, 1);
    let _ = b.shrink::<2>();
}

#[test]
#[should_panic(expected = "shrink")]
fn shrink_with_an_open_branch_panics() {
    let mut b = Builder::new();
    let c = ops::lit::<Bool>(&mut b, 1);
    ops::if_begin(&mut b, c);
    let _ = b.shrink::<2>();
}

#[test]
#[should_panic(expected = "CAPACITY")]
fn a_builder_holds_at_most_its_capacity() {
    let mut b = Builder::new();
    for _ in 0..=CAPACITY {
        ops::lit::<Word>(&mut b, 0);
    }
}

#[test]
#[should_panic(expected = "DEPTH")]
fn branches_nest_at_most_depth_deep() {
    let mut b = Builder::new();
    let c = ops::lit::<Bool>(&mut b, 1);
    for _ in 0..=DEPTH {
        ops::if_begin(&mut b, c);
    }
}

#[test]
#[expect(clippy::too_many_lines, reason = "one op a line, then each op's node")]
fn every_op_adds_its_node() {
    let mut b = Builder::new();
    let x = ops::lit(&mut b, 1);
    let c = ops::lit::<Bool>(&mut b, 3);
    let k = ops::lit::<Bits<4>>(&mut b, 0x13);
    let arg = ops::arg(&mut b, 2, |m: &Move| &m.d);
    let slot = ops::get(&mut b, ProbeState::IT);
    ops::set(&mut b, ProbeState::IT, slot);
    let k2 = ops::add(&mut b, k, k);
    let s = ops::sub(&mut b, k2, k);
    let m = ops::mul(&mut b, s, k);
    let n = ops::not(&mut b, m);
    ops::xor(&mut b, n, k);
    ops::or(&mut b, c, c);
    ops::ge(&mut b, x, x);
    ops::gt(&mut b, x, x);
    ops::le(&mut b, x, x);
    ops::lt(&mut b, x, x);
    ops::eq(&mut b, arg, arg);
    ops::select(&mut b, c, x, x);
    let var = ops::var_new::<Word>(&mut b);
    ops::var_set(&mut b, var, x);
    ops::call(&mut b, 1);
    ops::raise(&mut b, c);
    ops::unpredictable(&mut b);
    ops::input::<Word>(&mut b, 1);
    assert_eq!(
        b.nodes(),
        [
            konst(1, 32),
            konst(1, 1),
            konst(3, 4),
            node(Op::Arg(2), 4, (0, 0, 0)),
            node(
                Op::Get(u16::try_from(ProbeState::IT.index()).unwrap()),
                8,
                (0, 0, 0)
            ),
            node(
                Op::Set(u16::try_from(ProbeState::IT.index()).unwrap()),
                0,
                (4, 0, 0)
            ),
            binary(BinOp::Add, 4, 2, 2),
            binary(BinOp::Sub, 4, 6, 2),
            binary(BinOp::Mul, 4, 7, 2),
            node(Op::Not, 4, (8, 0, 0)),
            binary(BinOp::Xor, 4, 9, 2),
            binary(BinOp::Or, 1, 1, 1),
            binary(BinOp::LessEqual, 1, 0, 0),
            binary(BinOp::Less, 1, 0, 0),
            binary(BinOp::LessEqual, 1, 0, 0),
            binary(BinOp::Less, 1, 0, 0),
            binary(BinOp::Eq, 1, 3, 3),
            node(Op::Select, 32, (1, 0, 0)),
            node(Op::Var, 32, (0, 0, 0)),
            node(Op::VarSet, 0, (18, 0, 0)),
            node(Op::Call(1), 0, (0, 0, 0)),
            node(Op::Raise, 0, (1, 0, 0)),
            node(Op::Unpredictable, 0, (0, 0, 0)),
            node(Op::Input(1), 32, (0, 0, 0)),
        ]
    );
}

// ---- The state declaration ----

#[test]
fn a_core_state_numbers_its_fields_in_order() {
    assert_eq!(ProbeState::FLAG.index(), 0);
    assert_eq!(ProbeState::WORD.index(), 1);
    assert_eq!(ProbeState::IT.index(), 2);
    assert_eq!(ProbeState::R.base(), 3);
    assert_eq!(ProbeState::R.slot(Reg::new(15)).index(), 18);
    assert_eq!(ProbeState::SHIFT.index(), 19);
    assert_eq!(ProbeState::SLOTS, 20);
}

// ---- Decoding ----

#[test]
fn a_pattern_matches_its_fixed_bits() {
    let p = Pattern::new(0xFF00, 0x4600, 16);
    assert!(p.matches(0x4600) && p.matches(0x46FF));
    assert!(!p.matches(0x4700));
    assert_eq!((p.mask(), p.value(), p.bits()), (0xFF00, 0x4600, 16));
}

static PROBE16: [u16; HALFWORDS] = table16(Probe::INSTRUCTIONS);
#[expect(
    clippy::large_const_arrays,
    reason = "the plan is const-evaluated only: it sizes the statics of the tables"
)]
const PROBE_PLAN: Plan = Plan::new(Probe::INSTRUCTIONS);
static PROBE_FIRST: [u16; PROBE_PLAN.span()] = PROBE_PLAN.first();
static PROBE_GROUPS: [Group; PROBE_PLAN.group_count()] = PROBE_PLAN.groups();
static PROBE_POOL: [u16; PROBE_PLAN.pool_len()] = PROBE_PLAN.pool(Probe::INSTRUCTIONS);
static PROBE: Tables<Probe> = Tables::new(
    Probe::INSTRUCTIONS,
    &PROBE16,
    sim::desc::__private::Wide::new(&PROBE_PLAN, &PROBE_FIRST, &PROBE_GROUPS, &PROBE_POOL),
);

#[test]
fn the_tables_find_each_encoding() {
    let found = PROBE.lookup16(0x46A5).map(|(i, e)| (i.name(), e.name()));
    assert_eq!(found, Some(("Move", "T1")));
    assert!(PROBE.lookup16(0x4500).is_none());
    let found = PROBE
        .lookup32(0xF0F0, 0x0123)
        .map(|(i, e)| (i.name(), e.name()));
    assert_eq!(found, Some(("Wide", "T1")));
    assert!(PROBE.lookup32(0xF0F0, 0x1123).is_none());
    assert!(PROBE.lookup32(0xF0F1, 0x0123).is_none());
    assert!(PROBE.lookup32(0x1234, 0x0123).is_none());
    assert_eq!(PROBE.instructions().len(), 2);
    assert_eq!(PROBE_PLAN.group_count(), 2);
    assert_eq!(PROBE_POOL.len(), 1 + 16);
}

#[test]
fn a_record_holds_the_fields_its_operation_reads_and_its_length() {
    let record = PROBE.decode16(0x46A5).unwrap();
    assert_eq!(record.entry().name(), "Move");
    assert_eq!(record.args(), &[5, 0xA, 0, 0, 0, 0, 0, 0]);
    assert_eq!(record.length(), 2);
    let record = PROBE.decode32(0xF0F0, 0x0123).unwrap();
    assert_eq!(
        (record.entry().name(), record.args()[0], record.length()),
        ("Wide", 0x123, 4)
    );
    assert_eq!(MAX_ARGS, 8);
    let copy: Record<Probe> = record;
    assert_eq!(copy.length(), 4);
}

#[test]
fn a_decode_function_gives_undefined_and_unpredictable() {
    assert_eq!(
        PROBE.decode16(0x46AF).map(|r| r.length()),
        Err(Decode::Unpredictable)
    );
    assert_eq!(
        PROBE.decode32(0xF0F0, 0x0000).map(|r| r.length()),
        Err(Decode::Undefined)
    );
    assert_eq!(
        PROBE.decode16(0x0000).map(|r| r.length()),
        Err(Decode::Undefined)
    );
    assert_eq!(
        PROBE.decode32(0xF0F1, 0x0000).map(|r| r.length()),
        Err(Decode::Undefined)
    );
    let t1 = &<Move as Instruction>::ENTRY.encodings()[0];
    assert_eq!(t1.decode(0x46A5).map(|r| r.args()[1]), Ok(0xA));
}

// ---- The tables and the constructors at run time (coverage doesn't count const evaluation) ----

/// Runs `f` on a thread with the stack a plan of the 32-bit tables needs at run time.
fn with_a_large_stack(f: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .stack_size(256 << 20)
            .spawn_scoped(scope, f)
            .unwrap();
        if let Err(panic) = worker.join() {
            std::panic::resume_unwind(panic);
        }
    });
}

#[test]
fn the_tables_built_at_run_time_are_the_statics() {
    with_a_large_stack(|| {
        assert_eq!(table16(Probe::INSTRUCTIONS), PROBE16);
        let plan = Plan::new(Probe::INSTRUCTIONS);
        assert_eq!(plan.low(), 0xF0F0);
        assert_eq!(plan.first::<{ PROBE_PLAN.span() }>(), PROBE_FIRST);
        assert_eq!(plan.groups::<{ PROBE_PLAN.group_count() }>(), PROBE_GROUPS);
        let pool: [u16; PROBE_PLAN.pool_len()] = plan.pool(Probe::INSTRUCTIONS);
        assert_eq!(pool, PROBE_POOL);
        let only16: &[&InstructionEntry<Probe>] = &[&<Move as Instruction>::ENTRY];
        let plan = Plan::new(only16);
        assert_eq!(
            (plan.span(), plan.group_count(), plan.pool_len()),
            (0, 0, 0)
        );
    });
}

#[test]
#[should_panic(expected = "first: N isn't the span")]
fn a_first_table_of_another_size_panics() {
    let _ = PROBE_PLAN.first::<3>();
}

#[test]
#[should_panic(expected = "groups: N isn't the number of groups")]
fn a_group_table_of_another_size_panics() {
    let _ = PROBE_PLAN.groups::<3>();
}

#[test]
#[should_panic(expected = "pool: N isn't the pool's size")]
fn a_pool_of_another_size_panics() {
    let _: [u16; 3] = PROBE_PLAN.pool(Probe::INSTRUCTIONS);
}

/// A decode function that never decodes.
fn never(insn: u32) -> Decoded<Record<Probe>> {
    let _ = insn;
    Err(Decode::Undefined)
}

const ANY32: Encoding<Probe> = Encoding::new("T1", Pattern::new(0, 0, 32), never);
const ANY16: Encoding<Probe> = Encoding::new("T1", Pattern::new(0, 0, 16), never);
static THIRTY_THREE: [Encoding<Probe>; 33] = [ANY16; 33];
static THIRTY_TWO: [Encoding<Probe>; 32] = [ANY16; 32];
static WIDE_EVERYWHERE: [Encoding<Probe>; 1] = [ANY32];

/// An entry of `encodings`, whose operation is the probe's reset.
fn entry(encodings: &'static [Encoding<Probe>]) -> InstructionEntry<Probe> {
    InstructionEntry::new("probe", Probe::RESET, encodings)
}

/// An encoding that fixes bit `i` of the first halfword above 0xE000.
const fn bit(i: u32) -> Encoding<Probe> {
    let bit = 0xE000 | 1 << i;
    Encoding::new("T1", Pattern::new(bit << 16, bit << 16, 32), never)
}

static ELEVEN: [Encoding<Probe>; 11] = [
    bit(0),
    bit(1),
    bit(2),
    bit(3),
    bit(4),
    bit(5),
    bit(6),
    bit(7),
    bit(8),
    bit(9),
    bit(10),
];

#[test]
#[should_panic(expected = "more instructions, or encodings of one, than a table entry packs")]
fn an_instruction_of_more_than_32_encodings_panics() {
    let _ = table16(&[&entry(&THIRTY_THREE)]);
}

#[test]
#[should_panic(expected = "more encodings than MAX_ENCODINGS")]
fn more_encodings_than_the_tables_hold_panic() {
    let one = entry(&THIRTY_TWO);
    let many = vec![&one; MAX_ENCODINGS / 32 + 1];
    with_a_large_stack(|| drop(Plan::new(&many)));
}

#[test]
#[should_panic(expected = "the 32-bit patterns match more first halfwords than SPAN")]
fn a_32_bit_pattern_of_any_first_halfword_panics() {
    let one = entry(&WIDE_EVERYWHERE);
    with_a_large_stack(|| drop(Plan::new(&[&one])));
}

#[test]
#[should_panic(expected = "more groups of first halfwords than MAX_GROUPS")]
fn more_groups_than_the_tables_hold_panic() {
    // Encoding i fixes bit i of the first halfword: 2^11 sets of encodings among the first halfwords.
    let one = entry(&ELEVEN);
    with_a_large_stack(|| drop(Plan::new(&[&one])));
}

#[test]
fn the_more_specific_pattern_wins_whatever_the_order() {
    static OVERLAPPING: [Encoding<Probe>; 2] = [
        Encoding::new("T1", Pattern::new(0xF000, 0x4000, 16), never),
        Encoding::new("T2", Pattern::new(0xFF00, 0x4600, 16), never),
    ];
    static REVERSED: [Encoding<Probe>; 2] = [
        Encoding::new("T2", Pattern::new(0xFF00, 0x4600, 16), never),
        Encoding::new("T1", Pattern::new(0xF000, 0x4000, 16), never),
    ];
    for encodings in [&OVERLAPPING, &REVERSED] {
        let table = table16(&[&entry(encodings)]);
        let name = |hw: usize| encodings[usize::from(table[hw] & 31)].name();
        assert_eq!((name(0x4612), name(0x4712)), ("T2", "T1"));
    }
}

#[expect(
    clippy::clone_on_copy,
    clippy::cognitive_complexity,
    reason = "the Clone implementations of the Copy types run once, each checked"
)]
#[test]
fn the_types_clone_and_construct_at_run_time() {
    let mut b = Builder::new();
    let v = ops::lit::<Word>(&mut b, 1);
    let var = ops::var_new::<Word>(&mut b);
    let slot = Slot::<Word>::new(3);
    let file = sim::desc::RegisterFile::<Word>::new(4);
    let record = PROBE.decode16(0x46A5).unwrap();
    let ir = Probe::RESET;
    assert_eq!(Clone::clone(&v).index(), v.index());
    assert_eq!(Clone::clone(&var).index(), var.index());
    assert_eq!(Clone::clone(&slot).index(), 3);
    assert_eq!(Clone::clone(&file).base(), 4);
    assert_eq!(Clone::clone(&record).length(), 2);
    assert_eq!(Clone::clone(&ir).nodes(), ir.nodes());
    let pattern = Pattern::new(0xFF00, 0x4600, 16);
    let encoding = Encoding::new("T9", pattern, never);
    assert_eq!((encoding.name(), encoding.pattern()), ("T9", pattern));
    let built = InstructionEntry::new("Built", Probe::RESET, &[]);
    assert_eq!((built.name(), built.encodings().len()), ("Built", 0));
    let erased = <Move as Instruction>::OPERATION.erase_input();
    assert_eq!(erased.nodes(), <Move as Instruction>::OPERATION.nodes());
    let tables = Tables::new(
        Probe::INSTRUCTIONS,
        &PROBE16,
        sim::desc::__private::Wide::new(&PROBE_PLAN, &PROBE_FIRST, &PROBE_GROUPS, &PROBE_POOL),
    );
    assert!(tables.lookup16(0x46A5).is_some());
}
