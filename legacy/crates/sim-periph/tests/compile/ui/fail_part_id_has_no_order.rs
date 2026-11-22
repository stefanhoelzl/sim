//! A part id is only compared for equality: its value depends on the tags drawn before it, so it has no order and
//! no hash.

use sim_periph::describe::PartState;

fn main() {
    let (a, b) = (PartState::new().id(), PartState::new().id());
    let _ = a < b;
    let _: std::collections::HashSet<_> = [a, b].into_iter().collect();
}
