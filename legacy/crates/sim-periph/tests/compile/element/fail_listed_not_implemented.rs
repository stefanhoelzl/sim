// The capability list is required by bounds: a listed trait the element does not implement makes it no element.
use sim_periph::__private::{Caps, Element};
use sim_periph::element::{Cacheable, Guard, Req, Verdict};
use sim_regs_macro::Element;

#[derive(Element)]
#[element(guard, timing)]
struct Window<T> {
    state: T,
}

impl<T> Guard for Window<T> {
    fn check(&self, _req: &Req) -> Cacheable<Verdict> {
        unreachable!()
    }
}

fn caps<E: Element>() -> Caps {
    E::CAPS
}

fn main() {
    let _ = caps::<Window<u8>>();
}
