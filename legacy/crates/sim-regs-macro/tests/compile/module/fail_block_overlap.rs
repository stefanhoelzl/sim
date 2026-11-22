//! A register list whose array element lands on another register is refused: channel 1's `CR` is at `STATUS`.

macro_rules! chan_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            STATUS @ 0x18 reset 0x0 { BUSY @ 0 ro; }
            CR[4] @ 0x08 stride 0x10 reset 0x0 { EN @ 0 rw; }
        } }
    };
}

#[sim_regs_macro::model(regs = chan_regs)]
mod chan {
    pub struct Chan {}

    struct Model {}
}

fn main() {}
