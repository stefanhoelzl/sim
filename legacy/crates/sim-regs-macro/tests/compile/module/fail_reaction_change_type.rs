//! A reaction's `change` has its input's value type.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::time::Change;
    use sim_periph::{Level, Sampled, State};

    pub struct Demo {}

    struct Model {
        pub trg: Sampled<Level>,
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2
        }

        #[on(trg)]
        fn trigger(&mut self, change: &Change<bool>) {
            let _ = change;
        }
    }
}

fn main() {}
