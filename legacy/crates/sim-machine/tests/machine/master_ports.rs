//! Master ports of a built machine (memory-access.md "Interconnects").
//!
//! A description handle `x.port(p)` turns into the access path's `MasterPort`, the slot of its part and the port's
//! index, through the table the build records (`m.port(&handle)`, `h.port_of(&handle)`); a handle of a part the
//! machine lacks finds none.

use sim_machine::{EngineConfig, Harness};
use sim_periph::access::MasterPort;

use crate::support::testbed_with;

/// A master with two ports, `P0` and `P1`, and no registers.
#[sim_regs_macro::model]
pub mod master {
    use sim_periph::middleware::MasterPorts;
    use sim_regs_macro::PortIndex;

    /// Its ports.
    #[derive(PortIndex)]
    pub enum Port {
        /// The first.
        P0,
        /// The second.
        P1,
    }

    /// A master.
    pub struct Master {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = Port;
    }
}

#[test]
fn port_of_a_handle_gives_its_master_port() {
    let (a, b) = (master::Master::default(), master::Master::default());
    let (a0, a1, b1) = (
        a.port(master::Port::P0),
        a.port(master::Port::P1),
        b.port(master::Port::P1),
    );
    // The test core is slot 0; the parts follow in the order they joined.
    let h = Harness::default().join(a).join(b).build().unwrap();
    assert_eq!(h.port_of(&a0), Some(MasterPort::from_parts(1, 0)));
    assert_eq!(h.port_of(&a1), Some(MasterPort::from_parts(1, 1)));
    assert_eq!(h.port_of(&b1), Some(MasterPort::from_parts(2, 1)));

    let mut held = None;
    let r = testbed_with(0, EngineConfig::default(), |d, _| {
        held = Some(d.part("dma", master::Master::default()));
    });
    let dma = held.unwrap();
    let slot = dma.handle(&r.m).slot().index();
    assert_eq!(
        r.m.port(&dma.port(master::Port::P1)),
        Some(MasterPort::from_parts(slot, 1))
    );
}

#[test]
fn a_handle_of_another_machine_gives_none() {
    let (built, other) = (master::Master::default(), master::Master::default());
    let foreign = other.port(master::Port::P0);
    let h = Harness::default().join(built).build().unwrap();
    assert_eq!(h.port_of(&foreign), None);
    let other_h = Harness::default().join(other).build().unwrap();
    assert_eq!(
        other_h.port_of(&foreign),
        Some(MasterPort::from_parts(1, 0))
    );
}

#[test]
fn a_dropped_description_handle_finds_no_entry() {
    let dropped = master::Master::default();
    let kept = dropped.port(master::Port::P0);
    drop(dropped);
    let h = Harness::default()
        .join(master::Master::default())
        .build()
        .unwrap();
    assert_eq!(
        h.port_of(&kept),
        None,
        "a dropped description's id is never handed out again"
    );
}
