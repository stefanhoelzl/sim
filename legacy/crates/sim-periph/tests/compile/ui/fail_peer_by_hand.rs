// `Peer` is sealed: a wire ends at a port handle, a pin net, or a host pin, so the build finds every end it records.
use sim_periph::Peer;

struct Sink;

impl<F> Peer<F> for Sink {
    fn record(self, _: F) {}
}

fn main() {}
