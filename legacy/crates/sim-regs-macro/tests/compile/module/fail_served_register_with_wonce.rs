//! A register served by read methods has no word, so it has no field with write-once, read-clear, or read-set bits
//! (model.md "Register fields").

macro_rules! kept_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            KEY @ 0x0 reset 0x0 { LOCK @ 0:8 rw + wonce; }
            CLR @ 0x4 reset 0x0 { F @ 0 ro + rc; }
            SET @ 0x8 reset 0x0 { F @ 0 ro + rs; }
        } }
    };
}

#[sim_regs_macro::model(regs = kept_regs)]
mod once {
    pub struct Once {}

    struct Model {}

    impl Model {
        #[read(KEY)]
        fn key(&self) -> u32 {
            0
        }
    }
}

#[sim_regs_macro::model(regs = kept_regs)]
mod clear {
    pub struct Clear {}

    struct Model {}

    impl Model {
        #[read(CLR.F)]
        fn f(&self) -> bool {
            true
        }
    }
}

#[sim_regs_macro::model(regs = kept_regs)]
mod set {
    pub struct Set {}

    struct Model {}

    impl Model {
        #[read(SET)]
        fn set(&self) -> u32 {
            1
        }
    }
}

fn main() {}
