//! A model whose `#[noted]` inputs name `Each` and `Polled` only in their written types builds without a warning: the
//! expansion's store type replaces the written one, and the written type stays named, so the imports stay in use.
#![deny(warnings)]

#[sim_regs_macro::model]
pub mod taker {
    use sim_periph::model::noted::Note;
    use sim_periph::{Each, Level, Polled, PortNumber, State};

    /// A line of the taker.
    pub type Line = PortNumber<0, 3>;

    /// The taker's description.
    pub struct Taker {}

    struct Model {
        #[noted]
        pub irq: Each<Line, Polled<Level>>,
        #[noted]
        pub req: Polled<bool>,
        taken: State<u8>,
    }

    impl Model {
        #[on_noted(irq)]
        fn line(&mut self, note: Note<Level>) {
            *self.taken += u8::from(note.line > 0);
        }

        #[on_noted(req)]
        fn request(&mut self) {
            *self.taken += 1;
        }
    }
}

fn main() {
    let _ = taker::Taker::default();
}
