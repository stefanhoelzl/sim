//! A model's access check takes the register, the attributes, and the direction of the access: a check of another
//! form doesn't compile.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs, check = Model::check)]
mod demo {
    use sim_periph::{Attrs, BusError};

    pub struct Demo {}

    struct Model {}

    impl Model {
        fn check(&self, attrs: Attrs, write: bool) -> Result<(), BusError> {
            if write && !attrs.is_privileged() {
                Err(BusError::Denied)
            } else {
                Ok(())
            }
        }
    }
}

fn main() {}
