//! Evaluator: each op against the test state, faults, forward branches, terminators.

use sim_ir::eval::{Abort, Exit, eval};
use sim_ir::*;

use crate::rules::v;
use crate::state::{Event, FAULT_BASE, FAULTING_HELPER, TestState};

fn start(pc: u32) -> Builder {
    let mut b = Builder::new(pc);
    b.instr(pc, 1);
    b
}

fn run(b: Builder, exit: Terminator, s: &mut TestState) -> Result<Exit, Abort<u32>> {
    eval(&b.finish(exit).unwrap(), s)
}

#[test]
fn registers_and_pure_ops() {
    let mut s = TestState::seeded(1);
    s.regs[0] = 0xFFFF_FFF0;
    s.regs[12] = 0x80;
    let mut b = start(0);
    let r0 = b.get_reg(Ty::I32, RegId(0));
    let r12 = b.get_reg(Ty::I8, RegId(12));
    let k = b.constant(Ty::I32, 0x20);
    let sum = b.bin(BinOp::Add, r0, k);
    b.set_reg(RegId(1), sum);
    let ext = b.convert(UnOp::SignExtend, Ty::I32, r12);
    b.set_reg(RegId(2), ext);
    let lt = b.cmp(CmpOp::LtSigned, r0, k);
    b.set_reg(RegId(8), lt);
    let ge = b.cmp(CmpOp::GeUnsigned, k, r0);
    let pick_true = b.select(lt, r0, k);
    let pick_false = b.select(ge, r0, k);
    b.set_reg(RegId(3), pick_true);
    b.set_reg(RegId(4), pick_false);
    assert_eq!(run(b, Terminator::Jump(4), &mut s), Ok(Exit::Jump(4)));
    assert_eq!(&s.regs[1..5], &[0x10, 0xFFFF_FF80, 0xFFFF_FFF0, 0x20]);
    assert_eq!(s.regs[8], 1);
}

#[test]
fn carry_ops_write_only_present_flags() {
    let mut s = TestState::seeded(2);
    let ops = [
        Op::InstrStart { pc: 0, cycles: 1 },
        Op::Const(v(0, Ty::I32), 0xFFFF_FFFF),
        Op::Const(v(1, Ty::I1), 1),
        Op::AddCarry {
            res: v(2, Ty::I32),
            carry: Some(v(3, Ty::I1)),
            overflow: None,
            a: v(0, Ty::I32),
            b: v(0, Ty::I32),
            carry_in: v(1, Ty::I1),
        },
        Op::SubBorrow {
            res: v(4, Ty::I32),
            borrow: None,
            overflow: Some(v(5, Ty::I1)),
            a: v(2, Ty::I32),
            b: v(0, Ty::I32),
            borrow_in: v(1, Ty::I1),
        },
        Op::SetReg(RegId(0), v(2, Ty::I32)),
        Op::SetReg(RegId(8), v(3, Ty::I1)),
        Op::SetReg(RegId(1), v(4, Ty::I32)),
        Op::SetReg(RegId(9), v(5, Ty::I1)),
    ];
    let block = Block::replay(0, ops, Terminator::Trap(TrapId(5))).unwrap();
    assert_eq!(eval(&block, &mut s), Ok(Exit::Trap(TrapId(5))));
    assert_eq!(
        (s.regs[0], s.regs[8], s.regs[1], s.regs[9]),
        (0xFFFF_FFFF, 1, 0xFFFF_FFFF, 0)
    );
}

#[test]
fn loads_extend_and_stores_truncate() {
    let mut s = TestState::seeded(3);
    let mut b = start(0);
    let a = b.constant(Ty::I32, 0x2000_0000);
    let v = b.constant(Ty::I32, 0x1234_89AB);
    b.store(a, v, Size::Word, (AccessKind::Stack, false));
    let sb = b.load_signed(Ty::I32, a, Size::Byte, (AccessKind::Data, false));
    let ub = b.load(Ty::I16, a, Size::Byte, (AccessKind::Data, false));
    let sh = b.load_signed(Ty::I64, a, Size::Half, (AccessKind::Data, false));
    let w = b.load(Ty::I32, a, Size::Word, (AccessKind::VectorFetch, false));
    let a2 = b.constant(Ty::I32, 0x2000_0010);
    b.store(a2, w, Size::Half, (AccessKind::Data, false));
    b.set_reg(RegId(0), sb);
    b.set_reg(RegId(13), ub);
    b.set_reg(RegId(14), sh);
    b.set_reg(RegId(1), w);
    assert_eq!(
        run(b, Terminator::Wait(WaitKind(1)), &mut s),
        Ok(Exit::Wait(WaitKind(1)))
    );
    assert_eq!(
        (s.regs[0], s.regs[13], s.regs[14], s.regs[1]),
        (0xFFFF_FFAB, 0xAB, 0xFFFF_FFFF_FFFF_89AB, 0x1234_89AB)
    );
    assert_eq!(
        s.log.last(),
        Some(&Event::Store(
            0x2000_0010,
            Size::Half,
            0x1234_89AB,
            (AccessKind::Data, false)
        ))
    );
    assert_eq!(s.mem.get(&0x2000_0012), None);
}

#[test]
fn faults_stop_the_block_at_the_faulting_instruction() {
    let fault_at = |op: fn(&mut Builder, Val)| {
        let mut s = TestState::seeded(4);
        s.regs[1] = 0;
        let mut b = start(0x100);
        let one = b.constant(Ty::I32, 1);
        b.set_reg(RegId(0), one);
        b.instr(0x102, 2);
        let bad = b.constant(Ty::I32, u64::from(FAULT_BASE) + 8);
        op(&mut b, bad);
        b.set_reg(RegId(1), one);
        let r = run(b, Terminator::Jump(0x104), &mut s);
        assert_eq!((s.regs[0], s.regs[1]), (1, 0));
        r
    };
    let addr = FAULT_BASE + 8;
    let load = |b: &mut Builder, a| {
        let _ = b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false));
    };
    assert_eq!(
        fault_at(load),
        Err(Abort {
            pc: 0x102,
            fault: addr
        })
    );
    let store = |b: &mut Builder, a| b.store(a, a, Size::Word, (AccessKind::Data, false));
    assert_eq!(
        fault_at(store),
        Err(Abort {
            pc: 0x102,
            fault: addr
        })
    );
    let helper = |b: &mut Builder, _| b.call(FAULTING_HELPER, &[]);
    assert_eq!(
        fault_at(helper),
        Err(Abort {
            pc: 0x102,
            fault: 0xDEAD
        })
    );
}

#[test]
fn helpers_receive_arguments_and_may_return_nothing() {
    let mut s = TestState::seeded(7);
    let mut b = start(0);
    let x = b.constant(Ty::I8, 0x7F);
    b.call(HelperId(3), &[x]);
    let r = b.call_ret(Ty::I8, HelperId(4), &[x, x]);
    b.set_reg(RegId(12), r);
    run(b, Terminator::Jump(0), &mut s).unwrap();
    assert!(matches!(&s.log[0], Event::Helper(HelperId(3), args, _) if args == &[0x7F]));
    assert!(s.regs[12] <= 0xFF);
}

#[test]
fn forward_branches_skip_to_their_label() {
    let mut s = TestState::seeded(8);
    let mut b = start(0);
    let t = b.constant(Ty::I1, 1);
    let f = b.constant(Ty::I1, 0);
    let inner = b.label();
    let outer = b.label();
    let one = b.constant(Ty::I32, 1);
    let two = b.constant(Ty::I32, 2);
    b.branch_if(f, inner);
    b.set_reg(RegId(0), one);
    b.branch_if(t, outer);
    b.set_reg(RegId(1), one);
    b.bind(inner);
    b.set_reg(RegId(2), one);
    b.bind(outer);
    b.set_reg(RegId(3), two);
    let exit = |cond| Terminator::Branch {
        cond,
        taken: 0x10,
        not_taken: 0x20,
    };
    let block = b.clone().finish(exit(t)).unwrap();
    s.regs[1] = 9;
    s.regs[2] = 9;
    assert_eq!(eval(&block, &mut s), Ok(Exit::Jump(0x10)));
    assert_eq!(&s.regs[0..4], &[1, 9, 9, 2]);
    let not_taken = b.finish(exit(f)).unwrap();
    assert_eq!(eval(&not_taken, &mut s), Ok(Exit::Jump(0x20)));
}

#[test]
fn a_branch_not_taken_runs_through_its_label() {
    let mut s = TestState::seeded(9);
    let mut b = start(0);
    let f = b.constant(Ty::I1, 0);
    let skip = b.label();
    let one = b.constant(Ty::I32, 1);
    let two = b.constant(Ty::I32, 2);
    b.branch_if(f, skip);
    b.set_reg(RegId(0), one);
    b.bind(skip);
    b.set_reg(RegId(1), two);
    assert_eq!(run(b, Terminator::Jump(4), &mut s), Ok(Exit::Jump(4)));
    assert_eq!(&s.regs[0..2], &[1, 2]);
}

#[test]
fn indirect_exit_uses_the_low_32_bits() {
    let mut s = TestState::seeded(9);
    let mut b = start(0);
    let t = b.constant(Ty::I32, 0x0800_0101);
    assert_eq!(
        run(b, Terminator::Indirect(t), &mut s),
        Ok(Exit::Indirect(0x0800_0101))
    );
}
