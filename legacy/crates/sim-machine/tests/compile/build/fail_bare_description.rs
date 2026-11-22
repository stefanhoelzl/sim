//! A description alone is no machine: `Machine::build` takes a component.
use sim_machine::Machine;

#[sim_regs_macro::model]
pub mod usart {
    use sim_periph::State;

    /// The USART's description.
    pub struct Usart {}

    struct Model {
        busy: State<bool>,
    }
}

fn main() {
    let usart1 = usart::Usart::default();
    let _ = Machine::build(&usart1);
}
