// A close without its operation: only `enter` makes a mark.
use sim_types::track::{self, Mark};

fn main() {
    track::leave(Mark(Default::default()));
}
