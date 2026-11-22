// An operation opened, taken from its mark, and closed with it.
use sim_types::track::{self, RowPlace};

fn main() {
    let mark = track::enter();
    let _ = track::listed_since(&mark);
    let _ = track::take(1, RowPlace::UNPLACED, &mark, [&[], &[]], &mut Vec::new());
    track::leave(mark);
}
