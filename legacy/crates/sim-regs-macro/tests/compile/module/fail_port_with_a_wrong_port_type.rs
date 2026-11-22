//! `x.port(p)` takes a port of the master's own port type only.

#[sim_regs_macro::model]
mod dma {
    use sim_periph::middleware::MasterPorts;
    use sim_regs_macro::PortIndex;

    #[derive(PortIndex)]
    pub enum DmaPort {
        P0,
        P1,
    }

    #[derive(PortIndex)]
    pub enum OtherPort {
        P0,
    }

    pub struct Dma {}

    struct Model {}

    impl MasterPorts for Model {
        type Port = DmaPort;
    }
}

fn main() {
    let _ = dma::Dma::default().port(dma::OtherPort::P0);
}
