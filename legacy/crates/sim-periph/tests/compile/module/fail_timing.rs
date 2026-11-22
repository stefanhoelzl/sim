// A segment front with a Timing element is refused: the machine has no bus delays yet.
use sim_periph::element::Record;
use sim_periph::{ElemRef, ElementHandler, FrontElement, Instant, Slots, SlotsMut, through, With};

#[sim_regs_macro::model]
mod slow {
    use sim_periph::SimDuration;
    use sim_periph::element::{Cacheable, Delay, Req, Timing, Until};
    use sim_regs_macro::Element;

    /// An element that delays its accesses.
    pub struct Slow {}

    #[derive(Element)]
    struct Model {}

    impl Timing for Model {
        fn delay(&self, _req: &Req) -> Cacheable<Delay> {
            Cacheable::new(Delay::Add(SimDuration::ZERO), Until::Forever)
        }
    }
}

use slow::Slow;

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
    let _ = through::<With<Slow>, Empty> as fn(_, _, _, _) -> _;
}
