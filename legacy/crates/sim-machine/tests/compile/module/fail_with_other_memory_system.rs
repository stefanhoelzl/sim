// An interconnect carries the neutral attributes (`DV4-neutral-attrs`): an input's `.with` takes a middleware
// position only of a memory system with those attributes, so the middleware of a second memory system with its own
// attribute type isn't put on the path.
#[expect(dead_code, reason = "the fixture uses part of the parts")]
#[path = "parts.rs"]
mod parts;
use parts::cpu;
use sim_cortex_m::CorePort;
use sim_machine::BusMatrix;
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
    let (cpu, guard) = (cpu(), other_guard::OtherGuard::default());
    let matrix = BusMatrix::new();
    let _ = matrix.input(cpu.port(CorePort::SAhb)).with(guard.middleware());
}
