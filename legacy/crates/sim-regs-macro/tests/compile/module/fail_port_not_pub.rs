//! A port is a `pub` field of `Model`.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::{Level, Sampled, State};

    pub struct Demo {}

    struct Model {
        trg: Sampled<Level>,
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2 && *self.trg == Level::High
        }
    }
}

fn main() {}
