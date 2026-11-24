// A point plus a point is no point: two cycles on the cycle line don't add.
use sim::time::CycleAt;

fn main() {
    let _ = CycleAt::new(1) + CycleAt::new(2);
}
