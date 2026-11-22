//! A method that needs none of its request's parts takes no request (model.md "Read and write methods"): a read
//! method and a write method without one, beside a field write method with its field request.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::{FieldWrite, State};

    pub struct Demo {}

    struct Model {
        level: State<u8>,
    }

    impl Model {
        #[read(SR.FULL)]
        fn full(&self) -> bool {
            *self.level > 2
        }

        #[write(CH[n].ON)]
        fn pop(&mut self) {
            *self.level += 1;
        }

        #[write(CR.DIV)]
        fn div(&mut self, req: FieldWrite<DemoCr, u8>) {
            *self.cr.div = req.written();
        }
    }
}

fn main() {}
