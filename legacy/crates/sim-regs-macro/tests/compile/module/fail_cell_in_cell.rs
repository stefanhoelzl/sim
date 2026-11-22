//! A cell inside a cell's value has no place: `State<Vec<State<u8>>>` fails the bound of a cell's value.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::State;

    pub struct Demo {}

    struct Model {
        queue: State<Vec<State<u8>>>,
    }
}

fn main() {}
