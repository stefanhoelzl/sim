//! A middleware at the positions of an enum has the handles it declares and no `x.middleware()`.

#[sim_regs_macro::model]
mod gtzc {
    use sim_periph::access::Neutral;
    use sim_periph::middleware::MemoryAccessMiddleware;
    use sim_regs_macro::PortIndex;

    #[derive(PortIndex)]
    pub enum GtzcBus {
        Apb1,
        Apb2,
    }

    pub struct Gtzc {}

    struct Model {}

    impl Model {
        #[position]
        pub fn apb1(&self) -> GtzcBus {
            GtzcBus::Apb1
        }

        #[position]
        pub fn apb2(&self) -> GtzcBus {
            GtzcBus::Apb2
        }
    }

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = GtzcBus;
    }
}

fn main() {
    let _ = gtzc::Gtzc::default().middleware();
}
