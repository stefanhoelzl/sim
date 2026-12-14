// A chip has at most MAX_TARGETS models, the leaves of its agenda's tree: 513 don't compile once a bus reads the chip
// (specs/planned/connections/agenda.md, Decisions 3).
use sim::memory::{Bus, Chip, Model, Target, MAX_TARGETS};

const NONE: Model<()> = Model { target: None, wake: |_, _, _| {} };

struct Crowded;
impl Chip for Crowded {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
    const MODELS: &'static [Model<()>] = &[NONE; MAX_TARGETS + 1];
}

fn main() {
    let _ = Bus::<Crowded>::new(());
}
