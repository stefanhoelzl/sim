// A label names an instruction of its unit: a unit can't branch to another unit's instruction.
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
    let _ = Unit::<R>::build(header, |_, outer| {
        Unit::<R>::build(header, |u, inner| {
            u.define(inner, |i| {
                let one = i.constant(1);
                i.branch(one, outer);
            });
            Ok::<(), UnitFull>(())
        })
        .map(|_| ())
    });
}
