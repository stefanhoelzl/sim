//! Inside the model's module, `inspect` names its `Model`.
macro_rules! dial_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            POS @ 0x0 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

#[sim_regs_macro::model(regs = dial_regs)]
pub mod dial {
    /// The dial's description.
    pub struct Dial {}

    struct Model {
        turns: sim_periph::State<u8>,
    }

    /// The dial's position, read through `inspect`.
    pub fn position(h: &sim_machine::Harness) -> u8 {
        h.inspect(|m: &Model| *m.turns)
    }
}

fn main() {
    let h = sim_machine::Harness::of(dial::Dial::default()).unwrap();
    assert_eq!(dial::position(&h), 0);
}
