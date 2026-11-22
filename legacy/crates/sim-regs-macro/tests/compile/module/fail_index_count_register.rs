//! A register array with a declared index type has as many elements as the type has ports: 16 elements indexed
//! by an 8-port type don't compile.

macro_rules! bank_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CH[16] @ 0x0 stride 0x4 index Eight reset 0x0 {
                ON @ 0 rw;
            }
            LINES @ 0x40 reset 0x0 {
                L[8] @ 0 rw;
            }
        } }
    };
}

#[sim_regs_macro::model(regs = bank_regs)]
mod bank {
    use sim_periph::model::PortNumber;

    pub type Eight = PortNumber<0, 7>;

    pub struct Bank {}

    struct Model {}

    impl Model {
        fn set(&mut self, n: Eight) {
            *self.ch[n].on = true;
        }
    }
}

fn main() {}
