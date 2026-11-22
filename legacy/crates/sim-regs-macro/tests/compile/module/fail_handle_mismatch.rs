//! `.to` connects an output to an input of the same value type only.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::{Level, Polled, Sampled, State};

    pub struct Demo {}

    struct Model {
        pub trg: Sampled<Level>,
        pub vin: Polled<u16>,
        level: State<u8>,
    }

    impl Model {
        pub fn irq(&self) -> Level {
            Level::from(*self.level > 2)
        }

        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.trg == Level::High && *self.vin > 0
        }
    }
}

fn main() {
    let (a, b) = (demo::Demo::default(), demo::Demo::default());
    a.irq().to(b.vin());
}
