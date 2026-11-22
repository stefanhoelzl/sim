// The derive finds the capabilities of a concrete type: a capability list there is refused.
use sim_periph::element::{Cacheable, Guard, Req, Verdict};
use sim_regs_macro::Element;

#[derive(Element)]
#[element(guard)]
struct Filter;

impl Guard for Filter {
    fn check(&self, _req: &Req) -> Cacheable<Verdict> {
        unreachable!()
    }
}

fn main() {}
