//! A harness's interconnect carries the neutral attributes (`DV4-neutral-attrs`): `.with(range, middleware)` takes a
//! middleware position only of a memory system with those attributes, so the middleware of a second memory system
//! with its own attribute type isn't placed.
use sim_machine::{Harness, Memory};
use sim_periph::BusError;
use sim_periph::access::MemorySystem;

/// The attributes of the second memory system.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OtherAttrs;

/// A second memory system with its own attributes.
#[derive(Debug)]
pub enum Other {}

impl MemorySystem for Other {
    type Attrs = OtherAttrs;
    type Error = BusError;
}

/// Middleware of the memory system [`Other`].
#[sim_regs_macro::model]
pub mod other_guard {
    use sim_periph::middleware::MemoryAccessMiddleware;

    use super::Other;

    /// The guard.
    pub struct OtherGuard {}

    struct Model {}

    impl MemoryAccessMiddleware<Other> for Model {
        type Position = ();
    }
}

fn main() {
    let guard = other_guard::OtherGuard::default();
    let position = guard.middleware();
    let _ = Harness::default()
        .at(0x2000_0000, Memory::new(4))
        .with(0x2000_0000..0x2000_0004, position)
        .join(guard)
        .build();
}
