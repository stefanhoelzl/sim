// A segment front of elements without Timing and Reconcile builds (and an empty one).
use sim_periph::element::Record;
use sim_periph::{ElemRef, ElementHandler, FrontElement, Instant, Slots, SlotsMut, through, Bare, With};

#[sim_regs_macro::model]
mod lanes {
    use sim_periph::element::{Cacheable, Req, Reshape, Shape, Until};
    use sim_regs_macro::Element;

    /// An element that keeps the lanes of its accesses.
    pub struct Lanes {}

    #[derive(Element)]
    struct Model {}

    impl Shape for Model {
        fn shape(&self, _req: &Req) -> Cacheable<Reshape> {
            Cacheable::new(Reshape::Same, Until::Forever)
        }
    }
}

use lanes::Lanes;

/// Slots without elements.
struct Empty;

impl Slots for Empty {
    fn element<E: FrontElement>(&self, _: ElemRef<E>) -> Option<&E::Model> {
        None
    }
}

impl SlotsMut for Empty {
    fn handle<E: FrontElement>(&mut self, _: ElemRef<E>, _: Instant, _: &mut ElementHandler<'_, E::Model>) {}
    fn record<E: FrontElement>(&mut self, _: ElemRef<E>, _: Instant, _: &mut dyn FnMut(&E::Model, &mut dyn Record)) {}
}

fn main() {
    let _ = through::<With<Lanes>, Empty> as fn(_, _, _, _) -> _;
    let _ = through::<Bare, Empty> as fn(_, _, _, _) -> _;
}
