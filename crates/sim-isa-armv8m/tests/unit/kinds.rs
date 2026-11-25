//! The kinds the slots hold, read back typed; the exception of a fault; BKPT without halting debug; the refill a
//! charge must hold.

use sim::RunEnd;
use sim::memory::{AccessKind, Fault, FaultKind};
use sim::time::Cycles1;
use sim_isa_armv8m::{
    Armv8m, Armv8mConfig, Armv8mSlot as S, CostClass, Exception, ExecutionState, InvalidSlotValue,
    PriorityBits, RefillTooLarge, StatusRegister as R, Syndrome,
};

use crate::{CODE, core, raised, state_is, step};

/// A kind, its exception number, and its syndrome bit.
type Kind = (Exception, Option<u32>, Option<(R, u8)>);

/// Each kind: its exception number [DDI0553 rB.z §B3.9 p.80] and its syndrome bit, UFSR
/// [DDI0553 rB.z §D1.2.270 p.1897-1899], BFSR [DDI0553 rB.z §D1.2.7 p.1469], MMFSR [DDI0553 rB.z §D1.2.167 p.1741],
/// HFSR [DDI0553 rB.z §D1.2.123 p.1671].
const KINDS: [Kind; 11] = [
    (Exception::None, None, None),
    (Exception::Svc, Some(11), None),
    (Exception::UndefInstr, Some(6), Some((R::Ufsr, 0))),
    (Exception::InvState, Some(6), Some((R::Ufsr, 1))),
    (Exception::NoCp, Some(6), Some((R::Ufsr, 3))),
    (Exception::Unaligned, Some(6), Some((R::Ufsr, 8))),
    (Exception::DivByZero, Some(6), Some((R::Ufsr, 9))),
    (Exception::InstructionBusError, Some(5), Some((R::Bfsr, 0))),
    (Exception::PreciseBusError, Some(5), Some((R::Bfsr, 1))),
    (
        Exception::InstructionAccessViolation,
        Some(4),
        Some((R::Mmfsr, 0)),
    ),
    (Exception::DebugEvent, Some(3), Some((R::Hfsr, 31))),
];

#[test]
fn each_exception_kind_has_its_number_and_syndrome_bit() {
    for (kind, number, syndrome) in KINDS {
        assert_eq!(kind.number(), number, "{kind:?}");
        let syndrome = syndrome.map(|(register, bit)| Syndrome { register, bit });
        assert_eq!(kind.syndrome(), syndrome, "{kind:?}");
    }
}

#[test]
fn the_kinds_read_back_from_their_words() {
    for (kind, ..) in KINDS {
        assert_eq!(Exception::try_from(u32::from(kind)), Ok(kind));
    }
    assert_eq!(Exception::try_from(11), Err(InvalidSlotValue(11)));
    let states = [
        ExecutionState::Running,
        ExecutionState::Sleeping,
        ExecutionState::Halted,
        ExecutionState::Lockup,
    ];
    for state in states {
        assert_eq!(ExecutionState::try_from(u32::from(state)), Ok(state));
    }
    let invalid = ExecutionState::try_from(4);
    assert_eq!(invalid, Err(InvalidSlotValue(4)));
    assert_eq!(
        InvalidSlotValue(4).to_string(),
        "0x4 is no value of the slot"
    );
}

/// UNALIGNED for an unaligned access [DDI0553 rB.z §D1.2.270 p.1898]; outside every region a `BusFault`, IBUSERR on a
/// fetch, PRECISERR on data [DDI0553 rB.z §D1.2.7 p.1469]; the limits of plain memory raise none.
#[test]
fn a_fault_raises_its_exception() {
    let cases = [
        (
            FaultKind::Unaligned,
            AccessKind::Read,
            Some(Exception::Unaligned),
        ),
        (
            FaultKind::Unaligned,
            AccessKind::Write,
            Some(Exception::Unaligned),
        ),
        (
            FaultKind::Unmapped,
            AccessKind::Fetch,
            Some(Exception::InstructionBusError),
        ),
        (
            FaultKind::Unmapped,
            AccessKind::Read,
            Some(Exception::PreciseBusError),
        ),
        (
            FaultKind::Unmapped,
            AccessKind::Write,
            Some(Exception::PreciseBusError),
        ),
        (FaultKind::ReadOnly, AccessKind::Write, None),
        (FaultKind::NotExecutable, AccessKind::Fetch, None),
    ];
    for (kind, access, exception) in cases {
        let fault = Fault {
            kind,
            addr: 0x1000,
            access,
        };
        assert_eq!(
            Armv8m::exception_for(fault),
            exception,
            "{kind:?} {access:?}"
        );
    }
}

/// Without halting debug a BKPT can neither halt nor raise `DebugMonitor`, and escalates to `HardFault`, DEBUGEVT,
/// at its own address [DDI0553 rB.z §B13.4.1 p.322 RDVCR] [DDI0553 rB.z §B3.18 p.105].
#[test]
fn bkpt_without_halting_debug_raises_a_debug_event() {
    let mut core = core(&[0xBE00]);
    core.state[S::HaltingDebug] = 0;
    assert_eq!(step(&mut core), RunEnd::Sync);
    assert_eq!(core.state.pc(), CODE);
    assert!(raised(&core, Exception::DebugEvent));
    assert!(state_is(&core, ExecutionState::Running));
}

/// The refill is charged by the IR's `Charge` of a `u32`: a larger refill is the constructor's error.
#[test]
fn a_refill_a_charge_cannot_hold_is_an_error() {
    let priority_bits = PriorityBits::new(4).unwrap();
    let config = Armv8mConfig { priority_bits };
    let refill = |cycles: u64| {
        move |class| {
            let n = if class == CostClass::Refill {
                cycles
            } else {
                1
            };
            Cycles1::new(n).unwrap()
        }
    };
    let too_large = u64::from(u32::MAX) + 1;
    let error = Armv8m::new(config, refill(too_large)).unwrap_err();
    assert_eq!(error, RefillTooLarge(too_large));
    assert!(error.to_string().contains("4294967296"));
    assert!(Armv8m::new(config, refill(u64::from(u32::MAX))).is_ok());
}
