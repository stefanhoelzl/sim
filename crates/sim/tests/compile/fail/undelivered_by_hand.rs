// Only the bus makes the answer of a quick access whose delivery is left (specs/architecture/route.md,
// `rare-from-scratch`).
use sim::memory::{General, Undelivered};

fn main() {
    let _ = General::Delivery(Undelivered { value: 7, refused: false });
}
