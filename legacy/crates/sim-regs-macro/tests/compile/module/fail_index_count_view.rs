//! An element's view gives a field array with a declared index type as many cells as the type has ports: a register
//! array whose field array has 16 elements indexed by an 8-port type has no view that compiles, even where the
//! model only takes the view.

macro_rules! bank_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CH[2] @ 0x0 stride 0x4 reset 0x0 {
                L[16] @ 0 rw index Eight;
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
        fn take(&self, c: usize) {
            let _ch = &self.ch[c];
        }
    }
}

fn main() {}
