//! A value output (a `pub fn` of `Model`) is a view: a `&mut self` receiver doesn't compile.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::{Level, State};

    pub struct Demo {}

    struct Model {
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2
        }

        pub fn irq(&mut self) -> Level {
            *self.level += 1;
            Level::High
        }
    }
}

fn main() {}
