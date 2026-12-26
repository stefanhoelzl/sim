// A target has one slot, a model's or a master's: one of both doesn't compile once a bus reads the chip
// (specs/architecture/agenda.md, "Decisions").
use sim::memory::{Bus, Chip, Master, Model, Shape, Target};
use sim_model_bench::memory::Ram;

struct Lone;
impl Chip for Lone {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = &[Target {
        base: 0x100,
        shape: Shape::of::<Ram<4>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
    const MODELS: &'static [Model<Ram<4>>] = &[Model { target: 0x100, wake: |_, _, _| {} }];
    const MASTERS: &'static [Master<Ram<4>>] =
        &[Master { target: 0x100, wake: |_, _, _| None, answer: |_, _, _, _| None }];
}

fn main() {
    let _ = Bus::<Lone>::new(Ram);
}
