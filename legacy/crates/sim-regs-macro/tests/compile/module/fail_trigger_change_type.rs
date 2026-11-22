//! A trigger's `change` has its timeline's value type.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::time::Change;
    use sim_periph::{Stamp, Step};

    pub struct Demo {}

    struct Model {
        done: Stamp,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            false
        }

        #[on(Step::events(&self.done))]
        fn finished(&mut self, change: &Change<u8>) {
            let _ = change;
        }
    }
}

fn main() {}
