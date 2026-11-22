//! The description has no function per parameter.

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
        fast: Feature,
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
    let _ = demo::Demo::fast(demo::Feature::Present);
}
