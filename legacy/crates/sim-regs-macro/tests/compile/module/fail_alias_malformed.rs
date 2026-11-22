//! An alias names its register and the offset of its target: `#[alias(REG, offset = <expr>)]`.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    pub struct Demo {}

    #[alias(SR, at = 4)]
    struct Model {}
}

fn main() {}
