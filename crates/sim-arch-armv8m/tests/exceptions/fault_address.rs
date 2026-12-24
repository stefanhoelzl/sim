//! The author's tests of BFAR where a second precise bus fault comes before the software clears BFARVALID: whether BFAR
//! then takes the new address or keeps the first is IMPLEMENTATION DEFINED [DDI0553 rB.z §B3.12 p.88, RTSCP], and the
//! Cortex-M33 keeps it, as the board's programs `sweep-scb/<register>-unprivileged` and `unprivileged/<mode>` show, each
//! of which faults at several addresses and ends with the first in BFAR (specs/architecture/interrupts.md, "The parts
//! built"). Every expected value is worked out by hand from that rule.

use super::{BFARVALID, HARD_FAULT, PRECISERR, handler, machine};

/// The address of an earlier fault, and one that no target holds.
const FIRST: u32 = 0x4000_0100;
const NO_TARGET: u32 = 0x4000_0000;
/// ICSR [§D1.2.126 p.1675], where an unprivileged access is a bus fault [§B8.2 p.267], and VTOR, which isn't built.
const ICSR: u32 = 0xE000_ED04;
const VTOR: u32 = 0xE000_ED08;

/// Accesses of r1 at \[r2\] that are precise bus faults, each with its address: LDR and STR (T1 [§C2.4.78, §C2.4.224])
/// where the bus and where the core's own registers refuse them, and LDRT and STRT (T1 [§C2.4.102, §C2.4.236]), whose
/// own code raises the fault.
const FAULTS: [(&[u16], u32); 6] = [
    (&[0x6811], NO_TARGET),
    (&[0x6011], NO_TARGET),
    (&[0x6811], VTOR),
    (&[0x6011], VTOR),
    (&[0xF852, 0x1E00], ICSR),
    (&[0xF842, 0x1E00], ICSR),
];

/// CFSR and BFAR after the fault of `access` at `addr`, from a state with `cfsr` and BFAR [`FIRST`].
fn after(access: &[u16], addr: u32, cfsr: u32) -> (u32, u32) {
    let mut m = machine(access, &[]);
    let s = m.state_mut();
    (s.r[2], s.cfsr, s.bfar) = (addr, cfsr, FIRST);
    assert_eq!(m.halt(), handler(HARD_FAULT), "{access:x?} at {addr:#x}");
    (m.state().cfsr, m.state().bfar)
}

/// While BFARVALID is set, BFAR keeps the first fault's address.
#[test]
fn a_second_bus_fault_keeps_the_first_one_s_address() {
    let valid = PRECISERR | BFARVALID;
    for (access, addr) in FAULTS {
        let left = after(access, addr, valid);
        assert_eq!(left, (valid, FIRST), "{access:x?} at {addr:#x}");
    }
}

/// With BFARVALID 0 the fault writes its address and sets the bit [§B3.12 p.88, RFLDT], also where the sticky PRECISERR
/// of an earlier fault is still set.
#[test]
fn a_bus_fault_writes_its_address_where_none_is_valid() {
    for (access, addr) in FAULTS {
        let left = after(access, addr, PRECISERR);
        assert_eq!(
            left,
            (PRECISERR | BFARVALID, addr),
            "{access:x?} at {addr:#x}"
        );
    }
}
