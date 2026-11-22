//! A reset method reads only the parameters, as `#[default(expr)]` does (model.md "Cells").

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::State;

    pub struct Demo {
        depth: u8,
    }

    struct Model {
        level: State<u32>,
    }

    impl Model {
        #[reset(CR)]
        fn cr_reset(&self) -> u32 {
            u32::from(*self.depth) + *self.level
        }
    }
}

fn main() {}
