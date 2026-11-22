//! Block formation: block ends, length caps, fetch failures, IT blocks, conditional exits and ITSTATE.

use sim_ir::{Op, Terminator};
use sim_isa::TranslateError;
use sim_isa_thumb::{CostClass, Helper, ItState, Thumb, Trap, UsageFault, Wait, Width};

use crate::cpu::{
    Cpu, DISTINCT, Outcome, distinct_cycles, exec, translate, translate_at, translate_at_with,
};

pub(crate) const PC: u32 = 0x0800_0000;

/// A CPU with `code` at [`PC`], SP in RAM and the T bit set.
pub(crate) fn cpu(code: &[u16]) -> Cpu {
    let mut regs = [0; 16];
    regs[13] = 0x2000_1000;
    regs[15] = PC;
    let mut cpu = Cpu::new(regs, 1 << 24);
    cpu.write_halfwords(PC, code);
    cpu
}

fn starts(t: &sim_ir::Translation) -> usize {
    t.block
        .ops()
        .iter()
        .filter(|op| matches!(op, Op::InstrStart { .. }))
        .count()
}

#[test]
fn arm_state_raises_invstate_without_fetching() {
    let mut c = cpu(&[0x2001]);
    c.thumb = false;
    let (outcome, t) = exec(&mut c, 64);
    let invstate = Trap::Usage(sim_isa_thumb::UsageFault::InvState);
    assert_eq!((outcome, t.len), (Outcome::Exception(invstate), 0));
    assert_eq!(c.regs[0], 0, "nothing executed");
}

#[test]
fn a_block_runs_up_to_its_branch() {
    // movs r0, #1; adds r0, #2; b .
    let mut c = cpu(&[0x2001, 0x3002, 0xE7FE]);
    let (outcome, t) = exec(&mut c, 64);
    assert_eq!((outcome, t.len, starts(&t)), (Outcome::Completed, 6, 3));
    assert_eq!((c.regs[0], c.regs[15]), (3, PC + 4));
    assert_eq!(t.block.exit(), Terminator::Jump(PC + 4));
}

#[test]
fn max_instrs_caps_the_block() {
    let c = cpu(&[0xBF00; 8]);
    let t = translate_at(&c, 3);
    assert_eq!((t.len, t.block.exit()), (6, Terminator::Jump(PC + 6)));
}

#[test]
fn fetch_failures() {
    let fail_at = |limit: u32| move |a: u32| (a < PC + limit).then_some(0xF3AF);
    // The first instruction cannot be fetched (also its second halfword).
    let fetch = |limit| translate(&mut fail_at(limit), PC, ItState::NONE, 8);
    assert_eq!(fetch(0), Err(TranslateError::Fetch { addr: PC }));
    assert_eq!(fetch(2), Err(TranslateError::Fetch { addr: PC + 2 }));
    // A later instruction cannot be fetched: the block ends before it (nop.w = f3af 8000).
    let mut code = |a: u32| (a < PC + 4).then(|| [0xF3AF, 0x8000][(a / 2 % 2) as usize]);
    let t = translate(&mut code, PC, ItState::NONE, 8).unwrap();
    assert_eq!((t.len, t.block.exit()), (4, Terminator::Jump(PC + 4)));
}

#[test]
fn an_it_block_is_not_split() {
    // nop; ite eq; moveq r1, #1; movne r1, #2: with room for 3, the block ends before the IT.
    let c = cpu(&[0xBF00, 0xBF0C, 0x2101, 0x2102]);
    assert_eq!(translate_at(&c, 3).len, 2);
    assert_eq!(translate_at(&c, 4).len, 8);
    // At the block start the IT instruction is translated even if the block cannot hold it.
    let mut c = cpu(&[0xBF0C, 0x2101, 0x2102]);
    let (_, t) = exec(&mut c, 1);
    assert_eq!((t.len, c.it), (2, 0x0C));
}

#[test]
fn it_conditions_select_the_executed_instructions() {
    // cmp r0, #0; ite eq; moveq r1, #1; movne r1, #2
    for (r0, r1) in [(0, 1), (5, 2)] {
        let mut c = cpu(&[0x2800, 0xBF0C, 0x2101, 0x2102, 0xE7FE]);
        c.regs[0] = r0;
        let (outcome, t) = exec(&mut c, 64);
        assert_eq!((outcome, c.regs[1], c.it), (Outcome::Completed, r1, 0));
        assert_eq!(t.len, 10);
    }
}

#[test]
fn conditional_pop_pc_branches_only_when_the_condition_holds() {
    // it eq; popeq {r4, pc}
    for (z, pc, sp) in [
        (true, 0x0800_1000, 0x2000_1008),
        (false, PC + 4, 0x2000_1000),
    ] {
        let mut c = cpu(&[0xBF08, 0xBD10]);
        c.write_bytes(0x2000_1000, &[4, 0, 0, 0, 0x01, 0x10, 0x00, 0x08]);
        c.z = z;
        let (outcome, t) = exec(&mut c, 64);
        assert_eq!(
            (outcome, c.regs[15], c.regs[13]),
            (Outcome::Completed, pc, sp)
        );
        assert!(matches!(t.block.exit(), Terminator::Indirect(_)));
    }
}

#[test]
fn conditional_direct_and_exchange_branches() {
    // it ne; bne . (B T2 at the end of an IT block)
    let mut c = cpu(&[0xBF18, 0xE7FE]);
    let (_, t) = exec(&mut c, 64);
    assert!(
        matches!(t.block.exit(), Terminator::Branch { taken, not_taken, .. } if taken == PC + 2 && not_taken == PC + 4)
    );
    assert_eq!(c.regs[15], PC + 2);
    // it eq; bxeq lr, not taken
    let mut c = cpu(&[0xBF08, 0x4770]);
    c.regs[14] = 0x0800_0201;
    assert_eq!(exec(&mut c, 64).0, Outcome::Completed);
    assert_eq!(c.regs[15], PC + 4);
}

#[test]
fn conditional_traps_use_the_trap_helper() {
    // it eq; svceq #0 / it eq; udfeq #0
    for (code, trap) in [
        ([0xBF08, 0xDF00], Trap::Svc),
        ([0xBF08, 0xDE00], Trap::Undefined),
    ] {
        let mut c = cpu(&code);
        c.z = true;
        assert_eq!(exec(&mut c, 2).0, Outcome::Exception(trap));
        // SVC advances ITSTATE before trapping; UDF leaves it.
        let it = if trap == Trap::Svc { 0 } else { 0x08 };
        assert_eq!(c.it, it);
        let mut c = cpu(&code);
        assert_eq!(exec(&mut c, 2).0, Outcome::Completed);
        assert_eq!((c.regs[15], c.it), (PC + 4, 0));
        assert_eq!(c.helpers, []);
    }
}

#[test]
fn conditional_wait_completes_and_ends_the_block() {
    // it eq; wfieq; nop
    let mut c = cpu(&[0xBF08, 0xBF30, 0xBF00]);
    c.z = true;
    let (outcome, t) = exec(&mut c, 64);
    assert_eq!(
        (outcome, t.len, c.regs[15]),
        (Outcome::Completed, 4, PC + 4)
    );
}

#[test]
fn context_changes_end_the_block_after_the_it_block() {
    // itt eq; msreq apsr_nzcvq, r0; moveq r1, #3; nop
    let mut c = cpu(&[0xBF04, 0xF380, 0x8800, 0x2103, 0xBF00]);
    c.z = true;
    c.regs[0] = 0x4000_0000;
    let (_, t) = exec(&mut c, 64);
    assert_eq!((t.len, c.regs[1], c.z), (8, 3, true));
    // isb; nop / cpsid i; nop / cpsie f; nop
    for code in [
        [0xF3BF, 0x8F6F, 0xBF00],
        [0xB672, 0xBF00, 0xBF00],
        [0xB661, 0xBF00, 0xBF00],
    ] {
        let mut c = cpu(&code);
        let (_, t) = exec(&mut c, 64);
        assert_eq!(t.block.exit(), Terminator::Jump(PC + t.len));
        assert!(t.len < 6);
    }
}

#[test]
fn system_helpers_get_their_arguments() {
    // cpsid i; cpsie f; sev; sev.w; mrs r0, apsr; msr primask, r0
    let cases: [(&[u16], Helper, &[u64]); 6] = [
        (&[0xB672], Helper::ChangeProcessorState, &[0b011]),
        (&[0xB661], Helper::ChangeProcessorState, &[0b100]),
        (&[0xBF40], Helper::SendEvent, &[]),
        (&[0xF3AF, 0x8004], Helper::SendEvent, &[]),
        (&[0xF3EF, 0x8000], Helper::ReadSpecial, &[0]),
        (&[0xF380, 0x8810], Helper::WriteSpecial, &[0x210, 7]),
    ];
    for (code, helper, args) in cases {
        let mut c = cpu(code);
        c.regs[0] = 7;
        exec(&mut c, 1);
        assert_eq!(c.helpers, [(helper, args.to_vec())], "{code:x?}");
    }
}

#[test]
fn waits_traps_and_hints() {
    let cases: [(&[u16], Terminator); 9] = [
        (
            &[0xBF30],
            Terminator::Wait(Wait::Interrupt(Width::Narrow).id()),
        ),
        (
            &[0xF3AF, 0x8003],
            Terminator::Wait(Wait::Interrupt(Width::Wide).id()),
        ),
        (&[0xBF20], Terminator::Wait(Wait::Event(Width::Narrow).id())),
        (
            &[0xF3AF, 0x8002],
            Terminator::Wait(Wait::Event(Width::Wide).id()),
        ),
        (&[0xBEAB], Terminator::Trap(Trap::Bkpt(0xAB).id())),
        (&[0xDF03], Terminator::Trap(Trap::Svc.id())),
        (&[0xEE30, 0x0B81], Terminator::Trap(Trap::Undefined.id())),
        (
            &[0xEE01, 0x0F10],
            Terminator::Trap(Trap::Usage(UsageFault::NoCp).id()),
        ),
        (&[0xF7F0, 0xA000], Terminator::Trap(Trap::Undefined.id())),
    ];
    for (code, exit) in cases {
        let mut c = cpu(code);
        let (outcome, t) = exec(&mut c, 64);
        assert_eq!(t.block.exit(), exit, "{code:x?}");
        if outcome == Outcome::Wait {
            assert_eq!(c.regs[15], PC + 2 * code.len() as u32);
        }
    }
    // yield.w, nop.w, dmb, dsb, clrex continue the block.
    let mut c = cpu(&[
        0xF3AF, 0x8001, 0xF3AF, 0x8000, 0xF3BF, 0x8F5F, 0xF3BF, 0x8F4F, 0xF3BF, 0x8F2F, 0xE7FE,
    ]);
    c.excl = true;
    let (_, t) = exec(&mut c, 64);
    assert_eq!((t.len, c.excl), (22, false));
}

#[test]
fn it_position_rules() {
    let undefined = Outcome::Exception(Trap::Undefined);
    // In an IT block (ITSTATE first of two, EQ): B<cond>, CBZ, IT, CPS, and a branch that is not last.
    for code in [
        &[0xD000u16][..],
        &[0xB120],
        &[0xBF08],
        &[0xB672],
        &[0x4770],
        &[0xF000, 0xB800],
    ] {
        let mut c = cpu(code);
        c.it = 0x04;
        c.z = true;
        assert_eq!(exec(&mut c, 1).0, undefined, "{code:x?}");
        assert_eq!(c.it, 0x04);
    }
    // BKPT is unconditional inside an IT block.
    let mut c = cpu(&[0xBEAB]);
    c.it = 0x08;
    assert_eq!(exec(&mut c, 1).0, Outcome::Exception(Trap::Bkpt(0xAB)));
    assert_eq!(c.it, 0x08, "BKPT does not advance ITSTATE");
    // MOVS Rd, Rm (LSL #0) is UNPREDICTABLE inside an IT block.
    let mut c = cpu(&[0x0008]);
    c.it = 0xE8;
    assert_eq!(exec(&mut c, 1).0, undefined);
}

#[test]
fn cost_classes() {
    let cases: [(&[u16], CostClass); 12] = [
        (&[0x2001], CostClass::Alu),
        (&[0x4487], CostClass::AluPc),
        (&[0x4348], CostClass::Multiply),
        (&[0xFB01, 0x3002], CostClass::MultiplyAccumulate),
        (&[0xFB82, 0x0103], CostClass::MultiplyLong),
        (&[0xFB91, 0xF0F2], CostClass::Divide),
        (&[0xF8D0, 0xF000], CostClass::LoadPc),
        (&[0xE8D1, 0x0FAF], CostClass::Load),
        (&[0xE8C1, 0x0F9F], CostClass::Store),
        (&[0xB510], CostClass::StoreMultiple(2)),
        (&[0xE890, 0x8002], CostClass::LoadMultiple(2)),
        (&[0xBF0C], CostClass::It),
    ];
    for (code, class) in cases {
        let c = cpu(code);
        let t = translate_at_with(Thumb::new(&DISTINCT), &c, 1);
        assert_eq!(
            t.block.ops()[0],
            Op::InstrStart {
                pc: PC,
                cycles: distinct_cycles(class)
            },
            "{code:x?}"
        );
    }
}

#[test]
fn unpredictable_register_uses_are_undefined() {
    let undefined = Terminator::Trap(Trap::Undefined.id());
    // add.w sp, sp, r0, lsl #4 (an SP-based ADD writing SP needs LSL #0..3); mov.w sp, sp;
    // ldr.w r0, [r1, sp]; mls r0, r1, r2, pc
    for code in [
        [0xEB0D, 0x1D00],
        [0xEA4F, 0x0D0D],
        [0xF851, 0x000D],
        [0xFB01, 0xF012],
    ] {
        assert_eq!(
            translate_at(&cpu(&code), 1).block.exit(),
            undefined,
            "{code:x?}"
        );
    }
    // add.w sp, sp, r0, lsl #3 is allowed.
    assert_ne!(
        translate_at(&cpu(&[0xEB0D, 0x0DC0]), 1).block.exit(),
        undefined
    );
}
