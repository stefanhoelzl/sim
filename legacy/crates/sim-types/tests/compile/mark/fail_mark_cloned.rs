// A copy of a mark would close its operation twice.
use sim_types::track;

fn main() {
    let mark = track::enter();
    track::leave(mark.clone());
    track::leave(mark);
}
