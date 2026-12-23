//! A fetch from an address no target holds (specs/planned/memory-access/views.md, "No `Peek`"): past the test chip's
//! RAM, in executable memory, no window holds the address, so the fetch is a bus fault of the fetch, which raises
//! IBUSERR [DDI0553 rB.z §D1.2.7 p.1469].

use sim::{AccessKind, Fault, FaultKind};
use sim_arch_armv8m::{Armv8m, Exception};

use sim::CoreState;

use crate::{RAM, RAM_SIZE, core, fault_at, run, took};

#[test]
fn a_fetch_from_no_target_is_ibuserr() {
    let pc = RAM + RAM_SIZE;
    let mut core = core(&[]);
    core.state_mut().pc = pc;
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: pc,
        access: AccessKind::Fetch,
    };
    assert_eq!(run(&mut core, 10), CoreState::Running);
    assert_eq!(took(&core), Some(fault_at(pc, fault)));
    assert_eq!(Armv8m::exception_for(fault), Exception::InstructionBusError);
}
