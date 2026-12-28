// The answer of a quick access whose delivery is left is handed to the bus once: neither `Clone` nor `Copy`, so that no
// transfer is delivered twice (specs/architecture/route.md, `rare-from-scratch`).
use sim::memory::{Bus, Chip, Undelivered, Width};
use sim::time::Instant;

fn deliver<C: Chip>(bus: &mut Bus<C>, answer: Undelivered) {
    let at = || Instant::from_ps(0);
    let _ = bus.deliver_quick((0x100, Width::W32, answer), at);
    let _ = bus.deliver_quick((0x100, Width::W32, answer), at);
}

fn main() {}
