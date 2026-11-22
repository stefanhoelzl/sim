// An element lists its capabilities in one attribute: a second `#[element(..)]` is refused.
use sim_regs_macro::Element;

#[derive(Element)]
#[element(guard)]
#[element(timing)]
struct Window<T> {
    state: T,
}

fn main() {}
