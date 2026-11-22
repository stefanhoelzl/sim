//! A register whose list entry has reset values by parameter (`reset(p = V)`) has no reset method (model.md "Cells").

macro_rules! port_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            MODER @ 0x0 reset 0x0 reset(port = A) 0xABFF { M @ 0:16 rw; }
        } }
    };
}

#[sim_regs_macro::model(regs = port_regs)]
mod gpio {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Name {
        A,
        B,
    }

    pub struct Gpio {
        port: Name,
    }

    struct Model {}

    impl Model {
        #[reset(MODER)]
        fn moder_reset(&self) -> u32 {
            0
        }
    }
}

fn main() {}
