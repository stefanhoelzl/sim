// A capability list names only the seven capabilities: an unknown name is refused.
use sim_regs_macro::Element;

#[derive(Element)]
#[element(guard, gaurd)]
struct Window<T> {
    state: T,
}

fn main() {}
