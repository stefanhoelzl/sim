//! A register array has no reset method: its elements take the register list's reset value (model.md "Cells").

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {
        depth: u8,
    }

    struct Model {}

    impl Model {
        #[reset(CH)]
        fn ch_reset(&self) -> u32 {
            u32::from(*self.depth)
        }
    }
}

fn main() {}
