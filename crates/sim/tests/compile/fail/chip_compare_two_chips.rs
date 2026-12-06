// Chips of two types don't compare, even of one state and one window: the windows are the type's
// (specs/planned/memory-access/chip-type.md, Decision 7).
use sim::memory::{Bus, Chip, Shape, Target};
use sim_model_bench::memory::Ram;

const WINDOW: &[Target<Ram<4>>] = &[Target {
    base: 0,
    shape: Shape::of::<Ram<4>>(),
    read: |ram, view, access| sim::memory::read(ram, view, access),
    write: |ram, view, access, value| sim::memory::write(ram, view, access, value),
}];

struct First;
impl Chip for First {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = WINDOW;
}

struct Second;
impl Chip for Second {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = WINDOW;
}

fn main() {
    let first = Bus::<First>::new(Ram);
    let second = Bus::<Second>::new(Ram);
    let _ = first == second;
}
