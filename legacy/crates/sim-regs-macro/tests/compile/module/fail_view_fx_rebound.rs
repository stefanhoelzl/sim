//! A view takes `fx` to warn only (model.md "Effects"): a rebinding of `fx` is refused, so no other name reaches
//! the time.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::model::Effects;
    use sim_periph::time::Step;
    use sim_periph::State;

    pub struct Demo {}

    struct Model {
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self, fx: &mut Effects) -> bool {
            let e = fx;
            e.value(&Step::now(*self.level)) > 2
        }
    }
}

fn main() {}
