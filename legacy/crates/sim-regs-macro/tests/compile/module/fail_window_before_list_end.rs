//! A register list whose window ends before its last register is refused: `DR` ends at 0x8, the window at 0x4.

macro_rules! short_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            window 0x4;
            CR @ 0x0 reset 0x0 { EN @ 0 rw; }
            DR @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

#[sim_regs_macro::model(regs = short_regs)]
mod short {
    pub struct Short {}

    struct Model {}
}

fn main() {}
