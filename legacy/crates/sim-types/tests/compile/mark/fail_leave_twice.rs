// A second close of one operation: its mark is gone with the first.
use sim_types::track;

fn main() {
    let mark = track::enter();
    track::leave(mark);
    track::leave(mark);
}
