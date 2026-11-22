//! A register list whose image needs more slots than an image mapping numbers is refused, as the layout takes
//! every slot as a `u16`: 65 536 stored words and one view slot.

macro_rules! wide_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            LAST @ 0x3FFFC reset 0x0 { EN @ 0 rw; }
        } }
    };
}

#[sim_regs_macro::model(regs = wide_regs)]
mod wide {
    pub struct Wide {}

    struct Model {}
}

fn main() {}
