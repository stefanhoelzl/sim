// Chips of two types don't compare, even of one state and one window: the windows are the type's
// (specs/planned/memory-access/chip-type.md, Decision 7).
use sim::memory::{Chip, MemoryMapped, Bus, Target};
use sim_model_bench::memory::Ram;

const WINDOW: &[Target<Ram>] = &[Target { base: 0, size: 4, peek: None, read: Ram::read, write: Ram::write }];

struct First;
impl Chip for First {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = WINDOW;
}

struct Second;
impl Chip for Second {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = WINDOW;
}

fn main() {
    let first = Bus::<First>::new(Ram::new(vec![0; 4]));
    let second = Bus::<Second>::new(Ram::new(vec![0; 4]));
    let _ = first == second;
}
