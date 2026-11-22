// `Latch::since` builds a form; only the anchored latch of a `#[continuous]` accessor is a timeline
// (timelines.md "Concepts"), so a latch without the attribute does not compile where a timeline is needed.
use sim_periph::time::{Latch, Stamp, Step, Timeline};

fn watch<T: Timeline>(_: &T) {}

fn main() {
    watch(&Latch::since(Step::events(&Stamp::default()), &Stamp::default()));
}
