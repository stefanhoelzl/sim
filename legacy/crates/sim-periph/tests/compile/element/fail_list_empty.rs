// An element has at least one capability: an empty list is refused.
use sim_regs_macro::Element;

#[derive(Element)]
#[element()]
struct Window<T> {
    state: T,
}

fn main() {}
