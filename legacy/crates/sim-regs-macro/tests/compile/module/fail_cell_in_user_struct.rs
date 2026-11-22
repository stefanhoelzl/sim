//! A cell inside a user struct held by a cell has no place: `State<Entry>` whose `Entry` holds a `State<u8>` fails
//! the bound of a cell's value.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use serde::{Deserialize, Serialize};
    use sim_periph::State;

    #[derive(Serialize, Deserialize)]
    pub struct Entry {
        count: State<u8>,
    }

    pub struct Demo {}

    struct Model {
        #[default(Entry { count: State::new(0) })]
        entry: State<Entry>,
    }
}

fn main() {}
