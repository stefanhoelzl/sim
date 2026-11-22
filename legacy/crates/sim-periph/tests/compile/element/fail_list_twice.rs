// A capability is listed once: a repeated name is refused.
use sim_regs_macro::Element;

#[derive(Element)]
#[element(guard, timing, guard)]
struct Window<T> {
    state: T,
}

fn main() {}
