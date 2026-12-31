// A chip and its board have at most MAX_TARGETS models together, 512: one the chip's and 512 the board's don't compile
// once a bus reads the board (specs/architecture/agenda.md, "Decisions").
use sim::memory::{Board, Bus, Chip, Connection, MAX_TARGETS, Model, Target};

const IDLE: Model<()> = Model::named("idle", |_, _, _| {});

struct Lone;
impl Chip for Lone {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
    const MODELS: &'static [Model<()>] = &[Model::named("net", |_, _, _| {})];
}

struct Crowded;
impl Board for Crowded {
    type Chip = Lone;
    type State = ();
    const MODELS: &'static [Model<()>] = &[IDLE; MAX_TARGETS];
    const CONNECTIONS: &'static [Connection<Self>] = &[];
    fn chip(state: &()) -> &() {
        state
    }
    fn chip_mut(state: &mut ()) -> &mut () {
        state
    }
}

fn main() {
    let _ = Bus::<Crowded>::new(());
}
