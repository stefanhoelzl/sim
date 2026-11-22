//! Only the enum of a 1-bit field converts to and from `bool`: a 2-bit field's enum doesn't.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        Present,
        Absent,
    }

    pub struct Demo {}

    struct Model {}

    impl Model {
        fn mode(&mut self) -> bool {
            *self.cr.mode = true.into();
            (*self.cr.mode).into()
        }
    }
}

fn main() {}
