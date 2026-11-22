//! A view may take `fx` to warn, only to warn (model.md "Effects"): a field view and a register's timeline view.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::model::Effects;
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{State, Warning};

    pub struct Demo {}

    struct Model {
        level: State<u8>,
    }

    const HIGH: Warning = Warning::Model {
        model: "Demo",
        name: "High",
    };

    impl Model {
        #[read(SR.FULL)]
        fn full(&self, fx: &mut Effects) -> bool {
            if *self.level > 2 {
                fx.warn(HIGH);
            }
            *self.level > 2
        }

        #[read(CH[n])]
        fn ch(&self, fx: &mut Effects, n: usize) -> impl Timeline<Value = u32> {
            if n == 3 {
                fx.warn(HIGH);
            }
            Step::now(*self.level).map(u32::from)
        }
    }
}

fn main() {}
