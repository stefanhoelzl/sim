// `FrontElement` is sealed: only `#[derive(Element)]` on a `#[model]`'s `Model` makes a description a path element,
// so a path element's model always lives in a slot of its own. A second description of the same model is refused.
use sim_periph::FrontElement;

#[sim_regs_macro::model]
mod gate {
    use sim_periph::element::{Cacheable, Observe, Record, Req, Seen, Until};
    use sim_regs_macro::Element;

    /// An element that observes nothing.
    pub struct Gate {}

    #[derive(Element)]
    struct Model {}

    impl Observe for Model {
        fn interest(&self, _: &Req) -> Cacheable<bool> {
            Cacheable::new(false, Until::Forever)
        }

        fn observe(&self, _: &Seen, _: &mut dyn Record) {}
    }
}

struct Again(gate::Gate);

impl FrontElement for Again {
    type Model = <gate::Gate as FrontElement>::Model;

    fn into_model(self) -> Self::Model {
        self.0.into_model()
    }
}

fn main() {}
