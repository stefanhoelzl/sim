// A model's outputs have a mark each: 65 outputs with one word of 64 marks don't compile, and with two they do
// (specs/architecture/signals.md, "Decisions").
use sim::signal::{Digital, Outputs};

fn main() {
    let _ = Outputs::<Digital, 65, 2>::new([Digital::LOW; 65]);
    let _ = Outputs::<Digital, 65>::new([Digital::LOW; 65]);
}
