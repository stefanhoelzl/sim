//! An alias register has no read or write method of its own: its target's serve it.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {}

    #[alias(SR, offset = 0)]
    struct Model {}

    impl Model {
        #[read(SR.ERR)]
        fn err(&self) -> bool {
            true
        }
    }
}

fn main() {}
