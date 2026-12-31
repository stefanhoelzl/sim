// The targets are the chip's, and so are their models: a `Model::at` on a board's list doesn't compile once a bus reads
// the board (specs/architecture/signals.md, "Decisions").
use sim::memory::{Board, Bus, Chip, Connection, Model, Shape, Target};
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
}

struct Taken;
impl Board for Taken {
    type Chip = Lone;
    type State = Ram<4>;
    const MODELS: &'static [Model<Ram<4>>] = &[Model::at(&[0x100], |_, _, _| {})];
    const CONNECTIONS: &'static [Connection<Self>] = &[];
    fn chip(state: &Ram<4>) -> &Ram<4> {
        state
    }
    fn chip_mut(state: &mut Ram<4>) -> &mut Ram<4> {
        state
    }
}

fn main() {
    let _ = Bus::<Taken>::new(Ram);
}
