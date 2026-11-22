//! `#[survives(kind)]` names a kind of the model's reset enum, on a `#[continuous]` method as on a cell: an unknown
//! kind is refused on both.

#[sim_regs_macro::model]
mod tick {
    use sim_periph::State;
    use sim_periph::time::{Clock, Counter};
    use sim_regs_macro::ResetKind;

    #[derive(ResetKind)]
    pub enum Kind {
        Cold,
        Warm,
    }

    pub struct Tick {}

    struct Model {
        #[survives(Unknown)]
        kept: State<u8>,
    }

    impl Model {
        #[continuous]
        #[survives(Unknown)]
        fn ticks(&self) -> Counter {
            Counter::on(Clock::root())
        }
    }
}

fn main() {}
