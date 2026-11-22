// `Sampleable` is sealed: only the framework's value kinds (copied port values, `Clock`, `Stream<T>`) are sampled, so
// what a `Sampled<T>` holds is always one the instance keeps and snapshots: a value with no snapshot form is none.
use sim_periph::Sampleable;

#[derive(Clone, Copy, PartialEq, Default)]
struct Mode(u32);

impl Sampleable for Mode {
    type Held = u32;

    fn unconnected() -> u32 {
        0
    }
}

fn main() {
    let _ = Mode(0).0;
}
