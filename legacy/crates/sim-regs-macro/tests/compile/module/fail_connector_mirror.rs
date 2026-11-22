//! `.to` joins a connector only with its mirror (ports.md "Connectors"): the generated handle of a `Requester<R>`
//! joins the generated handle of a `Handshake<R>`, never another requester's.

#[path = "support/mod.rs"]
mod support;

#[sim_regs_macro::model(regs = demo_regs)]
mod demo {
    use sim_periph::model::{Handshake, Requester};
    use sim_periph::{Clock, Level, Polled};

    pub struct Demo {}

    struct Model {
        #[sampled(clock = *self.hclk)]
        pub dma: Requester<Level>,
        #[sampled(clock = *self.hclk)]
        pub req: Handshake<Level>,
        pub hclk: Polled<Clock>,
    }

    impl Model {
        /// The request line.
        pub fn dma(&self) -> Level {
            Level::Low
        }
    }
}

fn main() {
    let (a, b) = (demo::Demo::default(), demo::Demo::default());
    a.dma().to(b.req());
    a.dma().to(b.dma());
}
