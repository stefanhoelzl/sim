// A name is one model's: two models of one name don't compile once a bus reads the chip, both the chip's, or one the
// chip's and one the board's (specs/architecture/agenda.md, "Decisions").
use sim::memory::{Board, Bus, Chip, Connection, Model, Target};

struct Twice;
impl Chip for Twice {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
    const MODELS: &'static [Model<()>] = &[Model::named("net", |_, _, _| {}), Model::named("net", |_, _, _| {})];
}

struct Once;
impl Chip for Once {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
    const MODELS: &'static [Model<()>] = &[Model::named("net", |_, _, _| {})];
}

struct Both;
impl Board for Both {
    type Chip = Once;
    type State = ();
    const MODELS: &'static [Model<()>] = &[Model::named("net", |_, _, _| {})];
    const CONNECTIONS: &'static [Connection<Self>] = &[];
    fn chip(state: &()) -> &() {
        state
    }
    fn chip_mut(state: &mut ()) -> &mut () {
        state
    }
}

fn main() {
    let _ = Bus::<Twice>::new(());
    let _ = Bus::<Both>::new(());
}
