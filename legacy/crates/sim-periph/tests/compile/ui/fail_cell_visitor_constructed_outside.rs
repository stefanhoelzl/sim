// Only sim-periph makes a `CellVisitor`, so code outside it can name `visit_cells` but can't call it: the framework
// alone gives cells their ids. Its constructor is private to the crate.
use sim_periph::CellVisitor;

fn main() {
    let _ = CellVisitor::new;
}
