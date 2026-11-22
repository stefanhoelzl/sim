//! A model's reset-kind enum may be private to its module (model.md "Reset"): `enum Reset` without `pub` names the
//! kinds of `#[survives(..)]` and `self.reset(kind)`.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::State;
    use sim_regs_macro::ResetKind;

    #[derive(ResetKind)]
    enum Reset {
        System,
        Backup,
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
                self.reset(Reset::Backup);
            }
        }
    }
}

fn main() {}
