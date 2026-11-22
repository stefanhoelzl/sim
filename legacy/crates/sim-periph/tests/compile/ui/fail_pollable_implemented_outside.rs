// `Pollable` is sealed: only the framework's value kinds (copied port values, `Clock`) are polled, so what a
// `Polled<T>` reads is always one the instance keeps and snapshots.
use sim_periph::Pollable;

#[derive(Clone, Copy, PartialEq, Default)]
struct Mode(u32);

impl Pollable for Mode {
    type Source = u32;

    fn unconnected() -> u32 {
        0
    }
}

fn main() {
    let _ = Mode(0).0;
}
