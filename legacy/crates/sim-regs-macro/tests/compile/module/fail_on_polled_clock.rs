//! A polled clock input causes no reaction: a clock that must react is a `Sampled<Clock>`.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::{Clock, Polled, State};

    pub struct Demo {}

    struct Model {
        pub clk: Polled<Clock>,
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2 && self.clk.freq().is_some()
        }

        #[on(clk)]
        fn sampled(&mut self) {}
    }
}

fn main() {}
