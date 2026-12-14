// A target has one model, whose slot its views hold: two models of one target don't compile once a bus reads the
// chip (specs/planned/connections/agenda.md, Decisions 3).
use sim::memory::{Bus, Chip, Model, Shape, Target};
use sim_model_bench::memory::Ram;

struct Twice;
impl Chip for Twice {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = &[Target {
        base: 0x100,
        shape: Shape::of::<Ram<4>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
    const MODELS: &'static [Model<Ram<4>>] = &[
        Model { target: Some(0x100), wake: |_, _, _| {} },
        Model { target: Some(0x100), wake: |_, _, _| {} },
    ];
}

fn main() {
    let _ = Bus::<Twice>::new(Ram);
}
