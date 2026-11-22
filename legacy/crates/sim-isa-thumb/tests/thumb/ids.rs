//! The identifiers the front-end defines: ids, round trips, state register layout, ITSTATE.

use sim_ir::{HelperId, TrapId, Ty, WaitKind};
use sim_isa_thumb::fp::FpOp;
use sim_isa_thumb::{FpCheckKind, Gpr, Helper, ItState, StateReg, Trap, UsageFault, Wait, Width};

#[test]
fn trap_ids_round_trip() {
    let usage = [
        UsageFault::InvState,
        UsageFault::InvPc,
        UsageFault::NoCp,
        UsageFault::StackOverflow,
        UsageFault::Unaligned,
        UsageFault::DivByZero,
    ];
    let traps = [
        Trap::Undefined,
        Trap::Svc,
        Trap::Bkpt(0),
        Trap::Bkpt(0xAB),
        Trap::Abandoned,
    ];
    for trap in traps.into_iter().chain(usage.map(Trap::Usage)) {
        assert_eq!(Trap::from_id(trap.id()), Some(trap));
    }
    assert_eq!(Trap::from_id(TrapId(2)), None);
    assert_eq!(Trap::from_id(TrapId(0x206)), None);
    assert_eq!(Trap::from_id(TrapId(0xFF)), None);
    assert_eq!(Trap::from_id(TrapId(0x301)), None);
    assert_eq!(Trap::Abandoned.id(), TrapId(0x300));
    assert_eq!(Trap::Abandoned.kind(), "abandoned");
}

#[test]
fn helper_ids_round_trip() {
    for id in 0..57 {
        assert_eq!(
            Helper::from_id(HelperId(id)).map(Helper::id),
            Some(HelperId(id))
        );
    }
    assert_eq!(Helper::from_id(HelperId(57)), None);
    assert_eq!(Helper::FpCheck.id(), HelperId(6));
}

#[test]
fn the_stack_check_has_the_id_the_fp_check_left_free() {
    assert_eq!(Helper::StackCheck.id(), HelperId(7));
    assert_eq!(Helper::from_id(HelperId(7)), Some(Helper::StackCheck));
}

#[test]
fn pure_fp_helpers_follow_from_id_8() {
    assert_eq!(Helper::Fp(FpOp::Add).id(), HelperId(8));
    assert_eq!(
        Helper::Fp(FpOp::FromInt { signed: true }).id(),
        HelperId(19)
    );
    assert_eq!(Helper::Fp(FpOp::Sqrt).id(), HelperId(20));
    assert_eq!(Helper::Fp(FpOp::MinNum).id(), HelperId(31));
    for kind in [FpCheckKind::Execute, FpCheckKind::CpOnly] {
        assert_eq!(FpCheckKind::of_arg(kind.arg()), kind);
    }
}

#[test]
fn the_fixed_point_and_half_precision_helpers_are_appended() {
    assert_eq!(Helper::Fp(FpOp::to_fixed(false, false)).id(), HelperId(47));
    assert_eq!(Helper::Fp(FpOp::from_fixed(true, true)).id(), HelperId(54));
    assert_eq!(Helper::Fp(FpOp::HalfToSingle).id(), HelperId(55));
    assert_eq!(Helper::Fp(FpOp::SingleToHalf).id(), HelperId(56));
}

#[test]
fn wait_ids_round_trip() {
    for w in [Width::Narrow, Width::Wide] {
        for wait in [Wait::Interrupt(w), Wait::Event(w)] {
            assert_eq!(Wait::from_id(wait.id()), Some(wait));
        }
    }
    assert_eq!(Wait::from_id(WaitKind(4)), None);
    assert_eq!((Width::Narrow.bytes(), Width::Wide.bytes()), (2, 4));
}

#[test]
fn state_registers() {
    for (i, r) in (0u16..).zip(StateReg::ALL) {
        assert_eq!(r.id().0, i);
    }
    assert_eq!(StateReg::Gpr(Gpr::SP).ty(), Ty::I32);
    assert_eq!(StateReg::C.ty(), Ty::I1);
    assert_eq!((StateReg::N.ty(), StateReg::Z.ty()), (Ty::I32, Ty::I32));
    assert_eq!(StateReg::Ge.ty(), Ty::I8);
    assert_eq!(StateReg::ExclValid.ty(), Ty::I1);
    assert_eq!(
        (Gpr::SP.index(), Gpr::LR.index(), Gpr::PC.index()),
        (13, 14, 15)
    );
}

#[test]
fn fp_state_registers_follow_the_core_registers() {
    assert_eq!(StateReg::ALL.len(), StateReg::COUNT);
    assert!(matches!(StateReg::ALL[24], StateReg::S(s) if s.index() == 0));
    assert!(matches!(StateReg::ALL[55], StateReg::S(s) if s.index() == 31));
    assert_eq!(
        (StateReg::ALL[56], StateReg::ALL[57]),
        (StateReg::Fpscr, StateReg::FpReady)
    );
    assert_eq!(
        (
            StateReg::ALL[55].ty(),
            StateReg::Fpscr.ty(),
            StateReg::FpReady.ty()
        ),
        (Ty::I32, Ty::I32, Ty::I8)
    );
}

#[test]
fn the_stack_limit_is_a_read_only_i32_state_register_after_fp_ready() {
    assert_eq!(StateReg::ALL[58], StateReg::Splim);
    assert_eq!(
        (StateReg::Splim.id().0, StateReg::Splim.ty()),
        (58, Ty::I32)
    );
}

#[test]
fn it_state() {
    // ITTE NE: three instructions, then outside.
    let it = ItState::new(0x1A);
    assert!(it.in_block() && !ItState::NONE.in_block());
    assert_eq!(it.bits(), 0x1A);
    assert_eq!(it.advance().bits(), 0x14);
    assert_eq!(it.advance().advance().bits(), 0x08);
    assert_eq!(it.advance().advance().advance(), ItState::NONE);
}
