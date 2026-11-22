//! A field has one read method: a second one on `SR.FULL` is refused.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {}

    struct Model {}

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            true
        }

        #[read(SR.FULL)]
        fn again(&self) -> bool {
            false
        }
    }
}

fn main() {}
