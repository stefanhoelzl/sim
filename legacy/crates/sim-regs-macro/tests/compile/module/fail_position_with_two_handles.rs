//! Each position of a middleware has one handle: a variant with two `#[position]` fns doesn't compile.

#[sim_regs_macro::model]
mod rcc {
    use sim_periph::access::Neutral;
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_regs_macro::PortIndex;

    #[derive(PortIndex)]
    pub enum BusGate {
        Usart1,
        Tim2,
    }

    pub struct Rcc {}

    struct Model {}

    impl Model {
        #[position]
        pub fn usart1_bus(&self) -> BusGate {
            BusGate::Usart1
        }

        #[position]
        pub fn tim2_bus(&self) -> BusGate {
            BusGate::Tim2
        }

        #[position]
        pub fn usart1(&self) -> BusGate {
            BusGate::Usart1
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = BusGate;
    }
}

fn main() {
    let _ = rcc::Rcc::default().usart1_bus();
}
