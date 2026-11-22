// Only the framework anchors a clock, a counter, or a latch (timelines.md "Concepts"): code outside sim-periph
// makes no `Anchored` value, neither by its field nor by the framework's anchoring.
use sim_periph::time::{Anchored, Clock};

fn main() {
    let _ = Anchored(Clock::root());
    let _ = Anchored::first(Clock::root());
    let _ = Anchored::<Clock>::stopped();
}
