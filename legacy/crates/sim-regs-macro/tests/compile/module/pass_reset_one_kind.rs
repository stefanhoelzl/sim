//! A model with one reset kind lists it (model.md "Reset"): `#[survives(System)]` names it and
//! `self.reset(Reset::System)` resets the rest.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::State;
    use sim_regs_macro::ResetKind;

    #[derive(ResetKind)]
    pub enum Reset {
        System,
    }

    pub struct Demo {}

    struct Model {
        #[survives(System)]
        kept: State<u8>,
    }

    impl Model {
        #[write(CR.EN)]
        fn en(&mut self, req: sim_periph::FieldWrite<DemoCr, bool>) {
            *self.kept += 1;
            if req.written() {
                self.reset(Reset::System);
            }
        }
    }
}

fn main() {}
