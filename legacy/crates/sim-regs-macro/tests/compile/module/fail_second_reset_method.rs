//! A register has one reset method (model.md "Cells").

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {
        depth: u8,
    }

    struct Model {}

    impl Model {
        #[reset(CR)]
        fn cr_reset(&self) -> u32 {
            u32::from(*self.depth)
        }

        #[reset(CR)]
        fn cr_again(&self) -> u32 {
            0
        }
    }
}

fn main() {}
