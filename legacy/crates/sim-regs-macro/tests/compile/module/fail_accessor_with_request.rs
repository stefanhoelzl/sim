//! A register with a field read method that takes its request has no accessor: model code reads the cells, not
//! the register.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::State;

    pub struct Demo {}

    struct Model {
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self, req: sim_periph::FieldRead<DemoSr>) -> bool {
            req.attrs().is_privileged() && *self.level > 2
        }

        pub fn check(&self) -> bool { self.sr().full() }
    }
}

fn main() {}
