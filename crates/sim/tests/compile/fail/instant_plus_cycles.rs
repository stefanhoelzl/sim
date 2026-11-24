// An instant isn't a cycle count: world time and a core's cycles convert only through its clock.
use sim::time::{CycleCount, Instant};

fn main() {
    let _ = Instant::from_ps(1) + CycleCount::new(2);
}
