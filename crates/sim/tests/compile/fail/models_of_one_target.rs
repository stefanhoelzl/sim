// A target has one model, whose slot its views hold: two models of one target, the only one of each or one of several,
// don't compile once a bus reads the chip (specs/architecture/agenda.md, "Decisions").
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
        Model::at(&[0x100], |_, _, _| {}),
        Model::at(&[0x100], |_, _, _| {}),
    ];
}

struct Shared;
impl Chip for Shared {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = &[
        Target { base: 0x100, shape: Shape::of::<Ram<4>>(), read: sim::memory::read, write: sim::memory::write },
        Target { base: 0x200, shape: Shape::of::<Ram<4>>(), read: sim::memory::read, write: sim::memory::write },
    ];
    const MODELS: &'static [Model<Ram<4>>] =
        &[Model::at(&[0x100, 0x200], |_, _, _| {}), Model::at(&[0x200], |_, _, _| {})];
}

fn main() {
    let _ = Bus::<Twice>::new(Ram);
    let _ = Bus::<Shared>::new(Ram);
}
