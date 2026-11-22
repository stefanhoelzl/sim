//! Only a write request has `written()`: a read method's request, a register's (`DemoCrRequest`) or a field's
//! (`FieldRead`), has no written value.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        Present,
        Absent,
    }

    pub struct Demo {}

    struct Model {}

    impl Model {
        #[read(CR)]
        fn cr(&self, req: DemoCrRequest) -> u32 {
            req.written().bits()
        }

        #[read(SR.FULL)]
        fn full(&self, req: sim_periph::FieldRead<DemoSr>) -> bool {
            req.written().full()
        }
    }
}

fn main() {}
