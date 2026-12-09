//! The kinds the fields hold, read back typed; the exception of a fault; BKPT without halting debug; the refill a
//! charge must hold.

use sim::CoreState;
use sim::time::Cycles1;
use sim::{AccessKind, Fault, FaultKind};
use sim_isa_armv8m::{
    Armv8m, Armv8mConfig, CostClass, Exception, ExecutionState, InvalidStateValue, PriorityBits,
    RefillTooLarge, StatusRegister as R, Syndrome,
};

use crate::{CODE, core, raised, state_is, step};

/// A kind, its exception number, and its syndrome bit.
type Kind = (Exception, Option<u32>, Option<(R, u8)>);

/// Each kind: its exception number [DDI0553 rB.z §B3.9 p.80] and its syndrome bit, UFSR
/// [DDI0553 rB.z §D1.2.270 p.1897-1899], BFSR [DDI0553 rB.z §D1.2.7 p.1469], MMFSR [DDI0553 rB.z §D1.2.167 p.1741],
/// HFSR [DDI0553 rB.z §D1.2.123 p.1671].
const KINDS: [Kind; 12] = [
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
    // A BKPT asks for DebugMonitor, 12, which escalates [DDI0553 rB.z §B13.4.1 p.322 RDVCR].
    (Exception::DebugEvent, Some(12), Some((R::Hfsr, 31))),
    (Exception::InvPc, Some(6), Some((R::Ufsr, 2))),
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
    assert_eq!(Exception::try_from(12), Err(InvalidStateValue(12)));
    let states = [
        ExecutionState::Running,
        ExecutionState::Sleeping,
        ExecutionState::Halted,
        ExecutionState::Lockup,
        ExecutionState::Derived,
    ];
    for state in states {
        assert_eq!(ExecutionState::try_from(u32::from(state)), Ok(state));
    }
    let invalid = ExecutionState::try_from(5);
    assert_eq!(invalid, Err(InvalidStateValue(5)));
    assert_eq!(
        InvalidStateValue(4).to_string(),
        "0x4 is no value of the field"
    );
}

/// UNALIGNED for an unaligned access [DDI0553 rB.z §D1.2.270 p.1898]; outside every region a `BusFault`, IBUSERR on a
/// fetch, PRECISERR on data [DDI0553 rB.z §D1.2.7 p.1469].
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
            FaultKind::Bus,
            AccessKind::Fetch,
            Some(Exception::InstructionBusError),
        ),
        (
            FaultKind::Bus,
            AccessKind::Read,
            Some(Exception::PreciseBusError),
        ),
        (
            FaultKind::Bus,
            AccessKind::Write,
            Some(Exception::PreciseBusError),
        ),
    ];
    for (kind, access, exception) in cases {
        let fault = Fault {
            kind,
            addr: 0x1000,
            access,
        };
        assert_eq!(
            Some(Armv8m::exception_for(fault)),
            exception,
            "{kind:?} {access:?}"
        );
    }
}

/// Without halting debug a BKPT can neither halt nor raise `DebugMonitor`, and escalates to `HardFault`, DEBUGEVT,
/// at its own address [DDI0553 rB.z §B13.4.1 p.322 RDVCR] [DDI0553 rB.z §B3.18 p.105]: the BKPT raises it there, and
/// the run of its one cycle ends with it raised, which the exception block takes past the deadline.
#[test]
fn bkpt_without_halting_debug_ends_the_run_with_a_breakpoint() {
    let mut core = core(&[0xBE00]);
    core.state_mut().halting_debug = 0;
    assert_eq!(step(&mut core), CoreState::Running);
    assert_eq!(core.state().pc, CODE);
    assert!(raised(&core, Exception::DebugEvent));
    assert!(state_is(&core, ExecutionState::Running));
}

/// The refill is charged by a block exit's charge, at most 2^23 - 1: a larger refill is the constructor's error.
#[test]
fn a_refill_a_charge_cannot_hold_is_an_error() {
    let priority_bits = PriorityBits::new(4).expect("4 priority bits are valid");
    let config = Armv8mConfig {
        priority_bits,
        dsp: true,
    };
    let refill = |cycles: u64| {
        move |class| {
            let n = if class == CostClass::Refill {
                cycles
            } else {
                1
            };
            Cycles1::new(n).expect("a nonzero cost")
        }
    };
    let largest = (1 << 23) - 1;
    let too_large = largest + 1;
    let error =
        Armv8m::new(config, refill(too_large)).expect_err("a refill too large for a charge");
    assert_eq!(error, RefillTooLarge(too_large));
    assert!(error.to_string().contains("8388608"));
    assert!(Armv8m::new(config, refill(largest)).is_ok());
}

/// A fetch from an execute-never address faults in the permission check as `MemManage` IACCVIOL [DDI0553 rB.z
/// §E2.1.102 p.1961 lines 13-29] [§E2.1.48 p.1942 lines 8, 26] [§B8.1 p.265 RFQSD]: the fetch refuses it as
/// `ExecuteNever` before plain memory answers, at each edge of the ranges (align.rs); the exception is the kind's.
#[test]
fn a_fetch_from_an_execute_never_address_raises_iaccviol() {
    let fault = Fault {
        kind: FaultKind::ExecuteNever,
        addr: 0x4000_0000,
        access: AccessKind::Fetch,
    };
    assert_eq!(
        Some(Armv8m::exception_for(fault)),
        Some(Exception::InstructionAccessViolation)
    );
}
