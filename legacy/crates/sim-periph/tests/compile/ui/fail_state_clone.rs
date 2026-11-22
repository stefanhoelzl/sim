// A cell has no `Clone` (model.md "Cells"): a copy of it would escape the tracking.
fn clone_of<T: Clone>(value: &T) -> T {
    value.clone()
}

fn main() {
    let cell = sim_periph::State::new(1_u8);
    let _ = clone_of(&cell);
}
