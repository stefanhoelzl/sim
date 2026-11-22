//! A core in its instance: the test bus and the warning the test cores share, and the `#[model(core)]` toy core's
//! tests (`model`).

use sim_types::CoreBus;

/// A bus that faults every access.
struct NoBus;

impl CoreBus for NoBus {
    fn read(&mut self, access: sim_types::CoreAccess) -> Result<u32, sim_types::BusFault> {
        Err(sim_types::BusFault {
            addr: access.addr,
            kind: access.attrs.kind.into(),
        })
    }

    fn write(&mut self, access: sim_types::CoreAccess, _: u32) -> Result<(), sim_types::BusFault> {
        Err(sim_types::BusFault {
            addr: access.addr,
            kind: access.attrs.kind.into(),
        })
    }
}

#[test]
fn the_test_bus_faults_every_access() {
    let access = sim_types::CoreAccess {
        addr: sim_types::Addr::new(4),
        size: sim_types::Size::Word,
        attrs: crate::Attrs {
            kind: sim_types::AccessKind::Stack,
            ..crate::Attrs::PRIVILEGED
        },
    };
    assert!(NoBus.read(access).is_err());
    assert!(NoBus.write(access, 0).is_err());
}

/// A warning of the calls of the test core.
const CALLED: crate::Warning = crate::Warning::Model {
    model: "Toy",
    name: "Called",
};

#[path = "core_model_tests.rs"]
mod model;
