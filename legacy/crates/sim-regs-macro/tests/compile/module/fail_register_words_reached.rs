//! The words of a model's register block, in its register image, are private to its storage: code in the model
//! module reads and writes them only through the field cells and accessors that record them, never as plain data.

macro_rules! lamp_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CR @ 0x0 reset 0x0 { EN @ 0 rw; }
        } }
    };
}

#[sim_regs_macro::model(regs = lamp_regs)]
mod lamp {
    pub struct Lamp {}

    struct Model {}

    impl Model {
        fn poke(&mut self) {
            let _ = self.__regs.storage.image.get(0);
            self.__regs.storage.image.set(0, 1);
        }
    }
}

fn main() {}
