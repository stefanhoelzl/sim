//! Outside a handler an owner reaches a model only as `&Model`: `Harness::inspect` hands the closure a `&Model`, and
//! `Machine::model` returns a `&D::Model`, so a write through either doesn't compile, even inside the model's module
//! (nothing a timeline or an output reads changes without a handler, after which the framework derives it again).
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

    /// A write through the harness's inspection.
    pub fn turn_inspected(h: &sim_machine::Harness) {
        h.inspect(|m: &Model| m.turns = sim_periph::State::new(1));
    }

    /// A write through the machine's model of a found part.
    pub fn turn_found(m: &sim_machine::Machine, dial: sim_machine::Handle<Dial>) {
        m.model(dial).turns = sim_periph::State::new(1);
    }
}

fn main() {}
