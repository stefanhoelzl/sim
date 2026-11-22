//! A register with a register read method has no word and no field cells: a path to one of its fields doesn't
//! compile (model.md "Register fields").

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {}

    struct Model {}

    impl Model {
        #[read(CR)]
        fn control(&self) -> u32 {
            0x1
        }

        pub fn enabled(&self) -> bool {
            *self.cr.en
        }
    }
}

fn main() {}
