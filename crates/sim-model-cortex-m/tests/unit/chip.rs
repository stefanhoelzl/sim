//! The core of a chip type (specs/architecture/memory.md, "A chip as a type"): its `Debug` shows the core, its chip,
//! the translator, and the stop, whatever the chip type.

use crate::{BKPT, core};

#[test]
fn a_core_s_debug_shows_its_parts() {
    let shown = format!("{:?}", core(&[BKPT]));
    assert!(shown.starts_with("CortexM { core: Core {"), "{shown}");
    for part in ["bus: Bus {", "translator: Translator {", "stop: "] {
        assert!(shown.contains(part), "{part}");
    }
}
