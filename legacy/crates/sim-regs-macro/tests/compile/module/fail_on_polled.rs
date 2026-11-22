//! A polled input causes no reaction.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::{Polled, State};

    pub struct Demo {}

    struct Model {
        pub vin: Polled<u16>,
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2 && *self.vin > 0
        }

        #[on(vin)]
        fn sampled(&mut self) {}
    }
}

fn main() {}
