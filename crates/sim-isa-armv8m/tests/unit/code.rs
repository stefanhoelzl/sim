//! A fetch from a target without `peek` (specs/planned/memory-access/code-in-ram.md): the test chip's RAM isn't
//! executable memory, so the fetch is a bus fault of the fetch, which raises IBUSERR [DDI0553 rB.z §D1.2.7 p.1469].

use sim::RunEnd;
use sim::memory::{AccessKind, Fault, FaultKind};
use sim_isa_armv8m::{Armv8m, Exception};

use crate::{RAM, core, run};

#[test]
fn a_fetch_from_a_target_without_peek_is_ibuserr() {
    let mut core = core(&[]);
    core.state.pc = RAM;
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: RAM,
        access: AccessKind::Fetch,
    };
    assert_eq!(run(&mut core, 10), RunEnd::Fault { pc: RAM, fault });
    assert_eq!(Armv8m::exception_for(fault), Exception::InstructionBusError);
}
