// A model has a target or a name: a `Model::at` with no base doesn't compile once a bus reads the chip
// (specs/architecture/agenda.md, "Decisions").
use sim::memory::{Bus, Chip, Model, Target};

struct Nowhere;
impl Chip for Nowhere {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
    const MODELS: &'static [Model<()>] = &[Model::at(&[], |_, _, _| {})];
}

fn main() {
    let _ = Bus::<Nowhere>::new(());
}
