// A chip has at most MAX_TARGETS models and masters together, the leaves of its agenda's tree: 513 don't compile once a
// bus reads the chip (specs/architecture/agenda.md, "Decisions").
use sim::memory::{Bus, Chip, Master, Target, MAX_TARGETS};

const NONE: Master<()> = Master { target: 0, wake: |_, _, _| None, answer: |_, _, _, _| None };

struct Crowded;
impl Chip for Crowded {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
    const MASTERS: &'static [Master<()>] = &[NONE; MAX_TARGETS + 1];
}

fn main() {
    let _ = Bus::<Crowded>::new(());
}
