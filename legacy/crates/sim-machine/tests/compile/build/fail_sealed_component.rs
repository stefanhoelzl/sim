//! `Component` is sealed: only the framework and `#[derive(Composite)]` implement it.
struct Mine;

impl sim_machine::Component for Mine {}

fn main() {}
