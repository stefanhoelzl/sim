//! A register served by read methods has no word, so it has no reset value by parameter (`reset(p = V)`).

macro_rules! unit_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            STATUS @ 0x0 reset 0x1 reset(unit = One) 0x3 { READY @ 0 ro; }
        } }
    };
}

#[sim_regs_macro::model(regs = unit_regs)]
mod board {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Unit {
        Zero,
        One,
    }

    pub struct Board {
        #[default(Unit::Zero)]
        unit: Unit,
    }

    struct Model {}

    impl Model {
        #[read(STATUS)]
        fn status(&self) -> u32 {
            1
        }
    }
}

fn main() {}
