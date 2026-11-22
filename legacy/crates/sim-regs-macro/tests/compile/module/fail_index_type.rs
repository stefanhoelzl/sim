//! A method on an array with a declared index type takes that type: a `usize` index doesn't compile, on a
//! register array or a field array.

macro_rules! bank_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CH[4] @ 0x0 stride 0x4 index Upper reset 0x0 {
                ON @ 0 rw;
            }
            LINES @ 0x10 reset 0x0 {
                L[8] @ 0 rw index Line;
            }
        } }
    };
}

#[sim_regs_macro::model(regs = bank_regs)]
mod bank {
    use sim_periph::model::PortNumber;

    pub type Upper = PortNumber<12, 15>;
    pub type Line = PortNumber<0, 7>;

    pub struct Bank {}

    struct Model {}

    impl Model {
        #[write(CH[c].ON)]
        fn on(&mut self, c: usize, req: sim_periph::FieldWrite<BankCh, bool>) {
            let _ = (c, req.written());
        }

        #[write(LINES.L[n])]
        fn line(&mut self, n: usize, req: sim_periph::FieldWrite<BankLines, bool>) {
            let _ = (n, req.written());
        }
    }
}

fn main() {}
