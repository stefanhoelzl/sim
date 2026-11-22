//! A middleware at one position (`type Position = ()`) has the handle `x.middleware()`, and one at the positions of
//! an enum has the handles it declares, one per variant, each a `#[position] pub fn` under its own name; a master
//! has `x.port(p)` of its port type.

#[sim_regs_macro::model]
mod pka {
    use sim_periph::access::Neutral;
    use sim_periph::middleware::MemoryAccessMiddleware;

    pub struct Pka {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();
    }
}

#[sim_regs_macro::model]
mod gtzc {
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::{MasterPorts, MemoryAccessMiddlewareMut};
    use sim_periph::model::Effects;
    use sim_regs_macro::PortIndex;

    #[derive(PortIndex)]
    pub enum GtzcBus {
        Apb1,
        FlashObserver,
    }

    #[derive(Hash, PortIndex)]
    pub enum GtzcPort {
        P0,
        P1,
    }

    pub struct Gtzc {}

    struct Model {}

    impl Model {
        #[position]
        pub fn apb1(&self) -> GtzcBus {
            GtzcBus::Apb1
        }

        /// The observer in front of the flash.
        #[position]
        pub fn observer(&self) -> GtzcBus {
            GtzcBus::FlashObserver
        }
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = GtzcBus;

        fn request(&mut self, _fx: &mut Effects, _pos: GtzcBus, _req: &Request<Neutral>) -> Route<Neutral> {
            Route::pass()
        }
    }

    impl MasterPorts for Model {
        type Port = GtzcPort;
    }
}

fn main() {
    let _: sim_periph::MiddlewareHandle<pka::Pka, sim_periph::access::Neutral> = pka::Pka::default().middleware();
    let g = gtzc::Gtzc::default();
    let _: (
        sim_periph::MiddlewareHandle<gtzc::Gtzc, sim_periph::access::Neutral>,
        sim_periph::MiddlewareHandle<gtzc::Gtzc, sim_periph::access::Neutral>,
    ) = (g.apb1(), g.observer());
    let _: sim_periph::PortHandle<gtzc::GtzcPort> = g.port(gtzc::GtzcPort::P1);
}
