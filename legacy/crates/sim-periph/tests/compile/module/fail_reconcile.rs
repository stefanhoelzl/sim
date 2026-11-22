// A segment front with a Reconcile element is refused: the machine has no per-master stacks yet.
use sim_periph::element::Record;
use sim_periph::{ElemRef, ElementHandler, FrontElement, Instant, Slots, SlotsMut, through, With};

#[sim_regs_macro::model]
mod lazy {
    use sim_periph::Bus;
    use sim_periph::element::{Cacheable, Reconcile, Req, Request, Until};
    use sim_regs_macro::Element;

    /// An element that catches up on its accesses.
    pub struct Lazy {}

    #[derive(Element)]
    struct Model {}

    impl Reconcile for Model {
        fn pending(&self, _req: &Req) -> Cacheable<bool> {
            Cacheable::new(false, Until::Forever)
        }

        fn reconcile(&mut self, _req: &Request, _bus: &mut dyn Bus) {}
    }
}

use lazy::Lazy;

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
    let _ = through::<With<Lazy>, Empty> as fn(_, _, _, _) -> _;
}
