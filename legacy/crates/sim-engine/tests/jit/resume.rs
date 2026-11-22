//! Tail-less Stop: after a stop request the interpreter runs the rest of the instruction with the values generated
//! code spilled and the values it re-reads itself (a register that still holds the value, a constant, a pure op
//! of re-read values). Each body below makes one of these choices matter: a value re-read where it must be
//! spilled, or not re-read where it must be, gives another register value than the evaluator's.

use sim_engine::Exit;
use sim_ir::{AccessKind, BinOp, Builder, CmpOp, RegId, Size, Terminator, Ty, UnOp, Val};

use crate::diff::{CONFIGS, actual, differences, expected};
use crate::support::{ENTRY, EXIT_HELPER, MMIO, seeded_regs};

/// An address whose access requests an exit, and one whose access does not.
const EXITING: u64 = MMIO as u64 + 0xF0;
const QUIET: u64 = MMIO as u64 + 0x10;

fn load_from(b: &mut Builder, addr: u64) -> Val {
    let a = b.constant(Ty::I32, addr);
    b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false))
}

/// First instructions: a register value read before the stop (also one the instruction overwrote before it), a
/// value written to a register (also conditionally, the write skipped; more in [`more_bodies`]), a
/// register value across a helper call that writes r0, and constants and every kind of pure op of register
/// values.
fn bodies() -> [fn(&mut Builder); 6] {
    [
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            load_from(b, EXITING);
            b.set_reg(RegId(1), r0);
        },
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            let nine = b.constant(Ty::I32, 9);
            b.set_reg(RegId(0), nine);
            load_from(b, EXITING);
            b.set_reg(RegId(1), r0);
        },
        |b| {
            let x = load_from(b, QUIET);
            b.set_reg(RegId(2), x);
            let y = load_from(b, EXITING);
            b.set_reg(RegId(3), x);
            b.set_reg(RegId(4), y);
        },
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            let x = load_from(b, QUIET);
            let always = b.cmp(CmpOp::Eq, r0, r0);
            let skip = b.label();
            b.branch_if(always, skip);
            b.set_reg(RegId(2), x);
            b.bind(skip);
            load_from(b, EXITING);
            b.set_reg(RegId(3), x);
        },
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            b.call(EXIT_HELPER, &[]);
            b.set_reg(RegId(1), r0);
        },
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            let r1 = b.get_reg(Ty::I32, RegId(1));
            let five = b.constant(Ty::I32, 5);
            let sum = b.bin(BinOp::Add, r0, five);
            let not = b.un(UnOp::Not, r1);
            let lt = b.cmp(CmpOp::LtUnsigned, r0, r1);
            let pick = b.select(lt, sum, not);
            load_from(b, EXITING);
            b.set_reg(RegId(2), sum);
            b.set_reg(RegId(3), pick);
            b.set_reg(RegId(4), five);
        },
    ]
}

/// More first instructions: a register write in nested conditional regions whose inner label is placed first,
/// before the stop; the result of the slow op that stops (the interpreter takes it from the frame) of a helper
/// (wider than its type) and of a sign-extended byte load.
fn more_bodies() -> [fn(&mut Builder); 3] {
    [
        |b| {
            let r0 = b.get_reg(Ty::I32, RegId(0));
            let r1 = b.get_reg(Ty::I32, RegId(1));
            let x = load_from(b, QUIET);
            let lt = b.cmp(CmpOp::LtUnsigned, r0, r1);
            let ge = b.cmp(CmpOp::GeUnsigned, r0, r1);
            let (outer, inner) = (b.label(), b.label());
            b.branch_if(lt, outer);
            b.branch_if(ge, inner);
            b.set_reg(RegId(2), x);
            b.bind(inner);
            b.set_reg(RegId(3), x);
            b.bind(outer);
            load_from(b, EXITING);
            b.set_reg(RegId(4), x);
        },
        |b| {
            let v = b.call_ret(Ty::I32, EXIT_HELPER, &[]);
            let all = b.constant(Ty::I32, 0xFFFF_FFFF);
            let below = b.cmp(CmpOp::LtUnsigned, v, all);
            let pick = b.select(below, all, v);
            b.set_reg(RegId(1), v);
            b.set_reg(RegId(2), pick);
        },
        |b| {
            let a = b.constant(Ty::I32, EXITING);
            let x = b.load_signed(Ty::I32, a, Size::Byte, (AccessKind::Data, false));
            b.set_reg(RegId(1), x);
        },
    ]
}

/// Every body ends the run after its instruction with the evaluator's registers, in every configuration.
#[test]
fn resumes_reread_exactly_what_the_registers_still_hold() {
    for (i, body) in bodies().into_iter().chain(more_bodies()).enumerate() {
        for seed in [2, 3] {
            let mut b = Builder::new(ENTRY);
            b.instr(ENTRY, 2);
            body(&mut b);
            b.instr(ENTRY + 4, 3);
            let seven = b.constant(Ty::I32, 7);
            b.set_reg(RegId(5), seven);
            let block = b.finish(Terminator::Jump(ENTRY + 8)).unwrap();
            let regs = seeded_regs(seed);
            let want = expected(&block, &regs);
            assert_eq!(
                (&want.exit, want.pc),
                (&Exit::ExitRequested, ENTRY + 4),
                "body {i}"
            );
            for config in CONFIGS {
                let d = differences(&actual(&block, &regs, config), &want);
                assert!(d.is_empty(), "body {i}, seed {seed}, {config:?}: {d}");
            }
        }
    }
}

/// A stop in the block's last instruction whose rest has no effect needs no resume: generated code exits at once
/// with the terminator's word (a constant jump, a trap, a wait), as the evaluator does, in every configuration.
#[test]
fn inert_stops_in_the_last_instruction_exit_with_the_terminator() {
    let exits = [
        Terminator::Jump(ENTRY + 4),
        Terminator::Trap(sim_ir::TrapId(3)),
        Terminator::Wait(sim_ir::WaitKind(1)),
    ];
    for (i, exit) in exits.into_iter().enumerate() {
        let mut b = Builder::new(ENTRY);
        b.instr(ENTRY, 2);
        load_from(&mut b, EXITING);
        let block = b.finish(exit).unwrap();
        let regs = seeded_regs(4);
        let want = expected(&block, &regs);
        for config in CONFIGS {
            let d = differences(&actual(&block, &regs, config), &want);
            assert!(d.is_empty(), "exit {i}, {config:?}: {d}");
        }
    }
}

/// A fault in the rest of an instruction after a stop (a faulting helper, a constant unmapped address) is the
/// fault of that instruction, after the rest's earlier register writes.
#[test]
fn faults_after_a_stop_fault_the_instruction() {
    let rests: [fn(&mut Builder); 2] = [
        |b| b.call(crate::support::FAULTING_HELPER, &[]),
        |b| {
            load_from(b, u64::from(crate::support::FAULT_BASE));
        },
    ];
    for (i, rest) in rests.into_iter().enumerate() {
        let mut b = Builder::new(ENTRY);
        b.instr(ENTRY, 2);
        let x = load_from(&mut b, EXITING);
        b.set_reg(RegId(1), x);
        rest(&mut b);
        b.instr(ENTRY + 4, 3);
        let seven = b.constant(Ty::I32, 7);
        b.set_reg(RegId(1), seven);
        let block = b.finish(Terminator::Jump(ENTRY + 8)).unwrap();
        let regs = seeded_regs(5);
        let want = expected(&block, &regs);
        assert!(matches!(want.exit, Exit::Fault(_)), "rest {i}: {want:?}");
        assert_eq!(want.pc, ENTRY, "rest {i}");
        for config in CONFIGS {
            let d = differences(&actual(&block, &regs, config), &want);
            assert!(d.is_empty(), "rest {i}, {config:?}: {d}");
        }
    }
}

/// A stop in the block's last instruction re-reads the terminator's value (an indirect jump to a register value)
/// when the rest of the instruction has an effect.
#[test]
fn resumes_in_the_last_instruction_reread_the_terminators_value() {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 2);
    let target = b.get_reg(Ty::I32, RegId(0));
    let x = load_from(&mut b, EXITING);
    b.set_reg(RegId(1), x);
    let block = b.finish(Terminator::Indirect(target)).unwrap();
    let regs = seeded_regs(4);
    let want = expected(&block, &regs);
    for config in CONFIGS {
        let d = differences(&actual(&block, &regs, config), &want);
        assert!(d.is_empty(), "{config:?}: {d}");
    }
}
