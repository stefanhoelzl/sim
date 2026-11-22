//! An access rule over some fields of a register with a register write method doesn't compile: the method is the
//! method of every field, so the rule covers the whole register, or the methods move to the fields.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::BusError;
    use sim_periph::access::{NeutralAttrs, RegisterAccess};

    pub struct Demo {}

    struct Model {}

    impl Model {
        #[access(CR.EN)]
        fn privileged_only(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            if attrs.is_privileged() {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Hide
            }
        }

        #[write(CR)]
        fn cr(&mut self, _: DemoCrWrite) {}
    }
}

fn main() {}
