// `Cells` is sealed: a hand-written visit outside sim-periph and `#[model]` doesn't compile, so no model state
// escapes the framework's visit (a plain value behind an empty visit would record no read).
use sim_periph::{CellVisitor, Cells};

struct Mode(u32);

impl Cells for Mode {
    fn visit_cells(&mut self, _: &mut CellVisitor<'_>) {}
}

fn main() {
    let _ = Mode(0).0;
}
