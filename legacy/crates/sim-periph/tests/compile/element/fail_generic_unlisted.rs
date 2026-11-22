// The probe cannot see through type parameters: a generic element without a capability list is refused.
use sim_periph::element::{Cacheable, Guard, Req, Verdict};
use sim_regs_macro::Element;

#[derive(Element)]
struct Window<T> {
    state: T,
}

impl<T> Guard for Window<T> {
    fn check(&self, _req: &Req) -> Cacheable<Verdict> {
        unreachable!()
    }
}

fn main() {}
