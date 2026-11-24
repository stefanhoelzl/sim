// A value of the IR is a temporary of its instruction: it can't be used in another one.
use sim::Slot;
use sim::ir::{Header, Unit, UnitFull};
use sim::time::Cycles1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct R;

impl Slot for R {
    const COUNT: usize = 1;
    fn index(self) -> usize {
        0
    }
}

fn main() {
    let header = Header { addr: 0, len: 2, cost: Cycles1::ONE };
    let _ = Unit::<R>::build(header, |u, first| {
        let second = u.declare(Header { addr: 2, ..header })?;
        let mut kept = None;
        u.define(first, |i| kept = Some(i.constant(1)));
        u.define(second, |i| i.goto(kept.unwrap()));
        Ok::<(), UnitFull>(())
    });
}
