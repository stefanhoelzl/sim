//! Passes: targeted removal/folding cases, and the property that every pass preserves evaluator results
//! (exit or fault, registers, memory, helper calls with the register file they saw).

use sim_ir::eval::eval;
use sim_ir::passes::{eliminate_dead, fold_constants};
use sim_ir::*;

use crate::rules::v;
use crate::state::TestState;

fn start() -> Builder {
    let mut b = Builder::new(0);
    b.instr(0, 1);
    b
}

fn optimized(b: Builder, exit: Terminator) -> Block {
    let mut block = b.finish(exit).unwrap();
    optimize(&mut block);
    block.assert_well_formed();
    block
}

#[test]
fn overwritten_flags_are_removed() {
    // Two ADDS in a row: the first instruction's flags are overwritten, its result is not.
    let mut b = start();
    let x = b.get_reg(Ty::I32, RegId(0));
    let cin = b.get_reg(Ty::I1, RegId(9));
    let (s1, c1, v1) = b.add_carry(x, x, cin);
    b.set_reg(RegId(1), s1);
    b.set_reg(RegId(8), c1);
    b.set_reg(RegId(10), v1);
    b.instr(2, 1);
    let (s2, c2, v2) = b.add_carry(s1, x, cin);
    b.set_reg(RegId(2), s2);
    b.set_reg(RegId(8), c2);
    b.set_reg(RegId(10), v2);
    let block = optimized(b, Terminator::Jump(4));
    let first = Op::AddCarry {
        res: s1,
        carry: None,
        overflow: None,
        a: x,
        b: x,
        carry_in: cin,
    };
    assert_eq!(block.ops()[3], first);
    assert_eq!(block.ops()[4], Op::SetReg(RegId(1), s1));
    assert_eq!(block.ops()[5], Op::InstrStart { pc: 2, cycles: 1 });
    assert_eq!(block.ops().len(), 10);
}

#[test]
fn partially_used_flags_keep_only_live_outputs() {
    let mut b = start();
    let x = b.get_reg(Ty::I32, RegId(0));
    let cin = b.constant(Ty::I1, 0);
    let (_, borrow, _) = b.sub_borrow(x, x, cin);
    b.set_reg(RegId(8), borrow);
    let (_, _, overflow) = b.add_carry(x, x, cin);
    let (sum, _, _) = b.add_carry(x, x, cin);
    b.set_reg(RegId(1), sum);
    let (_, _, _) = b.add_carry(x, x, cin);
    let block = optimized(
        b,
        Terminator::Branch {
            cond: overflow,
            taken: 0,
            not_taken: 4,
        },
    );
    assert!(matches!(
        block.ops()[3],
        Op::SubBorrow {
            borrow: Some(_),
            overflow: None,
            ..
        }
    ));
    assert!(matches!(
        block.ops()[5],
        Op::AddCarry {
            carry: None,
            overflow: Some(_),
            ..
        }
    ));
    assert!(matches!(
        block.ops()[6],
        Op::AddCarry {
            carry: None,
            overflow: None,
            ..
        }
    ));
    assert_eq!(block.ops().len(), 8);
}

#[test]
fn reads_and_side_effects_keep_earlier_writes() {
    let barriers: [fn(&mut Builder, Val); 4] = [
        |b, v| {
            let _ = b.load(Ty::I32, v, Size::Word, (AccessKind::Data, false));
        },
        |b, v| b.store(v, v, Size::Word, (AccessKind::Data, false)),
        |b, _| b.call(HelperId(0), &[]),
        |b, _| {
            let c = b.constant(Ty::I1, 1);
            let l = b.label();
            b.branch_if(c, l);
            b.bind(l);
        },
    ];
    for barrier in barriers {
        let mut b = start();
        let v = b.constant(Ty::I32, 0x2000_0000);
        b.set_reg(RegId(0), v);
        barrier(&mut b, v);
        b.set_reg(RegId(0), v);
        let block = optimized(b, Terminator::Jump(0));
        let writes = block
            .ops()
            .iter()
            .filter(|op| matches!(op, Op::SetReg(..)))
            .count();
        assert_eq!(writes, 2, "{block:?}");
    }
    // A live read keeps the write; a dead read does not.
    let mut b = start();
    let v = b.constant(Ty::I32, 1);
    b.set_reg(RegId(0), v);
    let live = b.get_reg(Ty::I32, RegId(0));
    let _dead = b.get_reg(Ty::I32, RegId(0));
    b.set_reg(RegId(0), v);
    b.instr(4, 1);
    let label = b.label();
    b.bind(label);
    let block = optimized(b, Terminator::Indirect(live));
    assert_eq!(block.ops().len(), 7);
    // Without a read, labels do not keep earlier writes (the later write happens on every path).
    let mut b = start();
    let v = b.constant(Ty::I32, 1);
    b.set_reg(RegId(0), v);
    let label = b.label();
    b.bind(label);
    b.set_reg(RegId(0), v);
    let block = optimized(b, Terminator::Jump(0));
    assert_eq!(block.ops().len(), 4);
}

/// A block may stop at the start of the instruction after one with a memory access or helper call (an exit
/// request ends the block after the requesting instruction): writes after the access survive an overwrite
/// by a later instruction; without the access they do not.
#[test]
fn writes_after_an_access_survive_the_next_instruction() {
    let accesses: [fn(&mut Builder, Val); 4] = [
        |b, v| {
            let _ = b.load(Ty::I32, v, Size::Word, (AccessKind::Data, false));
        },
        |b, v| b.store(v, v, Size::Word, (AccessKind::Data, false)),
        |b, _| b.call(HelperId(0), &[]),
        |_, _| {},
    ];
    for (i, access) in accesses.into_iter().enumerate() {
        let mut b = start();
        let v = b.constant(Ty::I32, 0x2000_0000);
        access(&mut b, v);
        b.set_reg(RegId(0), v);
        b.instr(2, 1);
        b.set_reg(RegId(0), v);
        b.instr(4, 1);
        b.set_reg(RegId(0), v);
        let block = optimized(b, Terminator::Jump(0));
        let writes = block
            .ops()
            .iter()
            .filter(|op| matches!(op, Op::SetReg(..)))
            .count();
        // The second instruction's write is overwritten in every case (no access in it).
        assert_eq!(writes, if i < 3 { 2 } else { 1 }, "{block:?}");
    }
}

#[test]
fn constants_fold_through_binary_unary_and_comparison_ops() {
    let mut b = start();
    let x = b.constant(Ty::I32, 6);
    let r = b.get_reg(Ty::I32, RegId(0));
    let y = b.bin(BinOp::Mul, x, x);
    let not_const = b.bin(BinOp::Add, y, r);
    let z = b.un(UnOp::Clz, y);
    let c = b.cmp(CmpOp::GtUnsigned, z, x);
    let w = b.convert(UnOp::Truncate, Ty::I8, z);
    b.set_reg(RegId(1), not_const);
    b.set_reg(RegId(8), c);
    b.set_reg(RegId(12), w);
    let mut block = b.finish(Terminator::Jump(0)).unwrap();
    fold_constants(&mut block);
    block.assert_well_formed();
    assert_eq!(block.ops()[3], Op::Const(y, 36));
    assert!(matches!(block.ops()[4], Op::Bin(..)));
    assert_eq!(block.ops()[5], Op::Const(z, 26));
    assert_eq!(block.ops()[6], Op::Const(c, 1));
    assert_eq!(block.ops()[7], Op::Const(w, 26));
    eliminate_dead(&mut block);
    assert_eq!(block.ops().len(), 9);
}

#[test]
fn value_indices_need_not_be_dense_or_ordered() {
    let (hi, lo) = (v(9, Ty::I32), v(2, Ty::I32));
    let ops = [
        Op::InstrStart { pc: 0, cycles: 1 },
        Op::Const(hi, 3),
        Op::Const(lo, 4),
        Op::SetReg(RegId(0), lo),
    ];
    let mut block = Block::replay(0, ops, Terminator::Indirect(hi)).unwrap();
    let mut s = TestState::seeded(0);
    assert_eq!(eval(&block, &mut s), Ok(sim_ir::eval::Exit::Indirect(3)));
    assert_eq!(s.regs[0], 4);
    let before = block.clone();
    optimize(&mut block);
    assert_eq!(block, before);
}
