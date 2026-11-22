//! A view takes `fx` to warn only: a view that depends on time returns a timeline (model.md "Effects").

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
            fx.value(&Step::now(*self.level)) > 2
        }
    }
}

fn main() {}
