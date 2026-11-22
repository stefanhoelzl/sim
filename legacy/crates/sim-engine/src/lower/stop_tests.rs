//! The values a `Resume` exit carries (`stop.rs`, tail-less Stop): the interpreter re-reads what a register still
//! holds and recomputes constants and pure ops of re-read values; generated code spills only the rest.
#![forbid(unsafe_code)]

use sim_ir::{AccessKind, BinOp, Block, Builder, CmpOp, HelperId, Op, RegId, Terminator, Ty, Val};
use sim_types::Size;

use super::stop::{self, Track};

type Carried = stop::Carried<RegId>;
type Source = stop::Source<RegId>;
use crate::interp::Reread;
use crate::plan::value_count;

const PC: u32 = 0x100;
const R0: RegId = RegId(0);
const R1: RegId = RegId(1);
const R2: RegId = RegId(2);
const R3: RegId = RegId(3);

/// A word load at a constant address (an MMIO-like slow op).
fn load(b: &mut Builder) -> Val {
    let addr = b.constant(Ty::I32, 0x4000_0000);
    b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false))
}

/// [`Carried`] of a `Resume` exit after op `at` of `block`, tracked op by op as the lowering does.
fn carried(block: &Block, at: usize) -> Carried {
    let mut track = Track::new(value_count(block));
    for (i, op) in block.ops()[..=at].iter().enumerate() {
        track.op(i, op);
    }
    track.carried(block.ops(), block.exit(), at)
}

/// The index of the last op of `block` that `f` matches.
fn last(block: &Block, f: impl Fn(&Op) -> bool) -> usize {
    block.ops().iter().rposition(f).unwrap()
}

/// The index of the op of `block` that defines `v`.
fn def(block: &Block, v: Val) -> usize {
    let mut at = None;
    for (i, op) in block.ops().iter().enumerate() {
        op.for_each_def(|d| {
            if d == v {
                at = Some(i);
            }
        });
    }
    at.unwrap()
}

/// The source of `v` recomputed by its op in `block`.
fn recomputed(block: &Block, v: Val) -> Source {
    Source::Op(Reread::op(&block.ops()[def(block, v)]).unwrap())
}

/// The slow op's result comes from the frame (no spill); a register value, a constant and a pure op of the two
/// are re-read, in op order, with the inputs of the pure op.
#[test]
fn register_values_constants_and_pure_ops_of_them_are_reread() {
    let mut b = Builder::new(PC);
    b.instr(PC, 1);
    let a = b.get_reg(Ty::I32, R0);
    let four = b.constant(Ty::I32, 4);
    let sum = b.bin(BinOp::Add, a, four);
    let x = load(&mut b);
    b.set_reg(R1, sum);
    b.set_reg(R2, x);
    b.set_reg(R3, a);
    let block = b.finish(Terminator::Jump(PC + 2)).unwrap();
    let at = def(&block, x);
    let want = Carried {
        spilled: vec![],
        reread: vec![
            (a, Source::Reg(R0)),
            (four, recomputed(&block, four)),
            (sum, recomputed(&block, sum)),
            (x, Source::Result),
        ],
    };
    assert_eq!(carried(&block, at), want);
}

/// A value written to a register is re-read from it; a value of a register the instruction wrote after reading
/// it, and a pure op of a value that is not re-read, are spilled.
#[test]
fn written_registers_hold_the_written_value_only() {
    let mut b = Builder::new(PC);
    b.instr(PC, 1);
    let old = b.get_reg(Ty::I32, R0);
    let first = load(&mut b);
    b.set_reg(R0, first);
    let one = b.constant(Ty::I32, 1);
    let next = b.bin(BinOp::Add, old, one);
    let x = load(&mut b);
    b.set_reg(R2, old);
    b.set_reg(R3, first);
    b.set_reg(R2, next);
    b.set_reg(R3, x);
    let block = b.finish(Terminator::Jump(PC + 2)).unwrap();
    let at = def(&block, x);
    let want = Carried {
        spilled: vec![old, next],
        reread: vec![(first, Source::Reg(R0)), (x, Source::Result)],
    };
    assert_eq!(carried(&block, at), want);
}

/// A register written inside a conditional region may still hold its old value: neither is re-read from it.
#[test]
fn conditional_register_writes_hold_nothing() {
    let mut b = Builder::new(PC);
    b.instr(PC, 1);
    let old = b.get_reg(Ty::I32, R0);
    let first = load(&mut b);
    let zero = b.constant(Ty::I32, 0);
    let cond = b.cmp(CmpOp::Eq, first, zero);
    let skip = b.label();
    b.branch_if(cond, skip);
    b.set_reg(R0, first);
    b.bind(skip);
    let x = load(&mut b);
    b.set_reg(R1, old);
    b.set_reg(R2, first);
    b.set_reg(R3, x);
    let block = b.finish(Terminator::Jump(PC + 2)).unwrap();
    let at = def(&block, x);
    assert_eq!(carried(&block, at).spilled, [old, first]);
}

/// A helper call may write any register: after one (also as the slow op), no register value is re-read.
#[test]
fn helper_calls_end_register_rereads() {
    for slow_helper in [false, true] {
        let mut b = Builder::new(PC);
        b.instr(PC, 1);
        let a = b.get_reg(Ty::I32, R0);
        b.call(HelperId(0), &[]);
        if !slow_helper {
            load(&mut b);
        }
        b.set_reg(R1, a);
        let block = b.finish(Terminator::Jump(PC + 2)).unwrap();
        let at = last(&block, |op| {
            matches!(op, Op::Helper { .. } | Op::Load { .. })
        });
        let got = carried(&block, at);
        assert_eq!(
            (got.spilled, got.reread),
            (vec![a], vec![]),
            "{slow_helper}"
        );
    }
}

/// After the block's last instruction the terminator's value is carried too; values of earlier instructions
/// count, values of the rest itself and a terminator after a later instruction do not.
#[test]
fn the_rest_and_the_terminator_after_the_last_instruction_are_carried() {
    let mut b = Builder::new(PC);
    b.instr(PC, 1);
    let early = b.get_reg(Ty::I32, R0);
    let x = load(&mut b);
    let doubled = b.bin(BinOp::Add, x, x);
    b.set_reg(R1, doubled);
    b.instr(PC + 2, 1);
    let y = load(&mut b);
    b.set_reg(R2, y);
    let block = b.finish(Terminator::Indirect(early)).unwrap();
    let first = carried(&block, def(&block, x));
    assert_eq!(
        (first.spilled, first.reread),
        (vec![], vec![(x, Source::Result)])
    );
    let second = carried(&block, def(&block, y));
    let want = Carried {
        spilled: vec![],
        reread: vec![(early, Source::Reg(R0)), (y, Source::Result)],
    };
    assert_eq!(second, want);
}

/// A register read again holds the newer read's value; a value used twice is carried once; unary ops, compares
/// and selects of re-read values are recomputed.
#[test]
fn every_pure_op_kind_of_reread_values_is_recomputed() {
    let mut b = Builder::new(PC);
    b.instr(PC, 1);
    let a = b.get_reg(Ty::I32, R0);
    let c = b.get_reg(Ty::I32, R1);
    let not = b.un(sim_ir::UnOp::Not, a);
    let lt = b.cmp(CmpOp::LtUnsigned, a, c);
    let pick = b.select(lt, not, c);
    let x = load(&mut b);
    b.set_reg(R2, pick);
    b.set_reg(R3, pick);
    b.set_reg(R0, x);
    let block = b.finish(Terminator::Jump(PC + 2)).unwrap();
    let got = carried(&block, def(&block, x));
    let want = Carried {
        spilled: vec![],
        reread: vec![
            (a, Source::Reg(R0)),
            (c, Source::Reg(R1)),
            (not, recomputed(&block, not)),
            (lt, recomputed(&block, lt)),
            (pick, recomputed(&block, pick)),
            (x, Source::Result),
        ],
    };
    assert_eq!(got, want);
}
