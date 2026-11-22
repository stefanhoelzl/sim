// An element without any capability trait is a build error.
use sim_regs_macro::Element;

#[derive(Element)]
struct Nothing;

fn main() {}
