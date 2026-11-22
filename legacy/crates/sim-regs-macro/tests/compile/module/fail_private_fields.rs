//! A model's fields stay private outside its module.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::State;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        Present,
        Absent,
    }

    pub struct Demo {
        #[default(Feature::Present)] fast: Feature,
    }

    struct Model {
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2
        }

        
    }
}

fn main() {
    let m = <demo::Demo as sim_periph::model::Description>::create(&demo::Demo::default()); let _ = &m.level;
}
