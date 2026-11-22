//! `unmapped` takes a variant of `Unmapped`: `RazWi` or `Fault`.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs, unmapped = Ignore)]
mod demo {
    pub struct Demo {}

    struct Model {}
}

fn main() {}
