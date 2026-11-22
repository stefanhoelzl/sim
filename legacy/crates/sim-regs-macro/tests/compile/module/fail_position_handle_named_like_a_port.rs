//! A position handle named like one of the model's ports doesn't compile: the handle `irq` of position `Wake` and
//! the output `irq`.

#[sim_regs_macro::model]
mod gate {
    use sim_periph::Level;
    use sim_periph::access::Neutral;
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_regs_macro::PortIndex;

    #[derive(PortIndex)]
    pub enum Side {
        Front,
        Wake,
    }

    pub struct Gate {}

    struct Model {}

    impl Model {
        pub fn irq(&self) -> Level {
            Level::Low
        }

        #[position]
        pub fn front(&self) -> Side {
            Side::Front
        }

        #[position]
        pub fn irq(&self) -> Side {
            Side::Wake
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = Side;
    }
}

fn main() {
    let _ = gate::Gate::default().front();
}
