//! The exception of a fault of the chip (specs/planned/memory-access/models.md, "What each item becomes"): a bus fault
//! is IBUSERR on a fetch and PRECISERR on a read or a write [DDI0553 rB.z §D1.2.7 p.1469]; a fetch from an
//! execute-never address, refused by the fetch as `ExecuteNever`, IACCVIOL [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29];
//! a fetch from a target without `peek` raises nothing, the milestone's limit until code runs from RAM.

use sim::memory::{AccessKind, Fault, FaultKind};
use sim_isa_armv8m::{Armv8m, Exception};

fn exception(kind: FaultKind, addr: u32, access: AccessKind) -> Option<Exception> {
    Armv8m::exception_for(Fault { kind, addr, access })
}

#[test]
fn a_bus_fault_is_a_bus_error_of_its_access() {
    for addr in [0x0, 0x0800_0000, 0x2000_0000, 0x9FFF_FFFC] {
        assert_eq!(
            exception(FaultKind::Bus, addr, AccessKind::Fetch),
            Some(Exception::InstructionBusError),
            "{addr:#x}"
        );
        for access in [AccessKind::Read, AccessKind::Write] {
            assert_eq!(
                exception(FaultKind::Bus, addr, access),
                Some(Exception::PreciseBusError),
                "{addr:#x} {access:?}"
            );
        }
    }
    assert_eq!(
        exception(FaultKind::Bus, 0x4000_0000, AccessKind::Write),
        Some(Exception::PreciseBusError)
    );
}

#[test]
fn a_fetch_from_a_target_without_peek_raises_nothing() {
    for addr in [0x2000_0000, 0x0000_1000] {
        assert_eq!(
            exception(FaultKind::NotExecutable, addr, AccessKind::Fetch),
            None,
            "{addr:#x}"
        );
    }
}

/// The fetch decides execute-never (align.rs): its `ExecuteNever` is IACCVIOL at any address, and a bus fault or a
/// target without `peek` at an execute-never address is what it is anywhere.
#[test]
fn a_fetch_from_an_execute_never_address_is_iaccviol_whatever_the_soc_says() {
    for addr in [0x4000_0000, 0xE000_E000] {
        assert_eq!(
            exception(FaultKind::ExecuteNever, addr, AccessKind::Fetch),
            Some(Exception::InstructionAccessViolation),
            "{addr:#x}"
        );
        assert_eq!(
            exception(FaultKind::Bus, addr, AccessKind::Fetch),
            Some(Exception::InstructionBusError),
            "{addr:#x}"
        );
        assert_eq!(
            exception(FaultKind::NotExecutable, addr, AccessKind::Fetch),
            None,
            "{addr:#x}"
        );
    }
}
