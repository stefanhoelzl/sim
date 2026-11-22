// A stamp records only the instant of the running handler, through its record methods (model.md "Events in cells"): it
// has no `DerefMut`, so no code writes an instant of its own into it.
use sim_periph::Instant;
use sim_periph::time::Stamp;

fn main() {
    let mut sent = Stamp::default();
    *sent = Some(Instant::ZERO);
}
