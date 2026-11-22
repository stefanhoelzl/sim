//! A target has one write method: a second one on `CR` is refused.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {}

    struct Model {}

    impl Model {
        #[write(CR)]
        fn write(&mut self) {}

        #[write(CR)]
        fn again(&mut self) {}
    }
}

fn main() {}
