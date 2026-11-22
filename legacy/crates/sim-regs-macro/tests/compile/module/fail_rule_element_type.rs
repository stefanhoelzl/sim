//! An access rule over a register array takes the element as the array's index type: one rule whose element is
//! `Channel` over an array indexed by `Upper` (element 0 is channel 12) doesn't compile, so the rule can't read
//! another channel's state for it.

macro_rules! bank_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR[16] @ 0x0 stride 0x4 index Channel reset 0x0 {
                ON @ 0 rw;
            }
            WIDE[4] @ 0x40 stride 0x4 index Upper reset 0x0 {
                V @ 0:32 rw;
            }
        } }
    };
}

#[sim_regs_macro::model(regs = bank_regs)]
mod bank {
    use sim_periph::BusError;
    use sim_periph::access::{NeutralAttrs, RegisterAccess};
    use sim_periph::model::PortNumber;

    pub type Channel = PortNumber<0, 15>;
    pub type Upper = PortNumber<12, 15>;

    pub struct Bank {}

    struct Model {}

    impl Model {
        #[access(CR[c], WIDE[c])]
        fn privileged_only(&self, attrs: &NeutralAttrs, c: Channel) -> RegisterAccess<BusError> {
            if attrs.is_privileged() || c.number() > 0 {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Hide
            }
        }
    }
}

fn main() {}
